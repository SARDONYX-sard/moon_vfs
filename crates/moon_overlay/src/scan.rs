//! Reading mod directories into file indexes.
//!
//! A scan is the only I/O-bound step of the overlay, so it is done once per mod and the result
//! ([`ModFiles`]) is shared behind an `Arc` by the caller. The rest of the pipeline only clones
//! `Arc<str>` keys from it, which never allocates.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use rayon::prelude::*;

use crate::path::{SEP, fold_into};

/// Files at the top of a mod directory that belong to the manager, not to the game.
///
/// `meta.ini` is MO2's per-mod metadata file; keeping MO2's name lets an existing MO2 mods
/// directory be used as is without it leaking into the game's data directory.
const IGNORED_ROOT_FILES: &[&str] = &["meta.ini"];

/// MO2's suffix for a file hidden from the game: renamed, not deleted, so it can come back.
pub const HIDDEN_SUFFIX: &str = ".mohidden";

/// Whether a file or folder name carries [`HIDDEN_SUFFIX`] (any case).
fn is_hidden(name: &str) -> bool {
    let stem = name.len().checked_sub(HIDDEN_SUFFIX.len()).filter(|&stem| stem > 0);
    stem.and_then(|stem| name.get(stem..)).is_some_and(|end| end.eq_ignore_ascii_case(HIDDEN_SUFFIX))
}

/// One file of a mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    /// Case-folded relative path (see [`crate::path`]): the identity used for conflicts.
    pub key: Arc<str>,
    /// Relative path with the casing found on disk, `/` separated: shown to the user and used
    /// to build the real source path.
    pub rel: Arc<str>,
}

/// The files of one mod directory, sorted by `key`.
///
/// Sorted so that two indexes can be compared or merged in order, and so that a lookup in a
/// single mod (the conflict panel) is a binary search.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModFiles {
    files: Box<[FileEntry]>,
    /// Directory creation time, used as the install date by MO2.
    pub created: Option<std::time::SystemTime>,
    /// Hidden files and folders (`*.mohidden`), relative paths as on disk with the suffix:
    /// not part of the overlay, listed so they can be shown and unhidden.
    hidden: Box<[Arc<str>]>,
}

impl ModFiles {
    /// Build an index from entries in any order. Entries with the same key keep the first one:
    /// on a case-sensitive file system a mod may contain `a.txt` and `A.txt`, which the game
    /// (case-insensitive) would see as one file anyway.
    pub fn from_entries(mut files: Vec<FileEntry>) -> Self {
        files.sort_unstable_by(|a, b| a.key.cmp(&b.key));
        files.dedup_by(|b, a| a.key == b.key);
        Self { files: files.into_boxed_slice(), ..Self::default() }
    }

    /// The hidden files and folders, sorted.
    pub fn hidden(&self) -> &[Arc<str>] {
        &self.hidden
    }

    /// The entries, sorted by key. A slice (not only an iterator) lets list views index rows
    /// directly instead of collecting them every frame.
    pub fn as_slice(&self) -> &[FileEntry] {
        &self.files
    }

    pub fn iter(&self) -> std::slice::Iter<'_, FileEntry> {
        self.files.iter()
    }

    pub const fn len(&self) -> usize {
        self.files.len()
    }

    pub const fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Take the files below the top folder `dir` (folded, e.g. `root`) out of the index and
    /// return them, paths unchanged: files a mod puts somewhere else than the target.
    pub fn split_off_dir(&mut self, dir: &str) -> Vec<FileEntry> {
        let below = |f: &FileEntry| {
            f.key.len() > dir.len().saturating_add(1) && f.key.starts_with(dir) && f.key.as_bytes()[dir.len()] == b'/'
        };
        if !self.files.iter().any(below) {
            return Vec::new();
        }
        let (taken, kept): (Vec<FileEntry>, Vec<FileEntry>) =
            std::mem::take(&mut self.files).into_vec().into_iter().partition(below);
        self.files = kept.into_boxed_slice();
        taken
    }

    /// Look a folded key up in this mod.
    pub fn get(&self, key: &str) -> Option<&FileEntry> {
        self.files.binary_search_by(|f| (*f.key).cmp(key)).ok().map(|i| &self.files[i])
    }
}

/// Read every file below `root` into an index.
///
/// The walk is iterative (an explicit stack) so deep mod trees cannot overflow the thread stack,
/// and it uses `DirEntry::file_type`, which on Windows and most Linux file systems comes from the
/// directory listing itself and costs no extra `stat` per file.
///
/// # Errors
/// Fails if `root` cannot be listed. Subdirectories that cannot be read are skipped, so one
/// locked folder does not hide the rest of the mod.
pub fn scan_dir(root: &Path) -> io::Result<ModFiles> {
    let mut entries = Vec::new();
    let mut hidden = Vec::new();
    let mut stack: Vec<(PathBuf, String)> = Vec::new();

    read_level(root, "", &mut stack, &mut entries, &mut hidden)?;
    while let Some((dir, rel)) = stack.pop() {
        // Errors below the root are not fatal: see the doc comment.
        let _ = read_level(&dir, &rel, &mut stack, &mut entries, &mut hidden);
    }
    hidden.sort_unstable();
    let mut files = ModFiles::from_entries(entries);
    files.hidden = hidden.into_boxed_slice();
    files.created = fs::metadata(root).and_then(|m| m.created()).ok();
    Ok(files)
}

