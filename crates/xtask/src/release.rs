//! `cargo xtask release <version>`: version, commit, tag, push. The tag is the version with
//! a `v` (`v0.1.0`), as most GitHub projects tag: `git tag -l 'v*'` lists the releases apart
//! from any other tag.
//!
//! No tests or builds here: CI tests the pushed commit and the Release workflow builds the
//! tag for every platform and publishes it, so doing them locally too would only wait twice.

use crate::{Result, output, root, run as cmd};

fn resolve_version(args: &[&str], current: &str) -> Result<String> {
    use semver::Version;

    let v = Version::parse(current).map_err(|e| format!("invalid workspace version {current}: {e}"))?;
    let next = |n: u64| n.checked_add(1).ok_or("version component overflow");
    let version = match args {
        ["--current"] => return Ok(current.to_owned()),
        ["--major"] => Version::new(next(v.major)?, 0, 0),
        ["--minor"] => Version::new(v.major, next(v.minor)?, 0),
        ["--patch"] => Version::new(v.major, v.minor, next(v.patch)?),
        [version] if !version.starts_with('-') => return Ok(version.strip_prefix('v').unwrap_or(version).to_owned()),
        _ => return Err("usage: cargo release <version> | --major | --minor | --patch | --current".into()),
    };
    Ok(version.to_string())
}

pub(crate) fn run(args: &[&str]) -> Result<()> {
    let path = root().join("Cargo.toml");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("Cargo.toml: {e}"))?;
    let (_, current) = find_version(&text).ok_or("no workspace version in Cargo.toml")?;
    let version = resolve_version(args, current)?;
    let tag = format!("v{version}");
    if !is_version(&version) {
        return Err(format!("`{version}` is not a version like 0.1.0 or 1.0.0-beta.1"));
    }
    if !output("git", &["status", "--porcelain", "--untracked-files=no"])?.trim().is_empty() {
        return Err("commit or stash the changes first: the release commit holds only the version".into());
    }
    if !output("git", &["tag", "--list", &tag])?.trim().is_empty() {
        return Err(format!("tag {tag} exists already"));
    }

    check_examples(&version)?;

    let new = set_version(&text, &version).ok_or("no workspace version in Cargo.toml")?;
    let bumped = new != text;
    if bumped {
        std::fs::write(&path, new).map_err(|e| format!("Cargo.toml: {e}"))?;
        // The lock file records the members' versions too.
        cmd("cargo", &["update", "--workspace"])?;
    }
    if bumped {
        cmd("git", &["add", "Cargo.toml", "Cargo.lock"])?;
        cmd("git", &["commit", "-q", "-m", &format!("Release {version}")])?;
    }
    cmd("git", &["tag", "-a", &tag, "-m", &format!("Moon VFS {version}")])?;
    // The commit and the tag in one push: the workflow starts on the tag and builds the
    // commit it points to, which must be on the remote too.
    cmd("git", &["push", "origin", "HEAD", &tag])?;
    println!("\nPushed {tag}: CI tests it, the Release workflow builds and publishes it.");
    Ok(())
}

/// The example plugins must be for the version released. CI would find out too, but only with
/// the tag pushed.
fn check_examples(version: &str) -> Result<()> {
    let dir = root().join("examples/plugins");
    for entry in std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten() {
        let init = entry.path().join("init.lua");
        let Ok(source) = std::fs::read_to_string(&init) else { continue };
        moon_lua::compat::check_source(&source, version).map_err(|e| format!("{}: {e}", init.display()))?;
    }
    Ok(())
}

/// `MAJOR.MINOR.PATCH`, optionally with `-pre.release` (SemVer without build metadata).
fn is_version(text: &str) -> bool {
    let (core, pre) = text.split_once('-').map_or((text, None), |(c, p)| (c, Some(p)));
    let numbers: Vec<&str> = core.split('.').collect();
    numbers.len() == 3
        && numbers.iter().all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        && pre.is_none_or(|p| {
            p.split('.').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric()))
        })
}

/// The byte range and value of `version = "…"` in `[workspace.package]`.
pub(crate) fn find_version(toml: &str) -> Option<(std::ops::Range<usize>, &str)> {
    let section = toml.find("[workspace.package]")?;
    let end = toml[section..].find("\n[").map_or(toml.len(), |i| section.saturating_add(i));
    // The end of the line looked at.
    let mut at = section;
    for line in toml[section..end].split_inclusive('\n') {
        at = at.saturating_add(line.len());
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("version")
            && let Some(value) = rest.trim_start().strip_prefix('=')
        {
            let (_, rest) = value.split_once('"')?;
            let (version, _) = rest.split_once('"')?;
            let open = at.saturating_sub(rest.len());
            return Some((open..open.saturating_add(version.len()), version));
        }
    }
    None
}

/// `toml` with the workspace version replaced; everything else is kept byte for byte.
fn set_version(toml: &str, version: &str) -> Option<String> {
    let (range, _) = find_version(toml)?;
    Some(format!("{}{version}{}", &toml[..range.start], &toml[range.end..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOML: &str = "[package]\nversion = \"9.9.9\"\n\n[workspace.package]\nname = \"x\"\nversion = \"0.1.0\"\n\n[deps]\nversion = \"1\"\n";

    #[test]
    fn release_versions() {
        for (level, expected) in [("--major", "2.0.0"), ("--minor", "1.3.0"), ("--patch", "1.2.4")] {
            assert_eq!(resolve_version(&[level], "1.2.3").unwrap(), expected);
        }
        assert_eq!(resolve_version(&["--patch"], "0.3.1-beta.1").unwrap(), "0.3.2");
        assert_eq!(resolve_version(&["--current"], "0.3.1-beta.1").unwrap(), "0.3.1-beta.1");
        assert_eq!(resolve_version(&["v1.2.3"], "0.3.1").unwrap(), "1.2.3");
        assert!(resolve_version(&[], "0.3.1").is_err());
        assert!(resolve_version(&["--other"], "0.3.1").is_err());
        assert!(resolve_version(&["--minor", "--patch"], "0.3.1").is_err());
        assert!(resolve_version(&["--major"], "18446744073709551615.0.0").is_err());
    }

    #[test]
    fn the_examples_are_for_this_version() {
        check_examples(&crate::workspace_version().unwrap()).unwrap();
        assert!(check_examples("999.0.0").is_err());
    }

    #[test]
    fn versions() {
        for ok in ["0.1.0", "10.20.30", "1.0.0-beta.1", "1.0.0-rc1"] {
            assert!(is_version(ok), "{ok}");
        }
        for bad in ["v0.1.0", "0.1", "0.1.0.0", "1.0.0-", "1..0", "1.0.0-a..b", "1.0.x"] {
            assert!(!is_version(bad), "{bad}");
        }
    }

    #[test]
    fn only_the_workspace_version_changes() {
        assert_eq!(find_version(TOML).map(|(_, v)| v), Some("0.1.0"));

        let new = set_version(TOML, "0.2.0").unwrap();
        assert_eq!(new, TOML.replace("version = \"0.1.0\"", "version = \"0.2.0\""));
        assert!(find_version("[package]\nversion = \"1\"\n").is_none());
    }
}
