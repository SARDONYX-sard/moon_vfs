// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Flagrum (GPL-3.0, https://github.com/Kizari/Flagrum):
// - src/Flagrum.Application/Features/ModManager/Mod/FmodFragment.cs

//! A mod file's fragment (`.ffg`): the file already processed (compressed or encrypted) the
//! way the archive stores it, so building an archive copies its bytes as they are.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

const MAGIC: &[u8; 4] = b"FFG ";
/// The data starts at the first 128-byte boundary after the relative path.
const DATA_ALIGN: u64 = 128;
/// Bytes read for the header; a relative path is far shorter.
const HEADER_READ: usize = 1024;

/// A fragment's header; the data is `processed_size` bytes at `data_offset` of the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fragment {
    pub original_size: u32,
    pub processed_size: u32,
    /// `EbonyArchiveFileFlags` of the processed data.
    pub flags: u32,
    pub key: u16,
    /// The path the archive records for the file (may be empty).
    pub relative_path: String,
    pub data_offset: u64,
}

impl Fragment {
    /// Reads the header of the fragment at `path`.
    ///
    /// # Errors
    /// The file cannot be read or is not a fragment.
    pub fn read_header(path: &Path) -> io::Result<Self> {
        let mut head = Vec::with_capacity(HEADER_READ);
        File::open(path)?.take(HEADER_READ as u64).read_to_end(&mut head)?;
        Self::parse_header(&head).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not a Flagrum fragment"))
    }

    /// Parses a header from the first bytes of a fragment.
    #[must_use]
    pub fn parse_header(head: &[u8]) -> Option<Self> {
        if head.get(..4)? != MAGIC {
            return None;
        }
        let u32_at = |at: usize| head.get(at..)?.first_chunk().map(|b| u32::from_le_bytes(*b));
        let original_size = u32_at(8)?;
        let processed_size = u32_at(12)?;
        let flags = u32_at(16)?;
        let key = head.get(20..22).map(|b| u16::from_le_bytes([b[0], b[1]]))?;
        // The path starts at 16-byte alignment after the 22 bytes above.
        let rest = head.get(32..)?;
        let len = rest.iter().position(|&b| b == 0)?;
        let relative_path = String::from_utf8(rest[..len].to_vec()).ok()?;
        // After the path's NUL.
        let end = (len as u64).checked_add(32 + 1)?;
        let data_offset = end.checked_next_multiple_of(DATA_ALIGN)?;
        Some(Self { original_size, processed_size, flags, key, relative_path, data_offset })
    }
}

#[cfg(test)]
#[expect(clippy::arithmetic_side_effects, reason = "an overflow fails the test")]
pub(crate) mod tests {
    use super::*;

    /// A fragment file's bytes.
    pub(crate) fn fragment(flags: u32, key: u16, relative_path: &str, data: &[u8]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(MAGIC);
        b.extend_from_slice(&1u32.to_le_bytes());
        b.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
        b.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
        b.extend_from_slice(&flags.to_le_bytes());
        b.extend_from_slice(&key.to_le_bytes());
        b.resize(32, 0);
        b.extend_from_slice(relative_path.as_bytes());
        b.push(0);
        b.resize(b.len().div_ceil(128) * 128, 0);
        b.extend_from_slice(data);
        b
    }

    #[test]
    fn data_starts_at_the_boundary_after_the_path() {
        let bytes = fragment(2, 9, "menu/a.btex", b"DATA");
        let f = Fragment::parse_header(&bytes).unwrap();
        assert_eq!((f.flags, f.key, f.processed_size, f.relative_path.as_str()), (2, 9, 4, "menu/a.btex"));
        let at = usize::try_from(f.data_offset).unwrap();
        assert_eq!(&bytes[at..], b"DATA");
        assert!(Fragment::parse_header(b"NOPE").is_none());
    }
}
