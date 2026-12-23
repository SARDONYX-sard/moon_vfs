// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Flagrum (GPL-3.0, https://github.com/Kizari/Flagrum):
// - src/Flagrum.Core/Persistence/MemoryPackHelper.cs (zstd around MemoryPack, UTF-8 strings)

//! A reader for the subset of [MemoryPack](https://github.com/Cysharp/MemoryPack)'s wire format
//! Flagrum's files use: object and union headers, little-endian numbers, GUIDs, strings and
//! collections.

use std::borrow::Cow;
use std::fmt;

/// MemoryPack's marker for a null object, union or collection.
const NULL_OBJECT: u8 = 255;

/// A malformed or truncated MemoryPack buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackError {
    /// Byte offset the read failed at.
    pub at: usize,
    /// What was being read.
    pub what: &'static str,
}

impl fmt::Display for PackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "malformed MemoryPack data at byte {}: {}", self.at, self.what)
    }
}

impl std::error::Error for PackError {}

/// Result of a read.
pub type Result<T> = std::result::Result<T, PackError>;

/// A cursor over MemoryPack bytes; strings borrow from them when they are UTF-8.
#[derive(Debug)]
pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    /// Reads `bytes` from the start.
    #[must_use]
    pub(crate) const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    /// The current offset.
    #[must_use]
    pub(crate) const fn at(&self) -> usize {
        self.at
    }

    /// Fails with `what` at the current offset.
    #[must_use]
    pub(crate) const fn error(&self, what: &'static str) -> PackError {
        PackError { at: self.at, what }
    }

    /// The next `n` bytes.
    pub(crate) fn take(&mut self, n: usize, what: &'static str) -> Result<&'a [u8]> {
        let end = self.at.checked_add(n).filter(|&end| end <= self.bytes.len()).ok_or_else(|| self.error(what))?;
        let slice = &self.bytes[self.at..end];
        self.at = end;
        Ok(slice)
    }

    fn array<const N: usize>(&mut self, what: &'static str) -> Result<[u8; N]> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N, what)?);
        Ok(out)
    }

    /// One byte.
    pub(crate) fn u8(&mut self, what: &'static str) -> Result<u8> {
        Ok(self.take(1, what)?[0])
    }

    /// A `bool` (one byte).
    pub(crate) fn bool(&mut self, what: &'static str) -> Result<bool> {
        Ok(self.u8(what)? != 0)
    }

    /// A little-endian `i32` (also enums backed by `int`).
    pub(crate) fn i32(&mut self, what: &'static str) -> Result<i32> {
        self.array(what).map(i32::from_le_bytes)
    }

    /// A little-endian `u32` (also enums backed by `uint`).
    pub(crate) fn u32(&mut self, what: &'static str) -> Result<u32> {
        self.array(what).map(u32::from_le_bytes)
    }

    /// A little-endian `i64`.
    pub(crate) fn i64(&mut self, what: &'static str) -> Result<i64> {
        self.array(what).map(i64::from_le_bytes)
    }

    /// A .NET `Guid` (16 bytes, in its own mixed-endian layout).
    pub(crate) fn guid(&mut self, what: &'static str) -> Result<Guid> {
        self.array(what).map(Guid)
    }

    /// An object header: its member count, `None` for null.
    pub(crate) fn object(&mut self, what: &'static str) -> Result<Option<u8>> {
        let header = self.u8(what)?;
        Ok((header != NULL_OBJECT).then_some(header))
    }

    /// A union header: the tag of the concrete type, `None` for null.
    pub(crate) fn union(&mut self, what: &'static str) -> Result<Option<u8>> {
        match self.u8(what)? {
            NULL_OBJECT => Ok(None),
            250 => {
                let tag = u16::from_le_bytes(self.array(what)?);
                u8::try_from(tag).map(Some).map_err(|_| self.error(what))
            }
            tag => Ok(Some(tag)),
        }
    }

    /// A collection length, `None` for null.
    pub(crate) fn len(&mut self, what: &'static str) -> Result<Option<usize>> {
        let len = self.i32(what)?;
        if len == -1 {
            return Ok(None);
        }
        usize::try_from(len).map(Some).map_err(|_| self.error(what))
    }

    /// A string: UTF-8 (borrowed) or UTF-16; null reads as empty.
    pub(crate) fn string(&mut self, what: &'static str) -> Result<Cow<'a, str>> {
        let header = self.i32(what)?;
        match header {
            0 | -1 => Ok(Cow::Borrowed("")),
            len if len > 0 => {
                // UTF-16: `len` code units.
                let units = usize::try_from(len).map_err(|_| self.error(what))?;
                let raw = self.take(units.checked_mul(2).ok_or_else(|| self.error(what))?, what)?;
                let units: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)).collect();
                String::from_utf16(&units).map(Cow::Owned).map_err(|_| self.error(what))
            }
            inverted => {
                // UTF-8: `~byte count`, then the UTF-16 length.
                let bytes = usize::try_from(!inverted).map_err(|_| self.error(what))?;
                self.i32(what)?;
                let raw = self.take(bytes, what)?;
                std::str::from_utf8(raw).map(Cow::Borrowed).map_err(|_| self.error(what))
            }
        }
    }
}

/// A .NET `Guid` as stored: the first three fields little-endian.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Guid(pub [u8; 16]);

impl fmt::Display for Guid {
    /// The usual `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx` form, lowercase.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let b = &self.0;
        write!(
            f,
            "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-",
            b[3], b[2], b[1], b[0], b[5], b[4], b[7], b[6], b[8], b[9]
        )?;
        b[10..].iter().try_for_each(|x| write!(f, "{x:02x}"))
    }
}

/// Decompresses one of Flagrum's zstd-wrapped files.
///
/// # Errors
/// The bytes are not a zstd frame.
pub fn unwrap_zstd(bytes: &[u8]) -> std::io::Result<Vec<u8>> {
    zstd::stream::decode_all(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_strings_in_both_encodings_and_guids_in_their_text_form() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(!3i32).to_le_bytes());
        bytes.extend_from_slice(&3i32.to_le_bytes());
        bytes.extend_from_slice(b"abc");
        bytes.extend_from_slice(&2i32.to_le_bytes());
        bytes.extend_from_slice(&[b'h', 0, b'i', 0]);
        bytes.extend_from_slice(&(-1i32).to_le_bytes());
        bytes.extend_from_slice(&[0x67, 0x45, 0x23, 0x01, 0xab, 0x89, 0xef, 0xcd]);
        bytes.extend_from_slice(&[0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef]);
        let mut r = Reader::new(&bytes);
        assert!(matches!(r.string("a").unwrap(), Cow::Borrowed("abc")));
        assert_eq!(r.string("b").unwrap(), "hi");
        assert_eq!(r.string("c").unwrap(), "");
        assert_eq!(r.guid("d").unwrap().to_string(), "01234567-89ab-cdef-0123-456789abcdef");
        assert!(r.u8("end").is_err());
    }
}