/// List one directory: files go to `entries`, subdirectories onto `stack`.
fn read_level(
    dir: &Path,
    rel_dir: &str,
    stack: &mut Vec<(PathBuf, String)>,
    entries: &mut Vec<FileEntry>,
    hidden: &mut Vec<Arc<str>>,
) -> io::Result<()> {
    // Reused for every entry: only the strings that are kept are allocated.
    let (mut rel, mut key) = (String::new(), String::new());
    if !rel_dir.is_empty() {
        rel.push_str(rel_dir);
        rel.push(SEP);
    }
    let prefix = rel.len();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        // Names that are not valid Unicode cannot be named by the games' APIs we target either.
        let Ok(name) = entry.file_name().into_string() else { continue };
        rel.truncate(prefix);
        rel.push_str(&name);

        let file_type = entry.file_type()?;
        // A symlink is followed once to know what it points at; broken links are skipped.
        let is_dir = if file_type.is_symlink() {
            match fs::metadata(entry.path()) {
                Ok(meta) => meta.is_dir(),
                Err(_) => continue,
            }
        } else {
            file_type.is_dir()
        };

        // Hidden files and folders are left out of the overlay (a hidden folder with all of
        // its content), as in MO2.
        if is_hidden(&rel) {
            hidden.push(Arc::from(rel.as_str()));
            continue;
        }
        if is_dir {
            stack.push((entry.path(), rel.clone()));
            continue;
        }
        if rel_dir.is_empty() && IGNORED_ROOT_FILES.iter().any(|f| f.eq_ignore_ascii_case(&rel)) {
            continue;
        }
        key.clear();
        fold_into(&rel, &mut key);
        let shown: Arc<str> = Arc::from(rel.as_str());
        // Many mods pack lower-case paths: the key is then the same string.
        let key = if key == rel { Arc::clone(&shown) } else { Arc::from(key.as_str()) };
        entries.push(FileEntry { key, rel: shown });
    }
    Ok(())
}

/// Scan many mod directories in parallel, keeping the input order in the output.
///
/// One task per mod: mods are independent and their sizes vary a lot, which suits rayon's work
/// stealing better than splitting inside a mod.
pub fn scan_dirs<P: AsRef<Path> + Sync>(roots: &[P]) -> Vec<io::Result<ModFiles>> {
    roots.par_iter().map(|root| scan_dir(root.as_ref())).collect()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn write(root: &Path, rel: &str) {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, rel).unwrap();
    }

    #[test]
    fn split_off_dir_takes_only_that_top_folder() {
        let dir = tempfile::tempdir().unwrap();
        for rel in ["Root/d3d11.dll", "Root/enbseries/a.ini", "rootless.esp", "textures/root/x.dds"] {
            write(dir.path(), rel);
        }
        let mut files = scan_dir(dir.path()).unwrap();
        let taken = files.split_off_dir("root");
        let taken: Vec<&str> = taken.iter().map(|f| &*f.rel).collect();
        assert_eq!(taken, ["Root/d3d11.dll", "Root/enbseries/a.ini"]);
        let kept: Vec<&str> = files.iter().map(|f| &*f.key).collect();
        assert_eq!(kept, ["rootless.esp", "textures/root/x.dds"]);
        assert!(files.split_off_dir("root").is_empty());
    }

    #[test]
    fn scan_skips_meta_ini_and_folds_keys() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "meta.ini");
        write(dir.path(), "Textures/A.dds");
        write(dir.path(), "sub/meta.ini"); // only the root one belongs to the manager

        let files = scan_dir(dir.path()).unwrap();
        let keys: Vec<&str> = files.iter().map(|f| &*f.key).collect();
        assert_eq!(keys, ["sub/meta.ini", "textures/a.dds"]);
        let shared: Vec<bool> = files.iter().map(|f| Arc::ptr_eq(&f.key, &f.rel)).collect();
        assert_eq!(shared, [true, false], "a lower-case path is stored once");

        write(dir.path(), "Textures/b.dds.mohidden");
        write(dir.path(), "old.MOHIDDEN/c.dds");
        let files = scan_dir(dir.path()).unwrap();
        assert_eq!(files.as_slice().len(), 2);
        assert_eq!(
            files.hidden().iter().map(|h| &**h).collect::<Vec<_>>(),
            ["Textures/b.dds.mohidden", "old.MOHIDDEN"]
        );
        assert_eq!(&*files.get("textures/a.dds").unwrap().rel, "Textures/A.dds");
    }
}
