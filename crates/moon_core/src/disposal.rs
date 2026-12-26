//! How files the user removes leave the disk: to the recycle bin, or for good.

use std::path::{Path, PathBuf};

use moon_archive::Step;

use crate::error::{Error, IoAt as _, Result};

/// Where removed files go.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Disposal {
    /// The system's recycle bin: a wrong click can be undone there, and the space is not freed.
    #[default]
    RecycleBin,
    /// Deleted at once: the space is free, and nothing brings the files back.
    Permanent,
}

impl Disposal {
    /// Remove a file or a folder with its content. A link (symbolic link, junction) is removed
    /// itself; what it points to stays.
    ///
    /// # Errors
    /// Fails when it does not exist, or when the system refuses, e.g. for a file in use. After
    /// a failed permanent delete, a part of a folder may be gone.
    pub fn remove(self, path: &Path) -> Result<()> {
        match self {
            Self::RecycleBin => trash::delete(path)
                .map_err(|e| Error::Invalid(format!("{}: cannot move to the recycle bin: {e}", path.display()))),
            // Not followed: a link to a folder is no `is_dir` here.
            Self::Permanent if std::fs::symlink_metadata(path).at(path)?.is_dir() => {
                std::fs::remove_dir_all(path).at(path)
            }
            // Windows removes a link to a folder as an (empty) folder, not as a file.
            Self::Permanent => {
                std::fs::remove_file(path).or_else(|e| std::fs::remove_dir(path).map_err(|_| e)).at(path)
            }
        }
    }

    /// [`Self::remove`] for many paths; one that fails does not stop the others.
    ///
    /// # Errors
    /// Every failure, one per line.
    pub fn remove_all(self, paths: &[PathBuf]) -> Result<()> {
        // One call for all: the system shows and undoes them as one operation.
        if self == Self::RecycleBin && !paths.is_empty() {
            return trash::delete_all(paths).map_err(|e| Error::Invalid(format!("recycle bin: {e}")));
        }

        let failed: Vec<String> =
            paths.iter().filter_map(|path| self.remove(path).err()).map(|e| e.to_string()).collect();
        if failed.is_empty() { Ok(()) } else { Err(Error::Invalid(failed.join("\n"))) }
    }

    /// [`Self::remove_all`] for big folders, telling how many files are gone.
    ///
    /// A permanent delete goes entry by entry (each mod of a mods folder) and reports after
    /// each. The recycle bin takes a folder whole, so that it is restored whole: that is one
    /// call to the system, which tells nothing until it is over, and `progress` is not called.
    ///
    /// # Errors
    /// As [`Self::remove_all`].
    pub fn remove_all_with(self, paths: &[PathBuf], progress: impl Fn(Step)) -> Result<()> {
        if self == Self::RecycleBin {
            return self.remove_all(paths);
        }

        let units: Vec<Unit> = paths.iter().flat_map(|path| units_of(path)).collect();
        let mut step = Step { total_files: units.iter().map(|unit| unit.files).sum(), ..Step::default() };
        progress(step);

        let mut failed = Vec::new();
        for unit in &units {
            // A folder that kept an entry cannot go; the entry's own error is the one to tell.
            if unit.emptied && failed.iter().any(|(path, _): &(&Path, String)| path.starts_with(&unit.path)) {
                continue;
            }
            match self.remove(&unit.path) {
                Ok(()) => step.files = step.files.saturating_add(unit.files),
                Err(e) => failed.push((&unit.path, e.to_string())),
            }
            progress(step);
        }
        if failed.is_empty() {
            return Ok(());
        }
        let errors: Vec<String> = failed.into_iter().map(|(_, e)| e).collect();
        Err(Error::Invalid(errors.join("\n")))
    }
}

/// What [`Disposal::remove_all_with`] removes between two reports.
struct Unit {
    path: PathBuf,
    /// The files in it, at any depth.
    files: u64,
    /// A folder whose entries are units before it: only the empty folder is left.
    emptied: bool,
}

/// The entries of the folder `path`, then the folder itself; just itself for anything else.
fn units_of(path: &Path) -> Vec<Unit> {
    let is_dir = std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir());
    let mut units = Vec::new();
    if is_dir {
        units.extend(std::fs::read_dir(path).into_iter().flatten().flatten().map(|entry| {
            let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
            let path = entry.path();
            Unit { files: if is_dir { count_files(&path) } else { 1 }, path, emptied: false }
        }));
    }
    units.push(Unit { path: path.to_path_buf(), files: u64::from(!is_dir), emptied: is_dir });
    units
}

/// The files below `dir`. A link counts as one: what it points to is not deleted. A folder that
/// cannot be read counts as empty, as the count is only for the progress.
fn count_files(dir: &Path) -> u64 {
    let mut count = 0_u64;
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                dirs.push(entry.path());
            } else {
                count = count.saturating_add(1);
            }
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_does_not_stop_the_others() {
        let tmp = tempfile::tempdir().unwrap();
        let (dir, missing, file) = (tmp.path().join("dir"), tmp.path().join("missing"), tmp.path().join("file"));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/a.txt"), "a").unwrap();
        std::fs::write(&file, "b").unwrap();

        let error = Disposal::Permanent.remove_all(&[dir.clone(), missing, file.clone()]).unwrap_err();
        assert!(error.to_string().contains("missing"));
        assert!(!dir.exists() && !file.exists());
        Disposal::Permanent.remove_all(&[]).unwrap();
    }

    #[test]
    fn progress_counts_the_files_of_every_entry() {
        let tmp = tempfile::tempdir().unwrap();
        let mods = tmp.path().join("mods");
        for file in ["A/meshes/a.nif", "A/a.esp", "B/b.esp", "loose.txt"] {
            let file = mods.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "x").unwrap();
        }

        let steps = std::cell::RefCell::new(Vec::new());
        Disposal::Permanent.remove_all_with(std::slice::from_ref(&mods), |step| steps.borrow_mut().push(step)).unwrap();
        assert!(!mods.exists());
        let steps = steps.into_inner();
        // The start, the three entries and the emptied folder.
        assert_eq!(steps.len(), 5);
        assert!(steps.iter().all(|s| s.total_files == 4));
        assert!(steps.is_sorted_by_key(|s| s.files));
        assert_eq!((steps[0].files, steps[4].files), (0, 4));
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_is_removed_without_its_target() {
        let tmp = tempfile::tempdir().unwrap();
        let (target, link) = (tmp.path().join("target"), tmp.path().join("link"));
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("keep.txt"), "keep").unwrap();
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(&target).output();
        assert!(made.unwrap().status.success());

        Disposal::Permanent.remove(&link).unwrap();
        assert!(!link.exists());
        assert!(target.join("keep.txt").is_file());
    }
}
