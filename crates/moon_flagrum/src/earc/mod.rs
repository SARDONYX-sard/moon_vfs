// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Flagrum (GPL-3.0, https://github.com/Kizari/Flagrum):
// - src/Flagrum.Core/Archive/EbonyArchive.cs, EbonyArchiveWriter.cs, EbonyArchiveReader.cs
// - src/Flagrum.Core/Archive/EbonyArchiveFile.cs, EbonyArchiveHeader.cs
// - src/Flagrum.Abstractions/Archive/EbonyArchiveFlags.cs, EbonyArchiveFileFlags.cs

//! Final Fantasy XV's archives (EARC, magic `CRAF`): an in-memory table of files whose data
//! stays in the files it comes from until the archive is written.

mod read;
mod write;

use std::borrow::Cow;
use std::path::PathBuf;

use rustc_hash::FxHashMap;

pub use read::{is_flagrum_archive, read};

use crate::hash;

/// `EbonyArchiveFlags`.
pub mod archive_flags {
    pub const HAS_LOOSE_DATA: u32 = 1;
    pub const COPYGUARD: u32 = 8;
    /// Set on archives Flagrum builds; Flagrum alone uses it.
    pub const FLAGRUM_MOD_ARCHIVE: u32 = 16;
}

/// `EbonyArchiveFileFlags`.
pub mod file_flags {
    pub const AUTOLOAD: u32 = 1;
    pub const COMPRESSED: u32 = 2;
    pub const REFERENCE: u32 = 4;
    pub const PATCHED: u32 = 16;
    pub const PATCHED_DELETED: u32 = 32;
    pub const ENCRYPTED: u32 = 64;
    pub const MASK_PROTECTED: u32 = 128;
    /// Stored instead of [`COMPRESSED`] in a file header (Flagrum's handling).
    pub const COMPRESSED_STORED: u32 = 256;
}

const MAGIC: u32 = 0x4641_5243;
const VERSION: u32 = 196_628;
/// Version bit of archives whose file headers are obfuscated.
const PROTECTED: u32 = 0x8000_0000;
const COPYGUARD_HASH: u64 = 10_026_789_885_951_819_402;
const FILE_HEADER_HASH: u64 = 14_695_981_039_346_656_037;
const HEADER_SIZE: u32 = 64;
const FILE_HEADER_SIZE: u32 = 40;
const BLOCK_SIZE: u32 = 512;
const CHUNK_SIZE: u32 = 128;

/// Where a file's (already processed) bytes are read from when the archive is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// Bytes held in memory (tiny: removal markers, references).
    Inline(Cow<'static, [u8]>),
    /// `len` bytes at `offset` of the file at `path` (a fragment, or a game archive).
    File { path: PathBuf, offset: u64, len: u64 },
}

impl Source {
    fn len(&self) -> u64 {
        match self {
            Self::Inline(bytes) => bytes.len() as u64,
            Self::File { len, .. } => *len,
        }
    }
}

/// A file in an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub uri: String,
    pub relative_path: String,
    /// Size of the data once read (decompressed / decrypted).
    pub size: u32,
    pub flags: u32,
    pub key: u16,
    pub localization_type: u8,
    pub locale: u8,
    pub data: Source,
}

/// An archive being built.
#[derive(Debug, Clone, Default)]
pub struct Archive {
    pub version: u32,
    pub flags: u32,
    /// Files by [`hash::asset_id`] of the URI they were added with.
    pub files: FxHashMap<u64, Entry>,
}

impl Archive {
    /// An empty archive with obfuscated file headers, as Flagrum creates them.
    #[must_use]
    pub fn new_protected(flags: u32) -> Self {
        Self { version: VERSION | PROTECTED, flags, files: FxHashMap::default() }
    }

    /// Whether file headers are obfuscated.
    #[must_use]
    pub const fn is_protected(&self) -> bool {
        self.version & PROTECTED != 0
    }

    /// Whether a file was added with `uri`.
    #[must_use]
    pub fn has(&self, uri: &str) -> bool {
        self.files.contains_key(&hash::asset_id(uri))
    }

    /// Adds a file unless one with the same URI is there (the first added wins).
    pub fn add(&mut self, uri: &str, entry: Entry) {
        self.files.entry(hash::asset_id(uri)).or_insert(entry);
    }

    /// Adds unprocessed `data` at `uri` with Flagrum's URI and path conventions; data that is
    /// neither compressed nor encrypted needs no processing, which covers removal markers and
    /// references (the only callers).
    pub fn add_raw(&mut self, uri: &str, flags: u32, data: &'static [u8]) {
        let relative_path = default_relative_path(uri);
        let stored_uri = stored_uri(uri);
        let entry = Entry {
            uri: stored_uri.into_owned(),
            relative_path,
            size: u32::try_from(data.len()).unwrap_or(u32::MAX),
            flags,
            key: 0,
            localization_type: 0,
            locale: 0,
            data: Source::Inline(Cow::Borrowed(data)),
        };
        self.add(uri, entry);
    }
}

/// The URI an archive stores for `uri` (`EbonyArchiveFile(string uri)`).
#[must_use]
pub fn stored_uri(uri: &str) -> Cow<'_, str> {
    if uri.contains(".gmdl.gfxbin") || uri.contains(".gmtl.gfxbin") || uri.contains(".exml") {
        Cow::Owned(uri.replace(".gmdl.gfxbin", ".gmdl").replace(".gmtl.gfxbin", ".gmtl").replace(".exml", ".ebex"))
    } else {
        Cow::Borrowed(uri)
    }
}

/// The relative path an archive records for `uri` when none is given
/// (`EbonyArchiveFile.FixRelativePath`).
#[must_use]
pub fn default_relative_path(uri: &str) -> String {
    let path = uri.replace("data://", "");
    let ends = |ext: &str| path.ends_with(ext);
    if ends(".tga") || ends(".tif") || ends(".dds") || ends(".png") {
        path.replace(".tga", ".btex").replace(".tif", ".btex").replace(".dds", ".btex").replace(".png", ".btex")
    } else if ends(".gmtl") {
        path.replace(".gmtl", ".gmtl.gfxbin")
    } else if ends(".gmdl") {
        path.replace(".gmdl", ".gmdl.gfxbin")
    } else if ends(".ebex") {
        path.replace(".ebex", ".exml")
    } else if ends(".ebex@") {
        format!("$archives/{}", path.replace(".ebex@", ".earc"))
    } else if ends(".prefab@") {
        path.replace(".prefab@", ".earc")
    } else if ends(".htpk") {
        path.replace(".htpk", ".earc")
    } else if ends(".max") {
        path.replace(".max", ".win.mab")
    } else if ends(".sax") {
        path.replace(".sax", ".win.sab")
    } else {
        path
    }
}

/// `GetAlignment`: the next multiple of `block` strictly above `offset`.
fn align_above(offset: u64, block: u64) -> u64 {
    offset.saturating_add(1).checked_next_multiple_of(block).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests;
