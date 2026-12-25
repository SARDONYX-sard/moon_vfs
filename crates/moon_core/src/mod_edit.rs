//! File moves and bounded UTF-8 replacements within one installed mod.

use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

use crate::file_path::{check, linked};
use rustc_hash::FxHashSet;

use crate::error::{Error, IoAt as _, Result};

#[derive(Debug)]
pub struct FileEdit {
    pub from: String,
    pub to: String,
    /// Literal substitutions applied in order. With no substitutions, the bytes are preserved.
    pub replace: Vec<(String, String)>,
}

const TEXT_LIMIT: usize = 1024 * 1024;
pub(crate) const WORK_PREFIX: &str = ".moon_edit-";

fn invalid(message: impl Into<String>) -> Error {
    Error::Invalid(message.into())
}

pub(crate) fn relative(path: &str) -> Result<PathBuf> {
    let name = path.split('/').next().unwrap_or_default().to_ascii_lowercase();
    if name == "meta.ini" || name.starts_with(WORK_PREFIX) {
        return Err(invalid(format!("Invalid mod file path: {path}")));
    }
    crate::file_path::relative(path)
}

fn write_replacement(path: &Path, output: &Path, rules: &[(String, String)]) -> Result<()> {
    let mut text = String::new();
    File::open(path).at(path)?.take((TEXT_LIMIT + 1) as u64).read_to_string(&mut text).at(path)?;

    if text.len() > TEXT_LIMIT {
        return Err(invalid(format!("Text exceeds 1 MiB: {}", path.display())));
    }

    for (from, to) in rules {
        if from.is_empty() {
            return Err(invalid(format!("Empty text replacement pattern: {}", path.display())));
        }

        let growth = to.len().saturating_sub(from.len());
        let size = growth.saturating_mul(text.matches(from).count()).saturating_add(text.len());
        if size > TEXT_LIMIT {
            return Err(invalid(format!("Text replacement exceeds 1 MiB: {}", path.display())));
        }
        text = text.replace(from, to);
    }
    fs::write(output, text).at(output)
}

// A hard link makes path-only edits cheap. A create-new copy also works on other volumes and
// filesystems. Both paths refuse to replace a file that appeared after validation.
fn place(source: &Path, target: &Path, placed: &mut Vec<PathBuf>) -> Result<()> {
    if fs::hard_link(source, target).is_ok() {
        placed.push(target.to_path_buf());
        return Ok(());
    }
    let mut input = File::open(source).at(source)?;
    let mut output = File::options().write(true).create_new(true).open(target).at(target)?;
    placed.push(target.to_path_buf());
    io::copy(&mut input, &mut output).at(target)?;
    output.sync_all().at(target)
}

struct ValidatedEdit<'a> {
    from: PathBuf,
    to: PathBuf,
    replace: &'a [(String, String)],
}

fn validate<'a>(root: &Path, files: &[String], edits: &'a [FileEdit]) -> Result<Vec<ValidatedEdit<'a>>> {
    let known: FxHashSet<&str> = files.iter().map(String::as_str).collect();
    let mut sources = FxHashSet::default();
    let mut targets = FxHashSet::default();
    let mut paths = Vec::with_capacity(edits.len());

    for edit in edits {
        let (from, to) = (relative(&edit.from)?, relative(&edit.to)?);
        if !known.contains(edit.from.as_str()) || !check(root, &from)?.is_some_and(|meta| meta.is_file()) {
            return Err(invalid(format!("Unknown mod edit source: {}", edit.from)));
        }

        if !sources.insert(edit.from.to_lowercase()) || !targets.insert(edit.to.to_lowercase()) {
            return Err(invalid(format!("Duplicate mod edit path: {} → {}", edit.from, edit.to)));
        }

        paths.push(ValidatedEdit { from, to, replace: &edit.replace });
    }

    let untouched: FxHashSet<String> =
        files.iter().map(|p| p.to_lowercase()).filter(|p| !sources.contains(p)).collect();
    for (edit, path) in edits.iter().zip(&paths) {
        let key = edit.to.to_lowercase();
        let occupied = check(root, &path.to)?.is_some_and(|meta| !meta.is_file() || !sources.contains(&key));
        let file_as_parent = key.match_indices('/').any(|(end, _)| targets.contains(&key[..end]));
        if occupied || untouched.contains(&key) || file_as_parent {
            return Err(invalid(format!("Mod edit destination collision: {}", edit.to)));
        }
    }

    Ok(paths)
}

fn create_parents(root: &Path, path: &Path, created: &mut Vec<PathBuf>) -> Result<()> {
    let Some(parent) = path.parent() else { return Ok(()) };
    let mut dir = root.to_path_buf();

    for part in parent {
        dir.push(part);
        match fs::create_dir(&dir) {
            Ok(()) => created.push(dir.clone()),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                let meta = fs::symlink_metadata(&dir).at(&dir)?;
                if linked(&meta) || !meta.is_dir() {
                    return Err(invalid(format!("Unexpected directory: {}", dir.display())));
                }
            }
            Err(e) => return Err(e).at(&dir),
        }
    }

    Ok(())
}

