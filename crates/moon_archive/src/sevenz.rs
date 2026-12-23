//! 7z archives: mostly solid, so one thread decompresses them in order, while others write the
//! files. A mod can hold thousands of small files, and creating those takes longer than the
//! decompression (a virus scanner looks at each).

use std::{
    fs::File,
    io::{self, Read, Seek},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use rustc_hash::FxHashSet;
use sevenz_rust2::{ArchiveEntry, ArchiveReader, Error as SevenZError, Password, default_entry_extract_fn, safe_join};

use crate::{
    Error, Result, failed,
    progress::{Counter, Counting, Progress},
};

/// Files up to this size are handed to the writers; a bigger one is written as it is
/// decompressed, so that it need not fit in memory.
const SMALL: u64 = if cfg!(test) { 1 << 12 } else { 1 << 20 };
/// Files waiting for a writer: with [`SMALL`], at most 64 MB of memory.
const QUEUE: usize = 64;
/// Beyond this the file system gives no more.
const MAX_WRITERS: usize = 8;

/// A file or folder to create.
struct Job {
    entry: ArchiveEntry,
    data: Vec<u8>,
    out: PathBuf,
}

pub(crate) fn extract(archive: &Path, dest: &Path, progress: Progress<'_>) -> Result<()> {
    let file = File::open(archive).map_err(|source| Error::Io { path: archive.to_path_buf(), source })?;
    let reader = ArchiveReader::new(io::BufReader::new(file), Password::empty()).map_err(|e| failed(archive, e))?;
    let entries = &reader.archive().files;
    let sizes = entries.iter().filter(|e| !e.is_directory()).map(ArchiveEntry::size);
    let counter = Counter::new(sizes, progress);
    // The last of two entries with one path wins: they cannot be written at the same time.
    let mut seen = FxHashSet::default();
    let unique = entries.iter().all(|e| seen.insert(e.name().replace('\\', "/").to_lowercase()));
    let writers = if unique { std::thread::available_parallelism().map_or(1, usize::from).min(MAX_WRITERS) } else { 0 };
    unpack(reader, &Target::new(dest), &counter, writers).map_err(|e| failed(archive, e))
}

/// Turns entry names into paths that stay below the destination.
struct Target<'a> {
    dest: &'a Path,
    /// Where names are checked: `dest`, or a folder that does not exist (see [`Self::new`]).
    checked_in: PathBuf,
}

impl<'a> Target<'a> {
    /// [`safe_join`] looks up every folder of a path on the disk, for a link that leads out of
    /// `dest`. For thousands of files that takes longer than extracting them. Nothing here
    /// makes links, so a folder that starts empty has none: only the names are checked then,
    /// by joining them to a folder that is not there.
    fn new(dest: &'a Path) -> Self {
        let empty = std::fs::read_dir(dest).is_ok_and(|mut entries| entries.next().is_none());
        Self { dest, checked_in: if empty { dest.join(".moon_names") } else { dest.to_path_buf() } }
    }

    /// `None` for the destination itself (`./`).
    fn path(&self, entry: &ArchiveEntry) -> Result<Option<PathBuf>, SevenZError> {
        if entry.is_directory() && entry.name().split(['/', '\\']).all(|part| matches!(part, "" | ".")) {
            return Ok(None);
        }
        let checked = safe_join(&self.checked_in, entry.name())?;
        Ok(checked.strip_prefix(&self.checked_in).ok().map(|rel| self.dest.join(rel)))
    }
}

/// Extract with `writers` threads writing the small files; 0: all in order, on this thread.
fn unpack<R: Read + Seek>(
    mut reader: ArchiveReader<R>,
    target: &Target<'_>,
    counter: &Counter<'_>,
    writers: usize,
) -> Result<(), SevenZError> {
    let failure = Mutex::new(None);
    let (tx, rx) = crossbeam_channel::bounded::<Job>(QUEUE);
    let decoded = std::thread::scope(|scope| {
        for _ in 0..writers {
            let (rx, failure) = (rx.clone(), &failure);
            scope.spawn(move || {
                for Job { entry, data, out } in rx {
                    if let Err(e) = write(&entry, &mut &data[..], &out, counter) {
                        failure.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert(e);
                        return;
                    }
                }
            });
        }
        drop(rx);
        // Moved in, so that it closes and the writers end when the decompression does.
        let tx = tx;
        reader.for_each_entries(|entry, data| {
            if failure.lock().unwrap_or_else(PoisonError::into_inner).is_some() {
                return Ok(false);
            }
            let Some(out) = target.path(entry)? else { return Ok(true) };
            if writers == 0 || entry.size() > SMALL {
                write(entry, data, &out, counter)?;
                return Ok(true);
            }
            let mut content = Vec::with_capacity(usize::try_from(entry.size()).unwrap_or(0));
            data.read_to_end(&mut content)?;
            // Closed when every writer failed.
            Ok(tx.send(Job { entry: entry.clone(), data: content, out }).is_ok())
        })
    });
    match failure.into_inner().unwrap_or_else(PoisonError::into_inner) {
        Some(e) => Err(e),
        None => decoded,
    }
}

