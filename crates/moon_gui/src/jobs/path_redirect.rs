//! Lua names the file or folder a program opens and the one that backs it for this run.
//!
//! A trailing `/` on both sides means a folder. The kind must be stated, not guessed from the
//! disk: a virtual name that does not exist yet may look like a file (SKSE plugins create a
//! folder called `Skyrim.INI`), and a folder linked as a file cannot hold anything.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use moon_lua::Snapshot;
use moon_overlay::{ExtraKind, ExtraLink};

fn resolve(snap: &Snapshot, value: &str) -> Result<(PathBuf, ExtraKind), String> {
    let value = value.replace('\\', "/");
    let (var, rel) = value.split_once('/').ok_or_else(|| format!("Expected a file path: {value}"))?;
    let base = match var {
        "%DOCUMENTS%" => dirs::document_dir().ok_or("Cannot locate Documents")?,
        "%GAME_DOCUMENTS%" => PathBuf::from(&snap.game.documents_dir),
        "%GAME_PATH%" => PathBuf::from(&snap.game.dir),
        "%PROFILE%" => PathBuf::from(&snap.profile.dir),
        "%OVERWRITE%" => PathBuf::from(&snap.instance.overwrite_dir),
        _ => return Err(format!("Unknown path redirect root: {var}")),
    };
    if rel.is_empty() {
        // The root folder itself, as `%GAME_DOCUMENTS%/`.
        let known = base.is_absolute().then_some((base, ExtraKind::Folder));
        return known.ok_or_else(|| format!("Unknown folder here: {value}"));
    }
    match rel.strip_suffix('/') {
        Some(rel) => moon_core::file_path::dir_below(&base, rel).map(|path| (path, ExtraKind::Folder)),
        None => moon_core::file_path::file_below(&base, rel).map(|path| (path, ExtraKind::File)),
    }
    .map_err(|e| e.to_string())
}

fn key(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/").to_lowercase()
}

