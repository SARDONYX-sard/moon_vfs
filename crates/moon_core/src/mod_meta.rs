// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Mod Organizer 2 (https://github.com/ModOrganizer2/modorganizer):
// - src/modinforegular.cpp (keys of a mod's meta.ini)
// - Qt's QSettings / QDataStream encoding of QColor (`@Variant(...)`)

//! A mod's `meta.ini`: version, notes, Nexus id, custom web page, source archive, separator
//! color.
//!
//! Kept in MO2's file and format (not in the store) because it belongs to the mod directory:
//! MO2 reads and writes the same file when both managers share a mods directory, and the data
//! moves with the mod. Unknown keys are preserved on write.

use std::path::Path;

use crate::{
    error::{IoAt as _, Result},
    mo2::ini::Ini,
};

pub const META_FILE: &str = "meta.ini";
const GENERAL: &str = "General";
/// Ours: MO2 has no such state, and keeps keys it does not know.
const PINNED: &str = "moonPinned";

/// What the grid and the info dialog show of a mod.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModMeta {
    pub version: String,
    /// One-line comment (MO2's "comments").
    pub comments: String,
    /// Longer notes (MO2's "notes", HTML in MO2; kept as given).
    pub notes: String,
    pub nexus_id: Option<u64>,
    /// The latest version on Nexus at the last update check (MO2's `newestVersion`).
    pub newest_version: String,
    /// The version on Nexus the user does not want (MO2's `ignoredVersion`): a later one is
    /// told again.
    pub ignored_version: String,
    /// The installed version stays: no update is told or installed until this is taken back.
    pub pinned: bool,
    /// The archive the mod was installed from (file name in the downloads directory).
    pub installation_file: String,
    /// Separator color (MO2's `color`).
    pub color: Option<[u8; 3]>,
    /// The mod's own web page, for mods not on Nexus (MO2's `url` with `hasCustomURL`);
    /// empty: none.
    pub custom_url: String,
}

impl ModMeta {
    /// Read `<dir>/meta.ini`; a missing or unreadable file gives empty metadata.
    pub fn read(dir: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(dir.join(META_FILE)) else { return Self::default() };
        let ini = Ini::parse(&text);
        let get = |key: &str| ini.get(GENERAL, key).unwrap_or_default();
        Self {
            version: get("version"),
            comments: get("comments"),
            notes: get("notes"),
            nexus_id: get("modid").parse().ok().filter(|&id| id > 0),
            newest_version: get("newestVersion"),
            ignored_version: get("ignoredVersion"),
            pinned: get(PINNED) == "true",
            installation_file: get("installationFile"),
            color: ini.get_raw(GENERAL, "color").and_then(decode_color),
            // MO2 keeps an unused URL with the flag off: only a flagged one counts.
            custom_url: if get("hasCustomURL") == "true" { get("url") } else { String::new() },
        }
    }

    /// The custom web page, when it is one a browser should open (`http`/`https`): the file
    /// is shared with other programs, and opening any text could start a local program.
    pub fn web_page(&self) -> Option<&str> {
        let url = self.custom_url.trim();
        let scheme = url.split_once("://")?.0;
        (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")).then_some(url)
    }

    /// Nexus has a newer version than the installed one that the user wants to hear of (MO2
    /// shows the version in red).
    pub fn update_available(&self) -> bool {
        !self.pinned && !self.update_ignored() && self.newer_known()
    }

    /// The newer version is the one the user ignores.
    pub fn update_ignored(&self) -> bool {
        !self.ignored_version.is_empty() && self.ignored_version == self.newest_version && self.newer_known()
    }

    fn newer_known(&self) -> bool {
        crate::version::is_newer(&self.newest_version, &self.version)
    }

    /// Update `<dir>/meta.ini`, keeping keys this type does not know.
    ///
    /// # Errors
    /// Fails when the file exists but cannot be read, or cannot be written.
    pub fn write(&self, dir: &Path) -> Result<()> {
        let path = dir.join(META_FILE);
        let mut ini = match std::fs::read_to_string(&path) {
            Ok(text) => Ini::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ini::default(),
            Err(e) => return Err(e).at(path),
        };
        ini.set(GENERAL, "version", &self.version);
        ini.set(GENERAL, "comments", &self.comments);
        ini.set(GENERAL, "notes", &self.notes);
        ini.set(GENERAL, "modid", &self.nexus_id.unwrap_or(0).to_string());
        ini.set(GENERAL, "newestVersion", &self.newest_version);
        // Only where it says something, or says it no longer: most mods have neither.
        if !self.ignored_version.is_empty() || ini.get(GENERAL, "ignoredVersion").is_some() {
            ini.set(GENERAL, "ignoredVersion", &self.ignored_version);
        }
        if self.pinned || ini.get(GENERAL, PINNED).is_some() {
            ini.set(GENERAL, PINNED, if self.pinned { "true" } else { "false" });
        }
        ini.set(GENERAL, "installationFile", &self.installation_file);
        ini.set(GENERAL, "hasCustomURL", if self.custom_url.trim().is_empty() { "false" } else { "true" });
        if !self.custom_url.trim().is_empty() {
            ini.set(GENERAL, "url", self.custom_url.trim());
        }
        match self.color {
            Some(rgb) => ini.set_raw(GENERAL, "color", encode_color(rgb)),
            None => ini.set_raw(GENERAL, "color", String::new()),
        }
        std::fs::create_dir_all(dir).at(dir)?;
        std::fs::write(&path, ini.to_string()).at(path)
    }
}

/// `QColor` as `QDataStream` writes it: type id 0x43 (u32), spec (u8, 1 = RGB), then alpha,
/// red, green, blue and padding as u16 (8-bit values scaled by 257).
const QCOLOR_LEN: usize = 4 + 1 + 2 * 5;

/// Decode `@Variant(\0\0\0\x43\x1\xff\xff...)`.
fn decode_color(raw: &str) -> Option<[u8; 3]> {
    let inner = raw.strip_prefix("@Variant(")?.strip_suffix(')')?;
    let bytes = unescape_bytes(inner);
    if bytes.len() < QCOLOR_LEN || bytes[..4] != [0, 0, 0, 0x43] || bytes[4] != 1 {
        return None;
    }
    Some([bytes[7], bytes[9], bytes[11]]) // high byte of each u16
}

fn encode_color([r, g, b]: [u8; 3]) -> String {
    let mut bytes = vec![0, 0, 0, 0x43, 1, 0xff, 0xff];
    for c in [r, g, b] {
        bytes.extend([c, c]); // c * 257 as big-endian u16
    }
    bytes.extend([0, 0]);
    format!("@Variant({})", escape_bytes(&bytes))
}

/// QSettings' byte escapes: `\0`, `\xNN` (hex digits read greedily, as Qt does), `\\` etc.
fn unescape_bytes(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c as u8);
            continue;
        }
        match chars.next() {
            Some('0') => out.push(0),
            Some('x') => {
                let mut value = 0u32;
                while let Some(d) = chars.peek().and_then(|d| d.to_digit(16)) {
                    value = (value << 4) | d; // only the low byte is kept, however many digits
                    chars.next();
                }
                out.push((value & 0xff) as u8);
            }
            Some('n') => out.push(b'\n'),
            Some('t') => out.push(b'\t'),
            Some(other) => out.push(other as u8),
            None => {}
        }
    }
    out
}