fn write(entry: &ArchiveEntry, data: &mut dyn Read, out: &PathBuf, counter: &Counter<'_>) -> Result<(), SevenZError> {
    default_entry_extract_fn(entry, &mut Counting { inner: data, counter }, out)?;
    counter.add(u64::from(!entry.is_directory()), 0);
    Ok(())
}

#[cfg(test)]
#[expect(clippy::integer_division_remainder_used, reason = "a test pattern")]
mod tests {
    use super::*;
    use crate::progress::Step;

    /// An archive of small files, one too big for the queue, and an empty folder.
    fn archive(dir: &Path) -> PathBuf {
        let source = dir.join("in");
        std::fs::create_dir_all(source.join("empty")).unwrap();
        for i in 0..200 {
            let sub = source.join(format!("d{}", i % 7));
            std::fs::create_dir_all(&sub).unwrap();
            std::fs::write(sub.join(format!("{i}.txt")), i.to_string()).unwrap();
        }
        std::fs::write(source.join("big.bsa"), vec![7; 10_000]).unwrap();
        let archive = dir.join("mod.7z");
        sevenz_rust2::compress_to_path(&source, &archive).unwrap();
        archive
    }

    #[test]
    fn writes_every_file_and_counts_only_what_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let archive = archive(dir.path());
        let out = dir.path().join("out");
        let steps = Mutex::new(Vec::new());
        extract(&archive, &out, &|step| steps.lock().unwrap().push(step)).unwrap();

        assert!((0..200).all(|i| {
            std::fs::read_to_string(out.join(format!("d{}/{i}.txt", i % 7))).is_ok_and(|text| text == i.to_string())
        }));
        assert_eq!(std::fs::read(out.join("big.bsa")).unwrap(), vec![7; 10_000]);
        assert!(out.join("empty").is_dir());

        let steps = steps.into_inner().unwrap();
        // Reading the header at the archive's end once counted as everything done.
        let start = steps[0];
        assert_eq!((start.files, start.bytes, start.total_files), (0, 0, 201));
        let end = Step { files: 201, bytes: start.total_bytes, ..start };
        assert!(steps.contains(&end));
    }

    #[test]
    fn a_failed_write_is_the_error_and_does_not_hang() {
        let dir = tempfile::tempdir().unwrap();
        let archive = archive(dir.path());
        let out = dir.path().join("out");
        // A folder where a file goes.
        std::fs::create_dir_all(out.join("d3/3.txt")).unwrap();
        for writers in [0, 1, 8] {
            let counter = Counter::new(std::iter::empty(), &|_| {});
            let reader = ArchiveReader::open(&archive, Password::empty()).unwrap();
            let error = unpack(reader, &Target::new(&out), &counter, writers).unwrap_err();
            assert!(error.to_string().contains("3.txt"), "{error}");
        }
    }

    #[test]
    fn names_that_leave_the_destination_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let used = tempfile::tempdir().unwrap();
        std::fs::write(used.path().join("x"), "").unwrap();
        for dest in [dir.path(), used.path()] {
            let target = Target::new(dest);
            for name in ["../evil", "a/../../evil", "/evil", "a\\..\\..\\evil"] {
                assert!(target.path(&ArchiveEntry::new_file(name)).is_err(), "{name}");
            }
            #[cfg(windows)]
            for name in ["C:evil", "a/D:/evil", "x:stream", "a/con.txt"] {
                assert!(target.path(&ArchiveEntry::new_file(name)).is_err(), "{name}");
            }
            assert_eq!(target.path(&ArchiveEntry::new_file("a/b.txt")).unwrap(), Some(dest.join("a/b.txt")));
            assert_eq!(target.path(&ArchiveEntry::new_directory("./")).unwrap(), None);
        }
    }

    /// Only a used folder can hold a link, and there it is looked for.
    #[cfg(unix)]
    #[test]
    fn a_link_in_a_used_destination_is_not_followed() {
        let (dest, outside) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::os::unix::fs::symlink(outside.path(), dest.path().join("link")).unwrap();
        assert!(Target::new(dest.path()).path(&ArchiveEntry::new_file("link/evil")).is_err());
    }
}
