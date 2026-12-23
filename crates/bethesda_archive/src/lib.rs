//! Bethesda archive indexes and on-demand, bounded reads of individual BSA members.
//!
//! - `.bsa` of Morrowind
//! - `.bsa` v103 (Oblivion), v104 (Fallout 3, New Vegas, Skyrim LE) and v105 (Skyrim SE)
//! - `.ba2` of Fallout 4, Fallout 76 and Starfield, textures included
//!
//! The readers follow `xbolt_bsa` of [xbolt](https://github.com/Thoughts-with-friends/xbolt).
//! Formats: <https://en.uesp.net/wiki/Skyrim_Mod:Archive_File_Format>,
//! <https://en.uesp.net/wiki/Fallout4_Mod:Archive_File_Format>.

use std::{
    fmt,
    fs::File,
    io::{self, BufReader, Read, Seek, SeekFrom},
    path::Path,
};

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// Not an archive of a known format; what was found instead.
    Unsupported(String),
    /// The archive stores only hashes of its names, or its index contradicts itself.
    Names(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => e.fmt(f),
            Self::Unsupported(found) => write!(f, "unsupported archive: {found}"),
            Self::Names(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// The path of every file in the archive at `path`, as stored: the bytes are in the code page of
/// whoever packed it, the separator is `\` or `/`.
///
/// # Errors
/// When the file cannot be read, is no supported archive, or has no names.
pub fn names(path: &Path) -> Result<Vec<Vec<u8>>, Error> {
    read_names(&mut BufReader::new(File::open(path)?))
}

/// [`names`] of an archive already open, from its start.
///
/// # Errors
/// As [`names`].
pub fn read_names<R: Read + Seek>(r: &mut R) -> Result<Vec<Vec<u8>>, Error> {
    let magic = array::<4>(r)?;
    match &magic {
        b"BSA\0" => bsa(r).map(paths),
        b"BTDX" => ba2(r),
        [0, 1, 0, 0] => morrowind(r).map(paths),
        _ => Err(Error::Unsupported(format!("starts with {magic:02x?}"))),
    }
}

#[derive(Debug, Clone, Copy)]
enum Compression {
    Stored,
    Zlib,
    Lz4,
}

#[derive(Debug)]
pub struct Entry {
    pub name: Vec<u8>,
    offset: u64,
    size: u32,
    embedded: bool,
    compression: Compression,
}

fn paths(entries: Vec<Entry>) -> Vec<Vec<u8>> {
    entries.into_iter().map(|entry| entry.name).collect()
}

/// Read an index without loading any member data.
///
/// # Errors
/// Returns an error for unreadable, malformed or unsupported archives.
pub fn entries(path: &Path) -> Result<Vec<Entry>, Error> {
    let mut reader = BufReader::new(File::open(path)?);
    match &array::<4>(&mut reader)? {
        b"BSA\0" => bsa(&mut reader),
        [0, 1, 0, 0] => morrowind(&mut reader),
        _ => Err(Error::Unsupported("expected BSA".into())),
    }
}

impl Entry {
    /// Read this member from its archive without creating files on disk.
    ///
    /// # Errors
    /// Returns an error on truncation, decompression failure or excessive output.
    pub fn read(&self, path: &Path, limit: u64) -> Result<Vec<u8>, Error> {
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(self.offset))?;
        let mut input = BufReader::new(file.take(u64::from(self.size)));
        let mut size = u64::from(self.size);
        if self.embedded {
            let [n] = array(&mut input)?;
            block(&mut input, u64::from(n))?;
            size = size.checked_sub(1 + u64::from(n)).ok_or(Error::Names("invalid embedded path"))?;
        }
        if !matches!(self.compression, Compression::Stored) {
            size = u64::from(u32(&mut input)?);
        }
        if size > limit {
            return Err(Error::Unsupported(format!("member exceeds {limit} bytes")));
        }
        let mut output = Vec::new();
        let decoder: Box<dyn Read> = match self.compression {
            Compression::Stored => Box::new(input),
            Compression::Zlib => Box::new(flate2::read::ZlibDecoder::new(input)),
            Compression::Lz4 => Box::new(lz4_flex::frame::FrameDecoder::new(input)),
        };
        decoder.take(size.saturating_add(1)).read_to_end(&mut output)?;
        if output.len() as u64 != size {
            return Err(Error::Names("incorrect member size"));
        }
        Ok(output)
    }
}

/// ```text
/// header          magic, hash table offset u32 (from the header's end), file count u32
/// file records    size u32, offset u32
/// name offsets    u32 each, into the names
/// names           null-terminated, up to the hash table
/// ```
fn morrowind(r: &mut impl Read) -> Result<Vec<Entry>, Error> {
    let hashes_at = u64::from(u32(r)?);
    let count = u64::from(u32(r)?);
    let len = hashes_at.checked_sub(count * 12).ok_or(Error::Names("the hash table overlaps the names"))?;
    let records = block(r, count * 8)?;
    let offsets = block(r, count * 4)?;
    let names = block(r, len)?;
    let name = |offset: &[u8; 4]| {
        let rest = names.get(u32::from_le_bytes(*offset) as usize..)?;
        rest.split(|&b| b == 0).next().map(<[u8]>::to_vec)
    };
    let data_start = count.saturating_mul(8).saturating_add(hashes_at).saturating_add(12);
    let all: Option<Vec<_>> = offsets
        .as_chunks::<4>()
        .0
        .iter()
        .zip(records.as_chunks::<8>().0)
        .map(|(offset, record)| {
            Some(Entry {
                name: name(offset)?,
                size: u32::from_le_bytes(record[..4].try_into().ok()?),
                offset: data_start.checked_add(u32::from_le_bytes(record[4..].try_into().ok()?).into())?,
                embedded: false,
                compression: Compression::Stored,
            })
        })
        .collect();
    all.ok_or(Error::Names("a name lies outside the name table"))
}

/// ```text
/// header          magic, version u32, records offset u32, flags u32, folder count u32,
///                 file count u32, folder names length u32, file names length u32, file flags u32
/// folder records  v103, v104: hash u64, count u32, offset u32
///                 v105: hash u64, count u32, pad u32, offset u64
/// file records    per folder: its name (length u8, null-terminated), count x 16 bytes
/// file names      null-terminated, in the order of the file records
/// ```
fn bsa(r: &mut impl Read) -> Result<Vec<Entry>, Error> {
    const FOLDER_NAMES: u32 = 1;
    const FILE_NAMES: u32 = 2;

    let version = u32(r)?;
    let record = match version {
        103 | 104 => 16,
        105 => 24,
        _ => return Err(Error::Unsupported(format!("BSA version {version}"))),
    };
    let [_, flags, folders, _, _, names_len, _] = [u32(r)?, u32(r)?, u32(r)?, u32(r)?, u32(r)?, u32(r)?, u32(r)?];
    if flags & FOLDER_NAMES == 0 || flags & FILE_NAMES == 0 {
        return Err(Error::Names("the archive stores no file names"));
    }
    let records = block(r, u64::from(folders).saturating_mul(record))?;
    let mut counted = Vec::new();
    for record in records.chunks_exact(record as usize) {
        let count = u32::from_le_bytes([record[8], record[9], record[10], record[11]]);
        let [len] = array(r)?;
        let mut folder = block(r, u64::from(len))?;
        folder.pop_if(|b| *b == 0);
        let members = block(r, u64::from(count) * 16)?;
        counted.push((folder, members));
    }
    let names = block(r, u64::from(names_len))?;
    let mut names = names.split(|&b| b == 0);
    let mut files = Vec::new();
    for (folder, members) in counted {
        for record in members.as_chunks::<16>().0 {
            let name = names.next().ok_or(Error::Names("fewer names than files"))?;
            // Files of the root folder.
            let root = matches!(&folder[..], b"" | b".");
            let mut fields = &record[8..];
            let size = u32(&mut fields)?;
            let compressed = (flags & 4 != 0) != (size & 0x4000_0000 != 0);
            files.push(Entry {
                name: if root { name.to_vec() } else { [&folder, &b"\\"[..], name].concat() },
                offset: u64::from(u32(&mut fields)?),
                size: size & 0x3fff_ffff,
                embedded: version >= 104 && flags & 0x100 != 0,
                compression: match (compressed, version) {
                    (false, _) => Compression::Stored,
                    (true, 105) => Compression::Lz4,
                    _ => Compression::Zlib,
                },
            });
        }
    }
    Ok(files)
}

/// ```text
/// header      magic, version u32, type [4] (GNRL, DX10...), file count u32, name table offset u64
/// ...         file records, whose layout depends on the type; the names do not need them
/// name table  per file: length u16, path
/// ```
fn ba2(r: &mut (impl Read + Seek)) -> Result<Vec<Vec<u8>>, Error> {
    let _version_and_type = array::<8>(r)?;
    let count = u32(r)?;
    let names_at = u64::from_le_bytes(array(r)?);
    if count > 0 && names_at == 0 {
        return Err(Error::Names("the archive stores no file names"));
    }
    r.seek(SeekFrom::Start(names_at))?;
    (0..count)
        .map(|_| {
            let len = u16::from_le_bytes(array(r)?);
            block(r, u64::from(len))
        })
        .collect()
}

fn array<const N: usize>(r: &mut impl Read) -> Result<[u8; N], Error> {
    let mut bytes = [0; N];
    r.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn u32(r: &mut impl Read) -> Result<u32, Error> {
    Ok(u32::from_le_bytes(array(r)?))
}

/// The next `len` bytes. The buffer grows with what is there, so a corrupt length is an error
/// rather than an allocation of that size.
fn block(r: &mut impl Read, len: u64) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    if r.by_ref().take(len).read_to_end(&mut bytes)? as u64 != len {
        return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
    }
    Ok(bytes)
}

#[cfg(test)]
#[expect(clippy::arithmetic_side_effects, reason = "an overflow fails the test")]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn list(bytes: &[u8]) -> Result<Vec<String>, Error> {
        let names = read_names(&mut Cursor::new(bytes))?;
        Ok(names.into_iter().map(|n| String::from_utf8(n).unwrap()).collect())
    }

    fn words(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    #[test]
    fn morrowind_names_follow_their_offsets() {
        let names = b"b.txt\0misc\\a.txt\0";
        let mut bytes = words(&[0x100, 2 * 12 + names.len() as u32, 2]);
        bytes.extend(words(&[0, 0, 0, 0])); // sizes and offsets
        bytes.extend(words(&[6, 0]));
        bytes.extend(names);
        assert_eq!(list(&bytes).unwrap(), ["misc\\a.txt", "b.txt"]);
        bytes[4] = 3; // the hash table inside the records
        assert!(matches!(list(&bytes), Err(Error::Names(_))));
    }

    fn bsa_bytes(version: u32, flags: u32) -> Vec<u8> {
        let names = b"a.nif\0b.nif\0root.txt\0";
        let mut bytes = b"BSA\0".to_vec();
        bytes.extend(words(&[version, 36, flags, 2, 3, 0, names.len() as u32, 0]));
        for count in [2, 1] {
            bytes.extend([0; 8]);
            bytes.extend(words(&[count, 0]));
            if version == 105 {
                bytes.extend([0; 8]);
            }
        }
        for (folder, files) in [(&b"meshes\\x\0"[..], 2), (b".\0", 1)] {
            bytes.push(folder.len() as u8);
            bytes.extend(folder);
            bytes.extend(vec![0xff; files * 16]);
        }
        bytes.extend(names);
        bytes
    }

    #[test]
    fn reads_only_the_requested_member_and_limits_expansion() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.bsa");
        let text = b"example";
        for version in [103, 104, 105] {
            let mut bytes = bsa_bytes(version, if version == 103 { 7 } else { 0x107 });
            let mut payload = Vec::new();
            if version != 103 {
                payload.extend(b"\x08root.txt");
                payload.extend(7u32.to_le_bytes());
                if version == 105 {
                    let mut enc = lz4_flex::frame::FrameEncoder::new(&mut payload);
                    enc.write_all(text).unwrap();
                    enc.finish().unwrap();
                } else {
                    let mut enc = flate2::write::ZlibEncoder::new(&mut payload, flate2::Compression::fast());
                    enc.write_all(text).unwrap();
                    enc.finish().unwrap();
                }
            } else {
                payload.extend(text);
            }
            let size = u32::try_from(payload.len()).unwrap() | if version == 103 { 0x4000_0000 } else { 0 };
            let offset = u32::try_from(bytes.len()).unwrap();
            let at = bytes.len() - b"a.nif\0b.nif\0root.txt\0".len() - 8;
            bytes[at..at + 8].copy_from_slice(&words(&[size, offset]));
            bytes.extend(payload);
            std::fs::write(&path, bytes).unwrap();
            let entry = entries(&path).unwrap().pop().unwrap();
            assert_eq!(entry.read(&path, 7).unwrap(), text);
            assert!(entry.read(&path, 6).is_err());
        }
    }

    #[test]
    fn bsa_names_join_their_folder() {
        for version in [103, 104, 105] {
            let files = list(&bsa_bytes(version, 3)).unwrap();
            assert_eq!(files, ["meshes\\x\\a.nif", "meshes\\x\\b.nif", "root.txt"], "v{version}");
        }
        assert!(matches!(list(&bsa_bytes(105, 1)), Err(Error::Names(_))), "hashes only");
        assert!(matches!(list(&bsa_bytes(106, 3)), Err(Error::Unsupported(_))));
    }

    #[test]
    fn ba2_names_need_no_records() {
        for kind in [b"GNRL", b"DX10"] {
            let mut bytes = b"BTDX".to_vec();
            bytes.extend(words(&[1]));
            bytes.extend(kind);
            bytes.extend(words(&[2, 30, 0]));
            bytes.extend([0xff; 6]); // records
            for name in ["Textures/a.dds", "b.dds"] {
                bytes.extend((name.len() as u16).to_le_bytes());
                bytes.extend(name.as_bytes());
            }
            assert_eq!(list(&bytes).unwrap(), ["Textures/a.dds", "b.dds"]);
            bytes[16] = 0;
            assert!(matches!(list(&bytes), Err(Error::Names(_))), "no name table");
        }
    }

    #[test]
    fn corrupt_archives_are_errors() {
        assert!(matches!(list(b"PK\x03\x04"), Err(Error::Unsupported(_))));
        assert!(matches!(list(b"BTDX"), Err(Error::Io(_))));
        let whole = bsa_bytes(105, 3);
        for len in 0..whole.len() {
            assert!(list(&whole[..len]).is_err(), "cut at {len}");
        }
        // Counts far past the end of the file must not be allocated.
        let mut huge = b"BSA\0".to_vec();
        huge.extend(words(&[105, 36, 3, u32::MAX, u32::MAX, 0, u32::MAX, 0]));
        assert!(matches!(list(&huge), Err(Error::Io(_))));
    }
}
