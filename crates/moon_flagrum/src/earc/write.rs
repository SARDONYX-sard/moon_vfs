// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Flagrum (GPL-3.0, https://github.com/Kizari/Flagrum):
// - src/Flagrum.Core/Archive/EbonyArchiveWriter.cs

//! Writing an archive: the layout is computed first, then the file is written front to back,
//! streaming each file's data from where it lives.

use std::fs::File;
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

use super::{
    Archive, BLOCK_SIZE, CHUNK_SIZE, COPYGUARD_HASH, Entry, FILE_HEADER_HASH, FILE_HEADER_SIZE, HEADER_SIZE, MAGIC,
    PROTECTED, Source, align_above, archive_flags, file_flags,
};
use crate::hash;

/// Pointer alignment of the URI and path lists.
const POINTER: u64 = 8;

struct Placed<'a> {
    id: u64,
    entry: &'a Entry,
    uri_offset: u32,
    path_offset: u32,
    data_offset: u64,
    processed_size: u32,
    key: u16,
}

impl Archive {
    /// Writes the archive to `path` (FFXV layout, header hash included).
    ///
    /// # Errors
    /// Writing fails, a data source cannot be read, or the archive exceeds the format's
    /// 32-bit offsets.
    pub fn write(&self, path: &Path) -> io::Result<()> {
        let too_big = || io::Error::new(io::ErrorKind::InvalidData, "archive too large for the EARC format");
        let mut sorted: Vec<(u64, &Entry)> = self.files.values().map(|e| (hash::asset_id(&e.uri), e)).collect();
        sorted.sort_by_key(|&(id, e)| {
            (e.flags & file_flags::AUTOLOAD != 0, e.uri.ends_with(".autoext"), e.flags & file_flags::REFERENCE != 0, id)
        });

        let count = sorted.len() as u64;
        let table_len = count.saturating_mul(u64::from(FILE_HEADER_SIZE));
        let uri_list = u64::from(HEADER_SIZE).saturating_add(align_above(table_len, POINTER));
        let mut placed: Vec<Placed<'_>> = Vec::with_capacity(sorted.len());
        let mut at = 0;
        for &(id, entry) in &sorted {
            let uri_offset = u32::try_from(uri_list.saturating_add(at)).map_err(|_| too_big())?;
            at = at.saturating_add(align_above(entry.uri.len() as u64, POINTER));
            placed.push(Placed { id, entry, uri_offset, path_offset: 0, data_offset: 0, processed_size: 0, key: 0 });
        }
        let path_list = align_above(uri_list.saturating_add(at), POINTER);
        at = 0;
        for p in &mut placed {
            p.path_offset = u32::try_from(path_list.saturating_add(at)).map_err(|_| too_big())?;
            at = at.saturating_add(align_above(p.entry.relative_path.len() as u64, POINTER));
        }
        let data_start = align_above(path_list.saturating_add(at), u64::from(BLOCK_SIZE));
        at = 0;
        for p in &mut placed {
            let len = p.entry.data.len();
            p.processed_size = u32::try_from(len).map_err(|_| too_big())?;
            p.data_offset = data_start.saturating_add(at);
            let processed = p.entry.flags & (file_flags::COMPRESSED | file_flags::ENCRYPTED) != 0;
            p.key = if processed { p.entry.key } else { 0 };
            at = at.saturating_add(align_above(len, u64::from(BLOCK_SIZE)));
        }

        let mut version = self.version;
        if self.flags & archive_flags::COPYGUARD != 0 {
            version |= PROTECTED;
        }
        let mut header = [0u8; HEADER_SIZE as usize];
        let fields = [
            MAGIC,
            version,
            u32::try_from(count).map_err(|_| too_big())?,
            BLOCK_SIZE,
            HEADER_SIZE,
            u32::try_from(uri_list).map_err(|_| too_big())?,
            u32::try_from(path_list).map_err(|_| too_big())?,
            u32::try_from(data_start).map_err(|_| too_big())?,
            self.flags,
            CHUNK_SIZE,
        ];
        for (to, v) in header.as_chunks_mut::<4>().0.iter_mut().zip(fields) {
            *to = v.to_le_bytes();
        }
        let archive_hash = hash::header_hash(&header);
        header[40..48].copy_from_slice(&archive_hash.to_le_bytes());

        let mut out = BufWriter::with_capacity(1 << 20, File::create(path)?);
        out.write_all(&header)?;
        let mut chain = FILE_HEADER_HASH ^ archive_hash;
        if self.flags & archive_flags::COPYGUARD != 0 {
            chain ^= COPYGUARD_HASH;
        }
        let protected = version & PROTECTED != 0;
        for p in &placed {
            let (mut processed, mut offset) = (p.processed_size, p.data_offset);
            // Data stored as it reads is as large as it reads.
            let mut size = if p.entry.flags & (file_flags::COMPRESSED | file_flags::ENCRYPTED) != 0 {
                p.entry.size
            } else {
                processed
            };
            if p.entry.flags & file_flags::MASK_PROTECTED == 0 && protected {
                chain = hash::merge(chain, p.id);
                size ^= (chain >> 32) as u32;
                processed ^= chain as u32;
                chain = hash::merge(chain, !p.id);
                offset ^= chain;
            }
            let mut flags = p.entry.flags;
            if flags & file_flags::COMPRESSED_STORED != 0 {
                flags &= !file_flags::COMPRESSED;
            }
            out.write_all(&p.id.to_le_bytes())?;
            out.write_all(&size.to_le_bytes())?;
            out.write_all(&processed.to_le_bytes())?;
            out.write_all(&flags.to_le_bytes())?;
            out.write_all(&p.uri_offset.to_le_bytes())?;
            out.write_all(&offset.to_le_bytes())?;
            out.write_all(&p.path_offset.to_le_bytes())?;
            out.write_all(&[p.entry.localization_type, p.entry.locale])?;
            out.write_all(&p.key.to_le_bytes())?;
        }
        let mut written = u64::from(HEADER_SIZE).saturating_add(table_len);
        pad_to(&mut out, &mut written, uri_list)?;
        for p in &placed {
            write_string(&mut out, &mut written, &p.entry.uri)?;
        }
        pad_to(&mut out, &mut written, path_list)?;
        for p in &placed {
            write_string(&mut out, &mut written, &p.entry.relative_path)?;
        }
        pad_to(&mut out, &mut written, data_start)?;
        for p in &placed {
            copy_data(&mut out, &p.entry.data)?;
            written = written.saturating_add(u64::from(p.processed_size));
            pad_to(
                &mut out,
                &mut written,
                p.data_offset.saturating_add(align_above(u64::from(p.processed_size), u64::from(BLOCK_SIZE))),
            )?;
        }
        out.flush()
    }
}

fn write_string(out: &mut impl Write, written: &mut u64, value: &str) -> io::Result<()> {
    out.write_all(value.as_bytes())?;
    let end = written.saturating_add(align_above(value.len() as u64, POINTER));
    *written = written.saturating_add(value.len() as u64);
    pad_to(out, written, end)
}

fn pad_to(out: &mut impl Write, written: &mut u64, end: u64) -> io::Result<()> {
    const ZEROS: [u8; 512] = [0; 512];
    while *written < end {
        let n = usize::try_from(end.saturating_sub(*written).min(ZEROS.len() as u64)).unwrap_or(ZEROS.len());
        out.write_all(&ZEROS[..n])?;
        *written = written.saturating_add(n as u64);
    }
    Ok(())
}

fn copy_data(out: &mut impl Write, data: &Source) -> io::Result<()> {
    match data {
        Source::Inline(bytes) => out.write_all(bytes),
        Source::File { path, offset, len } => {
            let mut file = File::open(path)?;
            file.seek(SeekFrom::Start(*offset))?;
            let copied = io::copy(&mut io::Read::take(file, *len), out)?;
            if copied == *len {
                Ok(())
            } else {
                Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    format!("{} is shorter than expected", path.display()),
                ))
            }
        }
    }
}
