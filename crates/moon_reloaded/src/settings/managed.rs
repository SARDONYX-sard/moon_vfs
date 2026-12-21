// SPDX-License-Identifier: GPL-3.0-or-later

//! Read ComponentModel attributes as data, without loading or running mod code.
use std::{fs, path::Path};

use clrmeta::{Metadata, MetadataRoot, StreamHeader, TableId, TablesHeader, reader::Reader};
use rustc_hash::FxHashMap;
use serde_json::Value;

#[derive(Debug, Default, PartialEq)]
pub struct Help {
    pub display_name: Option<String>,
    pub description: Option<String>,
    pub default: Option<String>,
}

pub(super) fn descriptions(dir: &Path, manifest: &[u8]) -> Option<FxHashMap<String, Help>> {
    let json: Value = serde_json::from_slice(manifest).ok()?;
    let file = super::component(json.get("ModDll")?.as_str()?).ok()?;
    let path = dir.join(file);
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > 64 * 1024 * 1024 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    // ECMA-335 II.24.2.1. Check stream bounds and row counts before clrmeta
    // slices the streams and reserves space for the tables.
    let start = bytes.windows(4).position(|w| w == b"BSJB")?;
    let data = &bytes[start..];
    let root = MetadataRoot::parse(data).ok()?;
    for s in &root.streams {
        data.get(s.offset as usize..s.offset.checked_add(s.size)? as usize)?;
    }
    let s = root.tables_stream()?;
    let tables = &data[s.offset as usize..(s.offset + s.size) as usize];
    let header = TablesHeader::parse(&mut Reader::new(tables), s.name == StreamHeader::TABLES_UNCOMPRESSED).ok()?;
    if header.row_counts.iter().map(|&n| u64::from(n)).sum::<u64>() > tables.len() as u64 / 2 {
        return None;
    }
    let md = Metadata::parse(data).ok()?;
    let mut by_row = FxHashMap::<u32, Help>::default();
    for attr in &md.custom_attributes {
        if attr.parent.table != Some(TableId::Property) || attr.attr_type.table != Some(TableId::MemberRef) {
            continue;
        }
        let member = md.member_refs.get(attr.attr_type.row.checked_sub(1)? as usize)?;
        if member.class.table != Some(TableId::TypeRef) {
            continue;
        }
        let ty = md.type_refs.get(member.class.row.checked_sub(1)? as usize)?;
        if md.strings.get(ty.type_namespace).ok()? != "System.ComponentModel" {
            continue;
        }
        let name = md.strings.get(ty.type_name).ok()?;
        let blob = md.blobs.get(attr.value).ok()?;
        let sig = md.blobs.get(member.signature).ok()?;
        let help = by_row.entry(attr.parent.row).or_default();
        match name {
            "DisplayNameAttribute" => help.display_name = attribute(sig, blob),
            "DescriptionAttribute" => help.description = attribute(sig, blob),
            "DefaultValueAttribute" => help.default = attribute(sig, blob),
            _ => {}
        }
    }
    // JSON doesn't identify the declaring type. Omit ambiguous names.
    let mut result = FxHashMap::default();
    for (row, help) in by_row {
        let prop = md.properties.get(row.checked_sub(1)? as usize)?;
        let key = md.strings.get(prop.name).ok()?;
        result
            .entry(key.to_owned())
            .and_modify(|old| {
                if *old != help {
                    *old = Help::default();
                }
            })
            .or_insert(help);
    }
    Some(result)
}

// ECMA-335 II.23.3. A single fixed constructor argument after the prolog.
fn attribute(signature: &[u8], blob: &[u8]) -> Option<String> {
    let [0x20, 1, 1, kind] = *signature else { return None };
    let mut r = Reader::new(blob.strip_prefix(&[1, 0])?);
    let kind = if kind == 0x1c { r.read_u8().ok()? } else { kind };
    Some(match kind {
        2 => (r.read_u8().ok()? != 0).to_string(),
        8 => i32::from_le_bytes(r.read_bytes(4).ok()?.try_into().ok()?).to_string(),
        9 => r.read_u32().ok()?.to_string(),
        12 => f32::from_bits(r.read_u32().ok()?).to_string(),
        13 => f64::from_bits(r.read_u64().ok()?).to_string(),
        14 => {
            let n = r.read_compressed_uint().ok()?;
            std::str::from_utf8(r.read_bytes(n as usize).ok()?).ok()?.to_owned()
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn component_model_arguments() {
        assert_eq!(attribute(&[32, 1, 1, 14], b"\x01\0\x04Help\0\0").as_deref(), Some("Help"));
        assert_eq!(attribute(&[32, 1, 1, 2], &[1, 0, 1, 0, 0]).as_deref(), Some("true"));
        assert_eq!(attribute(&[32, 1, 1, 14], &[1, 0, 9]), None);
    }
}
