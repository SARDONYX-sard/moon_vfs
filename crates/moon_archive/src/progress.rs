//! How far an extraction is: files and bytes written of their totals, reported as they go.

use std::{
    io::{self, Read},
    sync::atomic::{AtomicU64, Ordering},
};

/// What is written so far, of what the archive holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Step {
    pub files: u64,
    pub total_files: u64,
    pub bytes: u64,
    pub total_bytes: u64,
}

/// Called with every [`Step`]: first with nothing done, so the totals show at once.
pub type Progress<'a> = &'a (dyn Fn(Step) + Sync);

/// Adds up what the (parallel) writers did.
///
/// Extracted bytes are counted, never the archive's own: a 7z is read far ahead of what is
/// written (and its header sits at the end), so the position in it says nothing.
pub(crate) struct Counter<'a> {
    files: AtomicU64,
    bytes: AtomicU64,
    total_files: u64,
    total_bytes: u64,
    progress: Progress<'a>,
}

impl<'a> Counter<'a> {
    /// `sizes`: the extracted size of each file.
    pub(crate) fn new(sizes: impl Iterator<Item = u64>, progress: Progress<'a>) -> Self {
        let (total_files, total_bytes) =
            sizes.fold((0u64, 0u64), |(n, sum), size| (n.saturating_add(1), sum.saturating_add(size)));
        let counter = Self { files: AtomicU64::new(0), bytes: AtomicU64::new(0), total_files, total_bytes, progress };
        counter.add(0, 0);
        counter
    }

    pub(crate) fn add(&self, files: u64, bytes: u64) {
        (self.progress)(Step {
            files: self.files.fetch_add(files, Ordering::Relaxed).saturating_add(files),
            total_files: self.total_files,
            bytes: self.bytes.fetch_add(bytes, Ordering::Relaxed).saturating_add(bytes),
            total_bytes: self.total_bytes,
        });
    }
}

/// An entry's content, counted as it is read: one file can be most of an archive.
pub(crate) struct Counting<'a, R> {
    pub inner: R,
    pub counter: &'a Counter<'a>,
}

impl<R: Read> Read for Counting<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.counter.add(0, n as u64);
        Ok(n)
    }
}
