// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to the UESP file format pages (https://en.uesp.net/wiki/Skyrim_Mod:Mod_File_Format,
// https://en.uesp.net/wiki/Morrowind_Mod:Mod_File_Format) and Mod Organizer 2's plugin list
// (src/pluginlist.cpp: master/light flags).

//! The header record of a Bethesda plugin (`TES4`, Morrowind's `TES3`): flags and masters.
//!
//! Only the first record is read (a few hundred bytes), never the whole plugin: the plugins
//! tab must list hundreds of plugins instantly.

use std::{io::Read as _, path::Path};

/// Record flag: the plugin is a master (ESM).
const FLAG_MASTER: u32 = 0x1;
/// Record flag: the plugin is light (ESL), loaded in the FE slot (Skyrim SE, Fallout 4, Starfield).
const FLAG_LIGHT: u32 = 0x200;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Header {
    pub master: bool,
    pub light: bool,
    /// Plugins this one needs loaded before it.
    pub masters: Vec<String>,
    /// `CNAM` (Morrowind: in `HEDR`): who made it, as MO2's plugin tooltip shows.
    pub author: Option<String>,
    /// `SNAM` (Morrowind: in `HEDR`).
    pub description: Option<String>,
}

impl Header {
    /// Read the header of `path`. `record_len`: 16 for Morrowind, 20 for Oblivion, 24 for
    /// later games.
    /// The extension counts as the games count it: `.esm` is a master, `.esl` master and light.
    /// An unreadable file gives the flags of its extension and no masters.
    pub fn read(path: &Path, record_len: usize) -> Self {
        let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
        let mut header = parse(path, record_len).unwrap_or_default();
        match ext.as_deref() {
            Some("esm") => header.master = true,
            Some("esl") => (header.master, header.light) = (true, true),
            _ => {}
        }
        header
    }
}

fn parse(path: &Path, record_len: usize) -> Option<Header> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut head = [0u8; 24];
    file.read_exact(head.get_mut(..record_len)?).ok()?;
    // Morrowind: `TES3`, no master flag (the extension says it), and 8-byte subrecord headers
    // with a 32-bit size where later games have 6 bytes and 16 bits.
    let tes3 = &head[..4] == b"TES3";
    if !tes3 && &head[..4] != b"TES4" {
        return None;
    }
    let size = u32::from_le_bytes(head[4..8].try_into().ok()?) as usize;
    let flags = if tes3 { 0 } else { u32::from_le_bytes(head[8..12].try_into().ok()?) };
    // The header record of a plugin is small; a huge size means a broken file.
    if size > 1 << 20 {
        return None;
    }
    let mut data = vec![0u8; size];
    file.read_exact(&mut data).ok()?;

    let mut header = Header { master: flags & FLAG_MASTER != 0, light: flags & FLAG_LIGHT != 0, ..Header::default() };
    let sub_head = if tes3 { 8 } else { 6 };
    let mut rest = &data[..];
    while let Some((head, after)) = rest.split_at_checked(sub_head) {
        let (kind, len) = head.split_at(4);
        let len = if tes3 {
            u32::from_le_bytes(len.try_into().ok()?) as usize
        } else {
            usize::from(u16::from_le_bytes(len.try_into().ok()?))
        };
        let (body, next) = after.split_at_checked(len)?;
        match kind {
            b"MAST" => header.masters.push(zstring(body)),
            b"CNAM" => header.author = Some(zstring(body)).filter(|s| !s.trim().is_empty()),
            b"SNAM" => header.description = Some(zstring(body)).filter(|s| !s.trim().is_empty()),
            // Morrowind's HEDR: version, flags, then a 32-byte author and a 256-byte description.
            b"HEDR" if tes3 => {
                header.author = body.get(8..40).map(zstring).filter(|s| !s.trim().is_empty());
                header.description = body.get(40..296).map(zstring).filter(|s| !s.trim().is_empty());
            }
            _ => {}
        }
        rest = next;
    }
    Some(header)
}

/// A NUL-terminated string. Plugins are Windows-1252, read here as Latin-1: the two differ
/// only in a few punctuation marks of 0x80..0x9F.
fn zstring(body: &[u8]) -> String {
    let end = body.iter().position(|&b| b == 0).unwrap_or(body.len());
    body[..end].iter().map(|&b| char::from(b)).collect()
}

#[cfg(test)]
#[expect(clippy::arithmetic_side_effects, reason = "an overflow fails the test")]
mod tests {
    use super::*;

    /// A minimal TES4 record with the given flags and masters (24-byte record header).
    fn plugin(flags: u32, masters: &[&str]) -> Vec<u8> {
        let mut data = Vec::new();
        data.extend(b"HEDR");
        data.extend(12u16.to_le_bytes());
        data.extend([0u8; 12]);
        data.extend(b"CNAM");
        data.extend(4u16.to_le_bytes());
        data.extend(b"Me \0");
        for m in masters {
            data.extend(b"MAST");
            data.extend(((m.len() + 1) as u16).to_le_bytes());
            data.extend(m.as_bytes());
            data.push(0);
            data.extend(b"DATA");
            data.extend(8u16.to_le_bytes());
            data.extend([0u8; 8]);
        }
        let mut out = Vec::new();
        out.extend(b"TES4");
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(flags.to_le_bytes());
        out.extend([0u8; 12]);
        out.extend(data);
        out
    }

    #[test]
    fn reads_flags_and_masters() {
        let dir = tempfile::tempdir().unwrap();
        let esp = dir.path().join("a.esp");
        std::fs::write(&esp, plugin(FLAG_LIGHT, &["Skyrim.esm", "Update.esm"])).unwrap();
        let h = Header::read(&esp, 24);
        assert_eq!((h.master, h.light), (false, true));
        assert_eq!(h.masters, ["Skyrim.esm", "Update.esm"]);
        assert_eq!((h.author.as_deref(), h.description), (Some("Me "), None));

        let esm = dir.path().join("b.esm");
        std::fs::write(&esm, b"not a plugin").unwrap();
        assert!(Header::read(&esm, 24).master);
    }

    #[test]
    fn reads_morrowind_masters() {
        let mut data = Vec::new();
        for (sig, body) in [(b"HEDR", vec![0u8; 300]), (b"MAST", b"Morrowind.esm\0".to_vec()), (b"DATA", vec![0; 8])] {
            data.extend(sig);
            data.extend((body.len() as u32).to_le_bytes());
            data.extend(body);
        }
        let mut out = b"TES3".to_vec();
        out.extend((data.len() as u32).to_le_bytes());
        out.extend([0u8; 8]);
        out.extend(data);
        let dir = tempfile::tempdir().unwrap();
        let esp = dir.path().join("m.esp");
        std::fs::write(&esp, out).unwrap();
        let h = Header::read(&esp, 16);
        assert_eq!((h.master, h.masters.as_slice()), (false, ["Morrowind.esm".to_owned()].as_slice()));
    }
}
