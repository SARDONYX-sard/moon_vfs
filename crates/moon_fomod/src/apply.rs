//! Putting a plan's files in place: from the extracted archive into the new mod's folder.
//!
//! Sources are matched without case: installers are written on Windows, and an author's
//! `Textures/` for an archive's `textures/` must still work on Linux. A file used once is
//! moved (instant, and multi-gigabyte texture options are common); one used twice is copied.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use crate::{Error, Result, model::FileEntry};

/// Copy or move the `plan`'s files (lowest priority first, as [`crate::Wizard::plan`] gives) from `src` (the archive's root) into `dst`.
///
/// # Errors
///
/// A source that is not in the archive, or a file system error.
pub fn apply(plan: &[FileEntry], src: &Path, dst: &Path) -> Result<()> {
    let index = index(src)?;
    // Destination (lowercase) → (source, destination as written); later entries win.
    let mut targets: BTreeMap<String, (PathBuf, String)> = BTreeMap::new();
    for entry in plan {
        let source = entry.source.to_lowercase();
        if entry.folder {
            let prefix = if source.is_empty() { String::new() } else { format!("{source}/") };
            // A folder missing from the archive adds nothing; MO2 goes on too.
            for (rel, (path, written)) in index.range(prefix.clone()..) {
                if !rel.starts_with(&prefix) {
                    break;
                }
                let dest = join(&entry.destination, &written[prefix.len()..]);
                targets.insert(dest.to_lowercase(), (path.clone(), dest));
            }
        } else {
            let (path, _) = index.get(&source).ok_or_else(|| Error::Missing(entry.source.clone()))?;
            targets.insert(entry.destination.to_lowercase(), (path.clone(), entry.destination.clone()));
        }
    }
    let mut uses: BTreeMap<&Path, usize> = BTreeMap::new();
    for (path, _) in targets.values() {
        let count = uses.entry(path.as_path()).or_default();
        *count = count.saturating_add(1);
    }
    let mut copies: Vec<(&PathBuf, PathBuf)> = Vec::new();
    for (path, dest) in targets.values() {
        let to = dst.join(dest);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|e| Error::Io(parent.to_path_buf(), e))?;
        }
        if uses[path.as_path()] == 1 && std::fs::rename(path, &to).is_ok() {
            continue;
        }
        copies.push((path, to));
    }
    // Copies after moves: a file moved away is not also a copy's source (it is used once).
    for (from, to) in copies {
        std::fs::copy(from, &to).map_err(|e| Error::Io(from.clone(), e))?;
    }
    Ok(())
}

fn join(dir: &str, rel: &str) -> String {
    if dir.is_empty() { rel.to_owned() } else { format!("{dir}/{rel}") }
}

/// Every file below `root`: lowercase relative path → (path, relative path as written).
fn index(root: &Path) -> Result<BTreeMap<String, (PathBuf, String)>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, rel)) = stack.pop() {
        let entries = std::fs::read_dir(&dir).map_err(|e| Error::Io(dir.clone(), e))?;
        for entry in entries {
            let entry = entry.map_err(|e| Error::Io(dir.clone(), e))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            let rel = join(&rel, &name);
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                stack.push((path, rel));
            } else {
                out.insert(rel.to_lowercase(), (path, rel));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn entry(source: &str, destination: &str, folder: bool, priority: i32) -> FileEntry {
        FileEntry { source: source.into(), destination: destination.into(), folder, priority }
    }

    #[test]
    fn places_files_and_folders_matching_sources_without_case() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        fs::create_dir_all(src.path().join("Option A/Textures/sub")).unwrap();
        fs::write(src.path().join("Option A/Textures/sub/a.dds"), "a").unwrap();
        fs::write(src.path().join("Shared.esp"), "esp").unwrap();
        fs::write(src.path().join("low.ini"), "low").unwrap();
        fs::write(src.path().join("high.ini"), "high").unwrap();
        let plan = [
            entry("option a/textures", "textures", true, 0),
            entry("shared.esp", "Shared.esp", false, 0),
            entry("SHARED.ESP", "copy/Shared.esp", false, 0),
            entry("low.ini", "My.ini", false, 0),
            entry("high.ini", "my.ini", false, 1),
        ];
        apply(&plan, src.path(), dst.path()).unwrap();
        assert_eq!(fs::read_to_string(dst.path().join("textures/sub/a.dds")).unwrap(), "a");
        assert_eq!(fs::read_to_string(dst.path().join("Shared.esp")).unwrap(), "esp");
        assert_eq!(fs::read_to_string(dst.path().join("copy/Shared.esp")).unwrap(), "esp");
        assert_eq!(fs::read_to_string(dst.path().join("my.ini")).unwrap(), "high");
    }

    #[test]
    fn a_missing_file_is_an_error() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        assert!(apply(&[entry("nope.esp", "nope.esp", false, 0)], src.path(), dst.path()).is_err());
    }
}
