//! On-demand record offsets and field values for a single pair of plugins.
use rustc_hash::FxHashMap;
use std::{
    fs::File,
    io::{self, BufReader, Read, Seek, SeekFrom},
    path::PathBuf,
};

const MAX_RECORD: u32 = 32 * 1024 * 1024;
const COMPRESSED: u32 = 0x0004_0000;
type Tag = [u8; 4];

#[derive(Debug, Clone)]
pub(super) struct Source {
    pub path: PathBuf,
    pub name: String,
    pub masters: Vec<String>,
    pub header: usize,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Record {
    offset: u64,
    size: u32,
    tag: Tag,
    flags: u32,
    pub id: u32,
}

#[derive(Debug)]
pub(super) struct Overlap {
    pub label: String,
    pub records: [Record; 2],
}

#[derive(Debug, Hash, PartialEq, Eq)]
enum Key {
    Form(usize, u32),
    Named(Tag, Vec<u8>),
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid plugin record")
}

fn word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn tag_text(tag: Tag) -> String {
    String::from_utf8_lossy(&tag).into_owned()
}

fn body(reader: impl Read, record: Record, tes3: bool) -> io::Result<Vec<u8>> {
    if record.size > MAX_RECORD {
        return Err(invalid());
    }
    let mut data = vec![0; record.size as usize];
    reader.take(u64::from(record.size)).read_exact(&mut data)?;
    if !tes3 && record.flags & COMPRESSED != 0 {
        let size = word(data.get(..4).ok_or_else(invalid)?);
        if size > MAX_RECORD {
            return Err(invalid());
        }
        let mut output = Vec::new();
        flate2::read::ZlibDecoder::new(&data[4..]).take(u64::from(size) + 1).read_to_end(&mut output)?;
        if output.len() != size as usize {
            return Err(invalid());
        }
        return Ok(output);
    }
    Ok(data)
}

// TES4's XXXX prefix supplies a 32-bit length for the following subrecord.
fn fields(mut bytes: &[u8], tes3: bool) -> io::Result<Vec<(Tag, &[u8])>> {
    let mut result = Vec::new();
    let mut extended = None;
    while !bytes.is_empty() {
        if result.len() >= 200_000 {
            return Err(invalid());
        }
        let (head, rest) = bytes.split_at_checked(if tes3 { 8 } else { 6 }).ok_or_else(invalid)?;
        let tag: Tag = head[..4].try_into().map_err(|_| invalid())?;
        let size = if tes3 {
            word(&head[4..])
        } else {
            extended.take().unwrap_or_else(|| u32::from(u16::from_le_bytes([head[4], head[5]])))
        };
        let (value, next) = rest.split_at_checked(size as usize).ok_or_else(invalid)?;
        if !tes3 && &tag == b"XXXX" {
            if value.len() != 4 {
                return Err(invalid());
            }
            extended = Some(word(value));
        } else {
            result.push((tag, value));
        }
        bytes = next;
    }
    if extended.is_some() {
        return Err(invalid());
    }
    Ok(result)
}

// Match Morrowind's separate namespaces and exterior grid coordinates.
fn named(tag: Tag, fields: &[(Tag, &[u8])]) -> Option<Key> {
    let find = |key: &Tag| fields.iter().find(|(t, _)| t == key).map(|(_, v)| *v);
    let value = match &tag {
        b"SKIL" | b"MGEF" => find(b"INDX")?,
        b"SCPT" => find(b"SCHD")?.get(..32)?,
        b"INFO" => find(b"INAM")?,
        b"LAND" => find(b"INTV")?,
        b"CELL" if find(b"DATA")?.first()? & 1 == 0 => find(b"DATA")?.get(4..12)?,
        b"PGRD" if find(b"DATA")?.get(..8)? != [0; 8] => &find(b"DATA")?[..8],
        _ => find(b"NAME")?,
    };
    let namespace = match &tag {
        b"RACE" | b"CLAS" | b"BSGN" | b"SCPT" | b"CELL" | b"FACT" | b"SOUN" | b"GLOB" | b"REGN" | b"SKIL" | b"MGEF"
        | b"LAND" | b"PGRD" | b"DIAL" => tag,
        _ => [0; 4],
    };
    Some(Key::Named(namespace, value.to_vec()))
}

// Map file-local master slots to a common origin for both files. Starfield
// assigns separate slot ranges to full, medium and small masters.
fn slots(source: &Source, names: &mut Vec<String>, scales: &FxHashMap<String, u32>) -> Vec<(u32, u32, usize)> {
    let mut bases = [0, 0xfd00_0000u32, 0xfe00_0000];
    source
        .masters
        .iter()
        .chain([&source.name])
        .map(|name| {
            let name = name.to_lowercase();
            let index = names.iter().position(|n| n == &name).unwrap_or_else(|| {
                names.push(name.clone());
                names.len().saturating_sub(1)
            });
            let mask = scales.get(&name).copied().unwrap_or(0xff_ffff);
            let base = &mut bases[match mask {
                0xfff => 2,
                0xffff => 1,
                _ => 0,
            }];
            let slot = (*base, mask, index);
            *base = base.wrapping_add(mask.saturating_add(1));
            slot
        })
        .collect()
}

fn scan(
    source: &Source,
    slots: &[(u32, u32, usize)],
    cancelled: &impl Fn() -> bool,
    mut visit: impl FnMut(Key, Record),
) -> io::Result<()> {
    if !matches!(source.header, 16 | 20 | 24) {
        return Err(invalid());
    }
    let file = File::open(&source.path)?;
    let end = file.metadata()?.len();
    let mut reader = BufReader::with_capacity(128 * 1024, file);
    let tes3 = source.header == 16;
    let mut header = [0; 24];
    let mut offset = 0u64;
    while offset < end {
        if cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        reader.read_exact(header.get_mut(..source.header).ok_or_else(invalid)?)?;
        let tag: Tag = header[..4].try_into().map_err(|_| invalid())?;
        let size = word(&header[4..]);
        offset = offset.saturating_add(source.header as u64);
        // GRUP size includes the group header. Walk its children in file order.
        if !tes3 && &tag == b"GRUP" {
            continue;
        }
        let id = word(&header[12..]);
        let record = Record { offset, size, tag, flags: if tes3 { id } else { word(&header[8..]) }, id };
        offset = offset.saturating_add(u64::from(size));
        if offset > end {
            return Err(invalid());
        }
        if tes3 && &tag != b"TES3" {
            let data = body(&mut reader, record, true)?;
            if let Some(key) = named(tag, &fields(&data, true)?) {
                visit(key, record);
            }
        } else {
            reader.seek_relative(i64::from(size))?;
            if id != 0 && !tes3 && &tag != b"TES4" {
                let (own, masters) = slots.split_last().ok_or_else(invalid)?;
                let &(_, mask, index) = masters.iter().find(|&&(base, mask, _)| id & !mask == base).unwrap_or(own);
                visit(Key::Form(index, id & mask), record);
            }
        }
    }
    Ok(())
}

pub(super) fn overlaps(
    pair: &[Source; 2],
    scales: &FxHashMap<String, u32>,
    cancelled: impl Fn() -> bool,
) -> io::Result<Vec<Overlap>> {
    let mut origins = Vec::new();
    let slots = pair.each_ref().map(|s| slots(s, &mut origins, scales));
    let first = usize::from(pair[0].path.metadata()?.len() > pair[1].path.metadata()?.len());
    let second = usize::from(first == 0);
    let mut index = FxHashMap::default();
    scan(&pair[first], &slots[first], &cancelled, |key, record| {
        index.insert(key, record);
    })?;
    let mut rows = Vec::new();
    scan(&pair[second], &slots[second], &cancelled, |key, record| {
        if let Some(&other) = index.get(&key) {
            let records = if first == 0 { [other, record] } else { [record, other] };
            let tag = tag_text(record.tag);
            let label = match key {
                Key::Form(origin, id) => format!("{tag}  {:08X}  {}:{id:06X}", records[1].id, origins[origin]),
                Key::Named(_, v) => format!("{tag}  {}", display(&v, 0)),
            };
            rows.push(Overlap { label, records });
        }
    })?;
    rows.sort_unstable_by(|a, b| a.label.cmp(&b.label));
    Ok(rows)
}

fn display(data: &[u8], difference: usize) -> String {
    let text = data.strip_suffix(&[0]).unwrap_or(data);
    if text.len() <= 1024
        && let Ok(value) = std::str::from_utf8(text)
        && !value.is_empty()
        && !value.chars().any(|c| c.is_control() && !c.is_whitespace())
    {
        return value.to_owned();
    }
    if data.len() == 4 {
        let bits = word(data);
        let float = f32::from_bits(bits);
        let mut shown = format!("0x{bits:08X} · u32 {bits}");
        if float.is_normal() {
            shown.push_str(&format!(" · f32 {float:?}"));
        }
        return shown;
    }
    let start = difference.saturating_sub(8).min(data.len());
    let mut output = format!("{} B  +{start:X}  ", data.len());
    for byte in data[start..].iter().take(32) {
        use std::fmt::Write;
        let _ = write!(output, "{byte:02X} ");
    }
    if data[start..].len() > 32 {
        output.push('…');
    }
    output
}

#[derive(Debug)]
pub(super) struct Field {
    pub label: String,
    pub values: [String; 2],
    pub changed: bool,
}

pub(super) fn compare(pair: &[Source; 2], records: [Record; 2]) -> io::Result<Vec<Field>> {
    let tes3 = pair[0].header == 16;
    let read = |i: usize| {
        let mut file = File::open(&pair[i].path)?;
        file.seek(SeekFrom::Start(records[i].offset))?;
        body(file, records[i], tes3)
    };
    let bytes = [read(0)?, read(1)?];
    // Compression is storage metadata and has no effect on the record in game.
    let flags = records.map(|r| if tes3 { r.flags } else { r.flags & !COMPRESSED });
    let mut rows =
        vec![Field { label: "Flags".into(), values: flags.map(|f| format!("{f:08X}")), changed: flags[0] != flags[1] }];
    let mut values = Vec::<(Tag, usize, [Option<&[u8]>; 2])>::new();
    let mut positions = FxHashMap::default();
    for (side, data) in bytes.iter().enumerate() {
        let mut counts = FxHashMap::default();
        for (tag, value) in fields(data, tes3)? {
            let count = counts.entry(tag).or_insert(0usize);
            *count = count.saturating_add(1);
            let index = *positions.entry((tag, *count)).or_insert_with(|| {
                values.push((tag, *count, [None, None]));
                values.len().saturating_sub(1)
            });
            values[index].2[side] = Some(value);
        }
    }
    for (tag, count, pair) in values {
        let changed = pair[0] != pair[1];
        let difference = match pair {
            [Some(a), Some(b)] if changed => a.iter().zip(b).take_while(|(a, b)| a == b).count(),
            _ => 0,
        };
        let label = if count == 1 { tag_text(tag) } else { format!("{} [{count}]", tag_text(tag)) };
        rows.push(Field {
            label,
            changed,
            values: pair.map(|v| v.map_or_else(|| "—".into(), |d| display(d, difference))),
        });
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn compares_fields_with_different_master_slots_and_compression() {
        let tmp = tempfile::tempdir().unwrap();
        let make = |name: &str, id: u32, masters: Vec<String>, data: &[u8], compressed| {
            let path = tmp.path().join(name);
            let mut bytes = b"TES4".to_vec();
            bytes.extend([0; 20]);
            let payload = if compressed {
                let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
                z.write_all(data).unwrap();
                let mut packed = u32::try_from(data.len()).unwrap().to_le_bytes().to_vec();
                packed.extend(z.finish().unwrap());
                packed
            } else {
                data.to_vec()
            };
            let size = u32::try_from(payload.len()).unwrap();
            bytes.extend(b"GRUP");
            bytes.extend((48 + size).to_le_bytes());
            bytes.extend([0; 16]);
            bytes.extend(b"WEAP");
            bytes.extend(size.to_le_bytes());
            bytes.extend(if compressed { COMPRESSED } else { 0 }.to_le_bytes());
            bytes.extend(id.to_le_bytes());
            bytes.extend([0; 8]);
            bytes.extend(payload);
            std::fs::write(&path, bytes).unwrap();
            Source { path, name: name.into(), masters, header: 24 }
        };
        let pair = [
            make("A.esp", 0x1234, vec!["Base.esm".into()], b"EDID\x04\0Axe\0FULL\x04\0Old\0", false),
            make(
                "B.esp",
                0x0100_1234,
                vec!["Other.esm".into(), "BASE.esm".into()],
                b"EDID\x04\0Axe\0FULL\x04\0New\0FULL\x04\0Two\0",
                true,
            ),
        ];
        let rows = overlaps(&pair, &FxHashMap::default(), || false).unwrap();
        assert_eq!(rows.len(), 1);
        let values = compare(&pair, rows[0].records).unwrap();
        assert!(!values[0].changed);
        assert!(!values[1].changed);
        assert_eq!(values[2].values, ["Old", "New"]);
        assert_eq!(values[3].label, "FULL [2]");
        assert_eq!(values[3].values, ["—", "Two"]);
    }

    #[test]
    fn validates_extended_lengths() {
        assert_eq!(fields(b"XXXX\x04\0\x03\0\0\0DATA\0\0abc", false).unwrap()[0].1, b"abc");
        assert!(fields(b"XXXX\x04\0\x03\0\0\0DATA\0\0ab", false).is_err());
    }
}