/// Whether the [`key`] `path` is `dir` or lies below it.
fn within(path: &str, dir: &str) -> bool {
    path.strip_prefix(dir).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

pub(super) fn links(
    snap: &Snapshot,
    requests: &BTreeMap<String, String>,
    existing: &[ExtraLink],
) -> Result<Vec<ExtraLink>, String> {
    if requests.is_empty() {
        return Ok(Vec::new());
    }
    let mut targets: BTreeSet<_> = existing.iter().map(|link| key(&link.target)).collect();
    let mut links = Vec::with_capacity(requests.len());
    for (from, to) in requests {
        // usvfs uses source for the physical file and target for the virtual name.
        let (target, kind) = resolve(snap, from)?;
        if from.ends_with("%/") || from.ends_with("%\\") {
            return Err(format!("Only the backing folder may be a whole root: {from}"));
        }
        let (source, source_kind) = resolve(snap, to)?;
        if kind != source_kind {
            return Err(format!("End both paths with / to redirect a folder, or neither: {from} -> {to}"));
        }
        if !targets.insert(key(&target)) {
            return Err(format!("Duplicate virtual file: {from}"));
        }
        if kind == ExtraKind::Folder && within(&key(&target), &key(&source)) {
            return Err(format!("Folder redirected into itself: {from}"));
        }
        links.push(ExtraLink { source, target, kind });
    }
    for link in links.iter().chain(existing) {
        let source = key(&link.source);
        if targets.iter().any(|target| within(&source, target)) {
            return Err(format!("Chained path redirect: {}", link.source.display()));
        }
    }
    Ok(links)
}

pub(super) fn prepare(links: &[ExtraLink]) -> Result<(), String> {
    for link in links {
        let dir = match link.kind {
            ExtraKind::File => link.source.parent().ok_or("Missing backing directory")?,
            ExtraKind::Folder => &link.source,
        };
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_different_names_and_roots_without_moving_files() {
        let tmp = tempfile::tempdir().unwrap();
        let mut snap = Snapshot::default();
        snap.game.dir = tmp.path().to_string_lossy().into_owned();
        snap.profile.dir = tmp.path().join("profile").to_string_lossy().into_owned();
        let requests = BTreeMap::from([(r"%GAME_PATH%\config.json".into(), "%PROFILE%/設定/other file.dat".into())]);
        let mapped = links(&snap, &requests, &[]).unwrap();
        let file = &mapped[0];
        assert_eq!(file.target, tmp.path().join("config.json"));
        assert_eq!(file.source, tmp.path().join("profile/設定/other file.dat"));
        fs::write(&file.target, "original").unwrap();
        prepare(&mapped).unwrap();
        assert!(!file.source.exists());
        fs::write(&file.source, "profile").unwrap();
        prepare(&links(&snap, &requests, &[]).unwrap()).unwrap();
        assert_eq!(fs::read_to_string(&file.target).unwrap(), "original");
        assert_eq!(fs::read_to_string(&file.source).unwrap(), "profile");
        assert!(links(&snap, &requests, &mapped).is_err());
    }

    #[test]
    fn trailing_slash_redirects_a_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let mut snap = Snapshot::default();
        snap.game.dir = tmp.path().to_string_lossy().into_owned();
        let map = |from: &str, to: &str| {
            links(&snap, &BTreeMap::from([(format!("%GAME_PATH%/{from}"), format!("%GAME_PATH%/{to}"))]), &[])
        };
        let mapped = map("Skyrim.INI/", "SKSE/Skyrim.INI/").unwrap();
        assert_eq!(mapped[0].kind, ExtraKind::Folder);
        assert_eq!(mapped[0].target, tmp.path().join("Skyrim.INI"));
        // The backing folder exists before the program asks for it, the shown one is not made.
        prepare(&mapped).unwrap();
        assert!(tmp.path().join("SKSE/Skyrim.INI").is_dir());
        assert!(!mapped[0].target.exists());
        // It is there on the next launch, too.
        assert!(map("Skyrim.INI/", "SKSE/Skyrim.INI/").is_ok());
        for (from, to) in [("a/", "b"), ("a", "b/"), ("a/", "a/b/"), ("a/b/", "a/"), ("a//", "b//"), ("/", "b/")] {
            assert!(map(from, to).is_err(), "{from} -> {to}");
        }
        assert!(map("a/", "ab/").is_ok());
        // A whole root backs a folder outside it, but is not shown as another one.
        let mut snap = snap.clone();
        snap.game.documents_dir = tmp.path().join("Skyrim Special Edition").to_string_lossy().into_owned();
        let one = |from: &str, to: &str| links(&snap, &BTreeMap::from([(from.into(), to.into())]), &[]);
        let root = one("%GAME_PATH%/Skyrim.INI/", "%GAME_DOCUMENTS%/").unwrap();
        assert_eq!(root[0].source, tmp.path().join("Skyrim Special Edition"));
        assert!(one("%GAME_DOCUMENTS%/", "%GAME_PATH%/b/").is_err());
        assert!(one("%GAME_PATH%/a/", "%GAME_PATH%/").is_err());
        assert!(one("%GAME_PATH%/a/", "%PROFILE%/").is_err(), "no profile here");
        fs::write(tmp.path().join("file"), "x").unwrap();
        assert!(map("a/", "file/").is_err());
        assert!(map("a", "SKSE").is_err());
    }

    #[test]
    fn rejects_invalid_paths_and_ambiguous_mappings() {
        let tmp = tempfile::tempdir().unwrap();
        let mut snap = Snapshot::default();
        snap.game.dir = tmp.path().to_string_lossy().into_owned();
        for bad in ["../x", "a/./b", "a//b", "x:stream", "NUL.ini", "C:/x", "a//", "foo."] {
            assert!(resolve(&snap, &format!("%GAME_PATH%/{bad}")).is_err());
        }
        assert!(resolve(&snap, "%UNKNOWN%/a").is_err());
        assert!(resolve(&snap, "%PROFILE%/a").is_err());
        for second in ["a", "B"] {
            let requests = BTreeMap::from([
                ("%GAME_PATH%/A".into(), "%GAME_PATH%/b".into()),
                (format!("%GAME_PATH%/{second}"), "%GAME_PATH%/c".into()),
            ]);
            assert!(links(&snap, &requests, &[]).is_err());
        }
    }
}
