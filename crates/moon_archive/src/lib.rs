//! Extract mod archives (zip, 7z, rar) into a directory.
//!
//! * **Safe**: entries whose path would leave the destination (`../`, absolute paths) are
//!   skipped, never written: archives come from the internet.
//! * **Fast**: zip entries are independent, so they are inflated in parallel (one file handle
//!   per worker); a large texture pack is bound by the disk, not by one core. 7z archives are
//!   usually solid (one stream), which must be read in order; their files are written in
//!   parallel.

mod progress;
mod sevenz;

use std::{
    fs::File,
    io,
    path::{Component, Path, PathBuf},
};

use progress::{Counter, Counting};
pub use progress::{Progress, Step};
use rayon::prelude::*;

// unrar's C++ code calls the registry and crypto APIs of advapi32, which `unrar_sys` does not
// link when the CRT is static (see `.cargo/config.toml`).
#[cfg(windows)]
#[link(name = "advapi32")]
unsafe extern "C" {}

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },

    #[error("{path}: {message}")]
    Archive { path: PathBuf, message: String },

    #[error("{0}: unsupported archive type (zip, 7z and rar are)")]
    Unsupported(PathBuf),
}

/// Archive kinds, by file extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Zip,
    SevenZip,
    Rar,
}

impl Kind {
    /// The kind of `path` by extension, `None` for anything else.
    pub fn of(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "zip" => Some(Self::Zip),
            "7z" => Some(Self::SevenZip),
            "rar" => Some(Self::Rar),
            _ => None,
        }
    }
}

/// Whether `path` looks like an archive this crate extracts.
pub fn is_archive(path: &Path) -> bool {
    Kind::of(path).is_some()
}

/// Extract `archive` into `dest` (created if missing).
///
/// # Errors
/// Fails on an unknown archive type, a broken archive, or a write error.
pub fn extract(archive: &Path, dest: &Path) -> Result<()> {
    extract_with(archive, dest, &|_| {})
}

/// [`extract`], telling `progress` how far it is.
///
/// # Errors
/// As [`extract`].
pub fn extract_with(archive: &Path, dest: &Path, progress: Progress<'_>) -> Result<()> {
    std::fs::create_dir_all(dest).map_err(|source| Error::Io { path: dest.to_path_buf(), source })?;
    match Kind::of(archive).ok_or_else(|| Error::Unsupported(archive.to_path_buf()))? {
        Kind::Zip => zip(archive, dest, progress),
        Kind::SevenZip => sevenz::extract(archive, dest, progress),
        Kind::Rar => rar(archive, dest, progress),
    }
}

fn failed(path: &Path, e: impl std::fmt::Display) -> Error {
    Error::Archive { path: path.to_path_buf(), message: e.to_string() }
}

fn zip(archive: &Path, dest: &Path, progress: Progress<'_>) -> Result<()> {
    let open = || -> Result<zip::ZipArchive<File>> {
        let file = File::open(archive).map_err(|source| Error::Io { path: archive.to_path_buf(), source })?;
        zip::ZipArchive::new(file).map_err(|e| failed(archive, e))
    };
    let (count, counter) = {
        let mut zip = open()?;
        let count = zip.len();
        let sizes = (0..count).filter_map(|i| zip.by_index_raw(i).ok().filter(|e| !e.is_dir()).map(|e| e.size()));
        (count, Counter::new(sizes, progress))
    };
    let threads = rayon::current_num_threads().max(1);
    let chunk = count.div_ceil(threads).max(1);
    // Each worker opens its own handle: a `ZipArchive` reads through one cursor.
    (0..count).collect::<Vec<_>>().par_chunks(chunk).try_for_each(|indexes| {
        let mut zip = open()?;
        for &i in indexes {
            let entry = zip.by_index(i).map_err(|e| failed(archive, e))?;
            // `enclosed_name` is `None` for paths that would escape `dest`.
            let Some(rel) = entry.enclosed_name() else { continue };
            let out = dest.join(rel);
            if entry.is_dir() {
                std::fs::create_dir_all(&out).map_err(|source| Error::Io { path: out.clone(), source })?;
                continue;
            }
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent).map_err(|source| Error::Io { path: parent.to_path_buf(), source })?;
            }
            let mut file = File::create(&out).map_err(|source| Error::Io { path: out.clone(), source })?;
            let mut entry = Counting { inner: entry, counter: &counter };
            io::copy(&mut entry, &mut file).map_err(|source| Error::Io { path: out.clone(), source })?;
            counter.add(1, 0);
        }
        Ok(())
    })
}

fn rar(archive: &Path, dest: &Path, progress: Progress<'_>) -> Result<()> {
    // A listing pass first for the total: it reads only the headers.
    let sizes = unrar::Archive::new(archive)
        .open_for_listing()
        .map_err(|e| failed(archive, e))?
        .filter_map(std::result::Result::ok)
        .filter(|e| e.is_file())
        .map(|e| e.unpacked_size);
    let counter = Counter::new(sizes, progress);
    let mut open = unrar::Archive::new(archive).open_for_processing().map_err(|e| failed(archive, e))?;
    while let Some(header) = open.read_header().map_err(|e| failed(archive, e))? {
        let entry = header.entry();
        let size = entry.unpacked_size;
        open = if entry.is_file() && is_enclosed(&entry.filename) {
            let next = header.extract_with_base(dest).map_err(|e| failed(archive, e))?;
            counter.add(1, size);
            next
        } else {
            // Directories are created with their files; escaping paths are skipped.
            header.skip().map_err(|e| failed(archive, e))?
        };
    }
    Ok(())
}

/// A relative path that stays inside its base (no root, no `..`).
fn is_enclosed(path: &Path) -> bool {
    path.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    #[test]
    fn extracts_zip_and_skips_escaping_entries() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("mod.zip");
        let mut zip = zip::ZipWriter::new(File::create(&archive).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for (name, body) in [("Data/a.esp", "a"), ("Data/textures/b.dds", "b"), ("../evil.txt", "x")] {
            zip.start_file(name, options).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();

        let out = dir.path().join("out");
        let last = std::sync::Mutex::new(Step::default());
        extract_with(&archive, &out, &|step| {
            let mut last = last.lock().unwrap();
            (last.files, last.bytes) = (last.files.max(step.files), last.bytes.max(step.bytes));
            (last.total_files, last.total_bytes) = (step.total_files, step.total_bytes);
        })
        .unwrap();
        // The escaping entry is in the archive, so in the totals, but never written.
        assert_eq!(*last.lock().unwrap(), Step { files: 2, total_files: 3, bytes: 2, total_bytes: 3 });
        assert_eq!(std::fs::read_to_string(out.join("Data/textures/b.dds")).unwrap(), "b");
        assert!(!dir.path().join("evil.txt").exists());
        assert!(is_archive(Path::new("X.7Z")) && !is_archive(Path::new("x.txt")));
        assert!(!is_enclosed(Path::new("../a")) && is_enclosed(Path::new("a/b")));
    }
}