/// Apply a plan to one mod directory. `files` is the scanned path list for the mod.
///
/// # Errors
/// An invalid or stale path, collision, invalid text, or filesystem error. If rollback also
/// fails, the recovery directory containing the original files is retained and reported.
pub fn apply(root: &Path, files: &[String], edits: &[FileEdit]) -> Result<()> {
    if edits.is_empty() || linked(&fs::symlink_metadata(root).at(root)?) {
        return Err(invalid("Empty mod edit or linked mod directory"));
    }

    let root = root.canonicalize().at(root)?;
    let paths = validate(&root, files, edits)?;
    let parent = root.parent().ok_or_else(|| invalid("Invalid mod directory"))?;
    let work = tempfile::Builder::new().prefix(WORK_PREFIX).tempdir_in(parent).at(parent)?;
    let original = work.path().join("original");
    let modified = work.path().join("modified");
    fs::create_dir(&modified).at(&modified)?;

    for (i, edit) in paths.iter().enumerate() {
        if !edit.replace.is_empty() {
            let source = root.join(&edit.from);
            write_replacement(&source, &modified.join(i.to_string()), edit.replace)?;
        }
    }

    let mut moved = 0usize;
    let mut placed = Vec::new();
    let mut created = Vec::new();
    let result = (|| {
        for edit in &paths {
            check(&root, &edit.from)?;
            let source = root.join(&edit.from);
            let backup = original.join(&edit.from);
            let parent = backup.parent().unwrap_or(&original);
            fs::create_dir_all(parent).at(parent)?;
            fs::rename(&source, &backup).at(&source)?;
            moved = moved.saturating_add(1);
        }

        for (i, edit) in paths.iter().enumerate() {
            check(&root, &edit.to)?;
            create_parents(&root, &edit.to, &mut created)?;

            let source = if edit.replace.is_empty() { original.join(&edit.from) } else { modified.join(i.to_string()) };
            place(&source, &root.join(&edit.to), &mut placed)?;
        }

        Ok(())
    })();

    if let Err(error) = result {
        let mut recovered = true;
        for path in placed {
            recovered &= fs::remove_file(&path).is_ok();
        }

        for dir in created.into_iter().rev() {
            let _ = fs::remove_dir(dir);
        }

        for edit in &paths[..moved] {
            recovered &= place(&original.join(&edit.from), &root.join(&edit.from), &mut Vec::new()).is_ok();
        }

        if !recovered {
            return Err(invalid(format!("{error}. Original files: {}", work.keep().display())));
        }
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(from: &str, to: &str) -> FileEdit {
        FileEdit { from: from.into(), to: to.into(), replace: Vec::new() }
    }

    #[test]
    fn batch_moves_and_utf8_edits_preserve_other_bytes() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("armor");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("src.mesh"), [0xff, 0, 3]).unwrap();
        fs::write(root.join("refs.txt"), "path=src.mesh\r\n").unwrap();
        fs::write(root.join("meta.ini"), "untouched").unwrap();
        let mut refs = edit("refs.txt", "refs.txt");
        refs.replace.push(("src.mesh".into(), "pl200/new.mesh".into()));
        apply(&root, &["src.mesh".into(), "refs.txt".into()], &[edit("src.mesh", "pl200/new.mesh"), refs]).unwrap();
        assert!(!root.join("src.mesh").exists());
        assert_eq!(fs::read(root.join("pl200/new.mesh")).unwrap(), [0xff, 0, 3]);
        assert_eq!(fs::read(root.join("refs.txt")).unwrap(), b"path=pl200/new.mesh\r\n");
        assert_eq!(fs::read(root.join("meta.ini")).unwrap(), b"untouched");
    }

    #[test]
    fn rejects_collisions_traversal_and_bad_text_before_moving_any_file() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("armor");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("a.txt"), "a").unwrap();
        fs::write(root.join("b.txt"), [0xff]).unwrap();
        let files = ["a.txt".into(), "b.txt".into()];
        for target in ["B.TXT", "../outside", "meta.ini", "name:stream", "aux.txt"] {
            assert!(apply(&root, &files, &[edit("a.txt", target)]).is_err(), "{target}");
        }
        let mut bad = edit("b.txt", "moved.txt");
        bad.replace.push(("a".into(), "b".into()));
        assert!(apply(&root, &files, &[edit("a.txt", "other.txt"), bad]).is_err());
        assert_eq!(fs::read(root.join("a.txt")).unwrap(), b"a");
        assert!(!root.join("other.txt").exists());
    }
}
