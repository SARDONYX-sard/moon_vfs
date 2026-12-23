//! `cargo xtask dist`: the release package, one zip to unpack anywhere (the program is
//! portable: its data goes in `.moon_vfs` next to it).

use std::{fs, io::Write as _, path::Path};

use sha2::{Digest as _, Sha256};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use crate::{Result, reloaded, root, target_dir, usvfs, workspace_version};

pub(crate) const EXE: &str = if cfg!(windows) { "moon_vfs.exe" } else { "moon_vfs" };

/// What `dist` builds.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Options<'a> {
    /// The release build (profile `release`, LTO) of a tag; otherwise a development build
    /// (profile `release-no-lto`): minutes faster, for commits that are not released.
    pub release: bool,
    pub usvfs_dir: Option<&'a Path>,
}

impl<'a> Options<'a> {
    /// `[--release] [--usvfs-dir <dir>]`, in any order.
    pub(crate) fn parse(args: &[&'a str]) -> Result<Self> {
        let mut options = Self::default();
        let mut args = args.iter().copied();
        while let Some(arg) = args.next() {
            match arg {
                "--release" => options.release = true,
                "--usvfs-dir" => options.usvfs_dir = Some(Path::new(args.next().ok_or("--usvfs-dir needs a folder")?)),
                other => return Err(format!("dist: unknown option {other}")),
            }
        }
        Ok(options)
    }

    fn profile(&self) -> &'static str {
        if self.release { "release" } else { "release-no-lto" }
    }
}

pub(crate) fn build_exe(profile: &str, locked: bool) -> Result<std::path::PathBuf> {
    let args: &[&str] = if locked {
        &["build", "--profile", profile, "--locked", "-p", "moon_gui", "--bin", "moon_vfs"]
    } else {
        &["build", "--profile", profile, "-p", "moon_gui", "--bin", "moon_vfs"]
    };
    let locales = root().join("crates/moon_i18n/locales");
    let hash = locales_hash(&locales).map_err(|e| format!("{}: {e}", locales.display()))?;
    crate::run_with_env("cargo", args, &[("MOON_LOCALES_HASH", &hash)])?;
    Ok(target_dir().join(profile).join(EXE))
}

/// Explorer can preserve old modification times when replacing translations.
fn locales_hash(dir: &Path) -> std::io::Result<String> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("json")) {
            paths.push(path);
        }
    }
    paths.sort();
    let mut hash = Sha256::new();
    for path in paths {
        hash.update(path.as_os_str().as_encoded_bytes());
        hash.update([0]);
        hash.update(Sha256::digest(fs::read(path)?));
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

pub(crate) fn run(options: &Options<'_>) -> Result<()> {
    let version = workspace_version()?;
    let exe = build_exe(options.profile(), true)?;
    let target = target_dir();
    let mut files = vec![(EXE.to_owned(), read(&exe)?)];
    // The usvfs hooks are Windows-only; elsewhere links or copies deploy the mods.
    if cfg!(windows) {
        files.extend(usvfs::files(options.usvfs_dir, &target.join("xtask"))?);
        // Reloaded-II games run with the shipped loader; Reloaded-II need not be installed.
        files.extend(reloaded::files(options.profile(), &target.join("xtask"), options.release)?);
    }
    files.push(("LICENSE".into(), read(&root().join("LICENSE"))?));
    files.push(("README.md".into(), read(&root().join("README.md"))?));

    // A development build says so in its name: it is never mistaken for the release.
    let version = if options.release { version } else { format!("{version}-dev") };
    let name = package_name(&version);
    let out = target.join("dist").join(format!("{name}.zip"));
    write_zip(&out, &name, &files)?;
    println!("packed {}", out.display());
    for (path, bytes) in &files {
        println!("  {path} ({} KiB)", bytes.len().div_euclid(1024));
    }
    Ok(())
}

pub(crate) fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// `moon_vfs-0.1.0-windows-x86_64`: what and for which system, as the release asset's name.
fn package_name(version: &str) -> String {
    format!("moon_vfs-{version}-{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

/// Everything goes under one top folder, so unpacking never scatters files.
fn write_zip(out: &Path, top: &str, files: &[(String, Vec<u8>)]) -> Result<()> {
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let file = std::fs::File::create(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (path, bytes) in files {
        // Executable bits for the Unix build; Windows ignores them.
        let mode = if path == EXE || path.ends_with(".exe") { 0o755 } else { 0o644 };
        zip.start_file(format!("{top}/{path}"), options.unix_permissions(mode)).map_err(|e| e.to_string())?;
        zip.write_all(bytes).map_err(|e| e.to_string())?;
    }
    zip.finish().map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;

    use super::*;

    #[test]
    fn locale_changes_with_preserved_timestamps() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("en.json");
        let write = |bytes| {
            fs::write(&path, bytes).unwrap();
            fs::File::options().write(true).open(&path).unwrap().set_modified(std::time::UNIX_EPOCH).unwrap();
            locales_hash(dir.path()).unwrap()
        };
        let original = write(r#"{"a":"A"}"#);
        let changed = write(r#"{"b":"B"}"#);
        assert_ne!(original, changed);
        assert_eq!(changed, locales_hash(dir.path()).unwrap());
        fs::rename(&path, dir.path().join("ja.json")).unwrap();
        assert_ne!(changed, locales_hash(dir.path()).unwrap());
    }

    #[test]
    fn files_go_under_one_folder() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("p.zip");
        write_zip(&out, "top", &[("a.txt".into(), b"A".to_vec()), ("licenses/b".into(), b"B".to_vec())]).unwrap();
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
        let mut text = String::new();
        archive.by_name("top/licenses/b").unwrap().read_to_string(&mut text).unwrap();
        assert_eq!(text, "B");
        assert_eq!(archive.len(), 2);
    }

    #[test]
    fn options_in_any_order() {
        let o = Options::parse(&["--usvfs-dir", "u", "--release"]).unwrap();
        assert_eq!((o.release, o.usvfs_dir, o.profile()), (true, Some(Path::new("u")), "release"));
        assert_eq!(Options::parse(&[]).unwrap().profile(), "release-no-lto");
        assert!(Options::parse(&["--usvfs-dir"]).is_err() && Options::parse(&["--lto"]).is_err());
    }

    #[test]
    fn package_name_has_version_and_system() {
        assert!(package_name("1.2.3").starts_with("moon_vfs-1.2.3-"));
    }
}
