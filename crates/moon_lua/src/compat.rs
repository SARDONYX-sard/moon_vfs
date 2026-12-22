//! `moon_version`: the moon_vfs versions a plugin is written for, as a Cargo version
//! requirement. moon_vfs follows SemVer, so `"0.5"` is every 0.5.x (before 1.0 a new minor
//! version may break plugins) and `"1.2"` is 1.2 up to, not including, 2.0.

use mlua::{Error, Table};
use semver::{Version, VersionReq};

use crate::{manifest::Info, sandbox};

/// The version of this moon_vfs: the crates share the workspace's.
const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// Whether `required` admits moon_vfs `version`.
fn check(required: Option<&str>, version: &str) -> Result<VersionReq, String> {
    let mut version = Version::parse(version).map_err(|e| format!("{version}: {e}"))?;
    // SemVer matches 1.0.0-beta.1 only when asked by name, but a beta is there to try the
    // plugins written for 1.0.
    version.pre = semver::Prerelease::EMPTY;
    let Some(required) = required else {
        return Err(format!(
            "moon_version is missing: add `moon_version = \"{}.{}\"` if it works with this moon_vfs",
            version.major, version.minor
        ));
    };
    let req = VersionReq::parse(required).map_err(|e| format!("moon_version `{required}`: {e}"))?;
    if !req.matches(&version) {
        return Err(format!("needs moon_vfs {req}, this is {version}: update the plugin or moon_vfs"));
    }
    Ok(req)
}

/// `moon_version = "…"` as written on a line of its own in `source`.
fn written(source: &str) -> Option<&str> {
    source.lines().find_map(|line| {
        let value = line.trim_start().strip_prefix("moon_version")?.trim_start().strip_prefix('=')?;
        value.trim_start().strip_prefix('"')?.split_once('"').map(|(req, _)| req)
    })
}

/// Whether the plugin `source` is for moon_vfs `version`, without running it.
///
/// # Errors
/// Says what is missing or does not match.
pub fn check_source(source: &str, version: &str) -> Result<(), String> {
    check(written(source), version).map(drop)
}

/// The requirement of the plugin table, met by this moon_vfs.
pub(crate) fn from_table(t: &Table) -> mlua::Result<String> {
    let required: Option<String> = t.get("moon_version")?;
    check(required.as_deref(), CURRENT).map(|req| req.to_string()).map_err(Error::runtime)
}

/// Run the plugin's `init.lua` and read the table it returns.
pub(crate) fn load(lua: &mlua::Lua, dir: &std::path::Path, folder: &str) -> mlua::Result<(Table, Info)> {
    let file = dir.join("init.lua");
    let source = std::fs::read_to_string(&file).map_err(|e| Error::runtime(format!("{}: {e}", file.display())))?;
    let table = sandbox::timed(lua, || lua.load(&source).set_name(format!("@{folder}/init.lua")).eval::<Table>())
        // A plugin for another version may fail before it returns its table (a constant this
        // one does not have is nil): the version is then the reason to show.
        .map_err(|e| match written(&source).map(|req| check(Some(req), CURRENT)) {
            Some(Err(why)) => Error::runtime(format!("{why}\n{e}")),
            _ => e,
        })?;
    let info = Info::from_table(&table, folder)?;
    Ok((table, info))
}

/// `source` with this version required, for tests that are about something else.
#[cfg(test)]
pub(crate) fn declare(source: &str) -> String {
    if source.contains("moon_version") {
        return source.to_owned();
    }
    source.replacen("return {", &format!("return {{ moon_version = \"{CURRENT}\","), 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requirements_follow_semver() {
        for (req, version) in [("0.5", "0.5.9"), ("1.2", "1.9.0"), (">=0.5, <0.7", "0.6.3"), ("1", "1.0.0-beta.1")] {
            assert!(check(Some(req), version).is_ok(), "{req} {version}");
        }
        for (req, version) in [("0.5", "0.6.0"), ("0.5.2", "0.5.1"), ("1.2", "2.0.0"), ("new", "1.0.0"), ("", "1.0.0")]
        {
            assert!(check(Some(req), version).is_err(), "{req} {version}");
        }
        assert!(check(None, "0.5.3").unwrap_err().contains("moon_version = \"0.5\""));
    }

    #[test]
    fn an_older_moon_vfs_names_the_version_not_the_nil_it_met() {
        let tmp = tempfile::tempdir().unwrap();
        let load = |req: &str| {
            let source = format!("local P = moon.path.FUTURE .. '/x'\nreturn {{\n  moon_version = \"{req}\",\n}}");
            std::fs::write(tmp.path().join("init.lua"), source).unwrap();
            super::load(&sandbox::new_state(tmp.path()).unwrap(), tmp.path(), "p").unwrap_err().to_string()
        };
        assert!(load("999").contains("needs moon_vfs ^999"));
        assert!(!load(CURRENT).contains("needs moon_vfs"));
    }

    #[test]
    fn finds_the_written_requirement() {
        assert_eq!(written("-- moon_version = \"9\"\nreturn {\n  moon_version = \"0.5\",\n}"), Some("0.5"));
        assert_eq!(written("return {}"), None);
    }
}