/// The inverse of [`unescape_bytes`]. A printable character after a hex escape that is itself
/// a hex digit is escaped too, or a reader would take it as part of the number.
fn escape_bytes(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut after_hex = false;
    for &b in bytes {
        let printable = b.is_ascii_graphic() && b != b'\\' && b != b'(' && b != b')';
        if b == 0 {
            out.push_str("\\0");
            after_hex = false;
        } else if printable && !(after_hex && b.is_ascii_hexdigit()) {
            out.push(char::from(b));
            after_hex = false;
        } else {
            out.push_str(&format!("\\x{b:x}"));
            after_hex = true;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_mo2_separator_color_and_round_trips() {
        // As MO2 writes it for rgb(255, 255, 85).
        let raw = r"@Variant(\0\0\0\x43\x1\xff\xff\xff\xff\xff\xffUU\0\0)";
        assert_eq!(decode_color(raw), Some([255, 255, 85]));
        for rgb in [[255, 255, 85], [1, 2, 3], [0xab, 0x10, 0x0c]] {
            assert_eq!(decode_color(&encode_color(rgb)), Some(rgb));
        }
    }

    #[test]
    fn write_keeps_unknown_keys() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(META_FILE), "[General]\ngameName=SkyrimSE\nversion=1.0\n").unwrap();
        let mut meta = ModMeta::read(dir.path());
        assert_eq!(meta.version, "1.0");
        meta.version = "2.0".into();
        meta.color = Some([10, 20, 30]);
        meta.write(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(META_FILE)).unwrap();
        assert!(text.contains("gameName=SkyrimSE"));
        assert_eq!(ModMeta::read(dir.path()), meta);
    }

    #[test]
    fn an_ignored_version_is_told_again_when_a_later_one_comes_but_a_pin_stays() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(META_FILE), "[General]\nversion=1.0\nnewestVersion=1.1\n").unwrap();
        let mut meta = ModMeta::read(dir.path());
        assert!(meta.update_available() && !meta.update_ignored());

        meta.ignored_version.clone_from(&meta.newest_version);
        meta.write(dir.path()).unwrap();
        meta = ModMeta::read(dir.path());
        assert!(meta.update_ignored() && !meta.update_available());
        meta.newest_version = "1.2".into();
        assert!(meta.update_available() && !meta.update_ignored());

        meta.pinned = true;
        meta.write(dir.path()).unwrap();
        meta = ModMeta::read(dir.path());
        assert!(meta.pinned && !meta.update_available());
        (meta.pinned, meta.ignored_version) = (false, String::new());
        meta.write(dir.path()).unwrap();
        assert_eq!(ModMeta::read(dir.path()), meta);
        assert!(meta.update_available());
    }

    #[test]
    fn a_hex_escape_of_any_length_keeps_its_low_byte() {
        assert_eq!(unescape_bytes(r"\x123456789abcdef\x7"), [0xef, 7]);
    }

    #[test]
    fn custom_url_as_mo2_keeps_it() {
        let dir = tempfile::tempdir().unwrap();
        // An unflagged URL is not the mod's page.
        std::fs::write(dir.path().join(META_FILE), "[General]\nurl=https://old.example\nhasCustomURL=false\n").unwrap();
        let mut meta = ModMeta::read(dir.path());
        assert_eq!(meta.custom_url, "");
        meta.custom_url = "https://example.com/mod".into();
        meta.write(dir.path()).unwrap();
        let read = ModMeta::read(dir.path());
        assert_eq!(read.web_page(), Some("https://example.com/mod"));
        for not_web in ["C:/Windows/notepad.exe", "file:///C:/x.bat", "example.com"] {
            assert_eq!(ModMeta { custom_url: not_web.into(), ..ModMeta::default() }.web_page(), None, "{not_web}");
        }
    }
}
