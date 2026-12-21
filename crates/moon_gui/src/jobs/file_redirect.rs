//! Lua names the file a program opens and the file that backs it for this run.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use moon_lua::Snapshot;
use moon_overlay::{ExtraKind, ExtraLink};

fn resolve(snap: &Snapshot, value: &str) -> Result<PathBuf, String> {
    let value = value.replace('\\', "/");
    let (var, rel) = value.split_once('/').ok_or_else(|| format!("Expected a file path: {value}"))?;
    let base = match var {
        "%DOCUMENTS%" => dirs::document_dir().ok_or("Cannot locate Documents")?,
        "%GAME_DOCUMENTS%" => PathBuf::from(&snap.game.documents_dir),
        "%GAME_PATH%" => PathBuf::from(&snap.game.dir),
        "%PROFILE%" => PathBuf::from(&snap.profile.dir),
        "%OVERWRITE%" => PathBuf::from(&snap.instance.overwrite_dir),
        _ => return Err(format!("Unknown file redirect root: {var}")),
    };
    moon_core::file_path::file_below(&base, rel).map_err(|e| e.to_string())
}

fn key(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/").to_lowercase()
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
        let target = resolve(snap, from)?;
        let source = resolve(snap, to)?;
        if !targets.insert(key(&target)) {
            return Err(format!("Duplicate virtual file: {from}"));
        }
        links.push(ExtraLink { source, target, kind: ExtraKind::File });
    }
    for link in links.iter().chain(existing) {
        if targets.contains(&key(&link.source)) {
            return Err(format!("Chained file redirect: {}", link.source.display()));
        }
    }
    Ok(links)
}

pub(super) fn prepare(links: &[ExtraLink]) -> Result<(), String> {
    for link in links {
        let dir = link.source.parent().ok_or("Missing backing directory")?;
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
    fn rejects_invalid_paths_and_ambiguous_mappings() {
        let tmp = tempfile::tempdir().unwrap();
        let mut snap = Snapshot::default();
        snap.game.dir = tmp.path().to_string_lossy().into_owned();
        for bad in ["../x", "a/./b", "a//b", "x:stream", "NUL.ini", "C:/x", "a/", "foo."] {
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
