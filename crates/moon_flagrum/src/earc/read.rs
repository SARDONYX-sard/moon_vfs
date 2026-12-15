// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Flagrum (GPL-3.0, https://github.com/Kizari/Flagrum):
// - src/Flagrum.Core/Archive/EbonyArchiveReader.cs

//! Reading an archive's file table; the data is left where it is (see [`Source::File`]).

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use super::{
    Archive, COPYGUARD_HASH, Entry, FILE_HEADER_HASH, FILE_HEADER_SIZE, HEADER_SIZE, MAGIC, PROTECTED, Source,
    archive_flags, file_flags,
};
use crate::hash;

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("not an EARC archive: {what}"))
}

/// The 64-byte header's fields used here.
struct Header {
    version: u32,
    count: u32,
    file_headers: u32,
    flags: u32,
    hash: u64,
}

fn header(bytes: &[u8; HEADER_SIZE as usize]) -> io::Result<Header> {
    let u32_at = |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    if u32_at(0) != MAGIC {
        return Err(invalid("magic"));
    }
    let mut hash = [0; 8];
    hash.copy_from_slice(&bytes[40..48]);
    Ok(Header {
        version: u32_at(4),
        count: u32_at(8),
        file_headers: u32_at(16),
        flags: u32_at(32),
        hash: u64::from_le_bytes(hash),
    })
}

/// Whether the archive at `path` was built by Flagrum (`FlagrumModArchive` set).
///
/// # Errors
/// The file cannot be read or is not an archive.
pub fn is_flagrum_archive(path: &Path) -> io::Result<bool> {
    let mut bytes = [0; HEADER_SIZE as usize];
    File::open(path)?.read_exact(&mut bytes)?;
    Ok(header(&bytes)?.flags & archive_flags::FLAGRUM_MOD_ARCHIVE != 0)
}

/// Reads the archive at `path`: its header and file table, the data left in the file.
///
/// # Errors
/// The file cannot be read or is not an archive.
pub fn read(path: &Path) -> io::Result<Archive> {
    let mut file = File::open(path)?;
    let mut head = [0; HEADER_SIZE as usize];
    file.read_exact(&mut head)?;
    let h = header(&head)?;
    let table_len = usize::try_from(h.count).map_err(|_| invalid("count"))? * FILE_HEADER_SIZE as usize;
    let mut table = vec![0; table_len];
    file.seek(SeekFrom::Start(u64::from(h.file_headers)))?;
    file.read_exact(&mut table)?;
    let mut whole = Vec::new();
    file.seek(SeekFrom::Start(0))?;
    // Strings sit between the table and the data; read up to the data's start.
    let strings_end = table
        .as_chunks::<{ FILE_HEADER_SIZE as usize }>()
        .0
        .iter()
        .map(|t| u64::from(u32_at(t, 20)).max(u64::from(u32_at(t, 32))) + 1024)
        .max()
        .unwrap_or(0);
    file.take(strings_end).read_to_end(&mut whole)?;

    let protected = h.version & PROTECTED != 0;
    let mut chain = FILE_HEADER_HASH ^ h.hash;
    if h.flags & archive_flags::COPYGUARD != 0 {
        chain ^= COPYGUARD_HASH;
    }
    let mut archive = Archive { version: h.version, flags: h.flags, files: Default::default() };
    archive.files.reserve(h.count as usize);
    for t in table.as_chunks::<{ FILE_HEADER_SIZE as usize }>().0 {
        let id = u64_at(t, 0);
        let (mut size, mut processed) = (u32_at(t, 8), u32_at(t, 12));
        let mut flags = u32_at(t, 16);
        let mut offset = u64_at(t, 24);
        if flags & file_flags::COMPRESSED_STORED != 0 {
            flags |= file_flags::COMPRESSED;
        }
        if flags & file_flags::MASK_PROTECTED == 0 && protected {
            let sub = hash::merge(chain, id);
            size ^= (sub >> 32) as u32;
            processed ^= sub as u32;
            chain = hash::merge(sub, !id);
            offset ^= chain;
        }
        let uri = c_string(&whole, u32_at(t, 20))?;
        let relative_path = c_string(&whole, u32_at(t, 32))?;
        let entry = Entry {
            uri: uri.to_owned(),
            relative_path: relative_path.to_owned(),
            size,
            flags,
            key: u16::from_le_bytes([t[38], t[39]]),
            localization_type: t[36],
            locale: t[37],
            data: Source::File { path: path.to_path_buf(), offset, len: u64::from(processed) },
        };
        archive.files.insert(hash::asset_id(uri), entry);
    }
    Ok(archive)
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

fn u64_at(b: &[u8], i: usize) -> u64 {
    let mut v = [0; 8];
    v.copy_from_slice(&b[i..i + 8]);
    u64::from_le_bytes(v)
}

fn c_string(bytes: &[u8], at: u32) -> io::Result<&str> {
    let rest = bytes.get(at as usize..).ok_or_else(|| invalid("string offset"))?;
    let len = rest.iter().position(|&b| b == 0).ok_or_else(|| invalid("unterminated string"))?;
    std::str::from_utf8(&rest[..len]).map_err(|_| invalid("string encoding"))
}
