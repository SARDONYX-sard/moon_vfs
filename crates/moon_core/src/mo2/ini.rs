// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Mod Organizer 2 (https://github.com/ModOrganizer2/modorganizer):
// - src/settings.cpp (keys of ModOrganizer.ini, written through Qt's QSettings IniFormat)

//! The subset of Qt's `QSettings` INI format that `ModOrganizer.ini` uses.
//!
//! Why not a generic INI crate: QSettings has its own value encoding (`@ByteArray(...)`
//! wrappers, `\\` escapes, quoted strings) and keys with `\` (`1\title`), which generic parsers
//! get wrong. Supporting just these rules is small and keeps the dependency list short.
//!
//! Unknown sections and keys are preserved, so updating an existing `ModOrganizer.ini` never
//! loses settings MO2 needs.

/// An INI document, keeping section and key order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ini {
    sections: Vec<(String, Vec<(String, String)>)>,
}

impl Ini {
    pub fn parse(text: &str) -> Self {
        let mut ini = Self::default();
        let mut current = String::new();
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                current = name.to_owned();
                ini.section_mut(&current);
            } else if let Some((key, raw)) = line.split_once('=') {
                ini.section_mut(&current).push((key.trim().to_owned(), raw.trim().to_owned()));
            }
        }
        ini
    }

    /// A decoded value (see [`decode`]).
    pub fn get(&self, section: &str, key: &str) -> Option<String> {
        let (_, entries) = self.sections.iter().find(|(name, _)| name == section)?;
        entries.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, raw)| decode(raw))
    }

    /// The value as written, without decoding (for QSettings types such as `@Variant`).
    pub fn get_raw(&self, section: &str, key: &str) -> Option<&str> {
        let (_, entries) = self.sections.iter().find(|(name, _)| name == section)?;
        entries.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, raw)| raw.as_str())
    }

    /// Set an already encoded value.
    pub fn set_raw(&mut self, section: &str, key: &str, raw: String) {
        let entries = self.section_mut(section);
        match entries.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
            Some(entry) => entry.1 = raw,
            None => entries.push((key.to_owned(), raw)),
        }
    }

    /// Set a value, encoding it (see [`encode`]); replaces an existing key in place.
    pub fn set(&mut self, section: &str, key: &str, value: &str) {
        let raw = encode(value);
        let entries = self.section_mut(section);
        match entries.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
            Some(entry) => entry.1 = raw,
            None => entries.push((key.to_owned(), raw)),
        }
    }

    /// Remove a whole section (used to rewrite list-like sections such as executables).
    pub fn remove_section(&mut self, section: &str) {
        self.sections.retain(|(name, _)| name != section);
    }

    fn section_mut(&mut self, name: &str) -> &mut Vec<(String, String)> {
        let index = match self.sections.iter().position(|(n, _)| n == name) {
            Some(index) => index,
            None => {
                self.sections.push((name.to_owned(), Vec::new()));
                self.sections.len().saturating_sub(1)
            }
        };
        &mut self.sections[index].1
    }
}

impl std::fmt::Display for Ini {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (name, entries) in &self.sections {
            writeln!(f, "[{name}]")?;
            for (key, raw) in entries {
                writeln!(f, "{key}={raw}")?;
            }
            writeln!(f)?;
        }
        Ok(())
    }
}

/// Decode a raw QSettings value: `@ByteArray(x)` → `x`, `"a\"b"` → `a"b`, `a\\b` → `a\b`.
///
/// Non-ASCII text is written as `\xHHHH` escapes (UTF-16 code units) in strings, and as
/// `\xHH` bytes of UTF-8 in byte arrays (MO2 stores paths and profile names that way, so a
/// Japanese profile name arrives as `@ByteArray(\xe3\x82\xaa...)`).
pub fn decode(raw: &str) -> String {
    let (raw, bytes) = match raw.strip_prefix("@ByteArray(").and_then(|r| r.strip_suffix(')')) {
        Some(inner) => (inner, true),
        None => (raw, false),
    };
    let raw = raw.strip_prefix('"').and_then(|r| r.strip_suffix('"')).unwrap_or(raw);
    // Nothing to decode in most values, and a `meta.ini` is read for every mod.
    if !raw.contains('\\') && (!bytes || raw.is_ascii()) {
        return raw.to_owned();
    }
    let mut units: Vec<u16> = Vec::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            let mut buf = [0u16; 2];
            units.extend_from_slice(c.encode_utf16(&mut buf));
            continue;
        }
        match chars.next() {
            Some('n') => units.push(u16::from(b'\n')),
            Some('t') => units.push(u16::from(b'\t')),
            Some('r') => units.push(u16::from(b'\r')),
            Some('x') => units.push(digits(&mut chars, 16, 4)),
            // QSettings writes NUL as `\0` (QColor values); other octal escapes do not occur.
            Some('0') => units.push(0),
            Some(other) => {
                let mut buf = [0u16; 2];
                units.extend_from_slice(other.encode_utf16(&mut buf));
            }
            None => units.push(u16::from(b'\\')),
        }
    }
    if bytes {
        // Each unit is one byte (Latin-1); together they are UTF-8.
        let bytes: Vec<u8> = units.iter().map(|&u| u as u8).collect();
        String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
    } else {
        String::from_utf16_lossy(&units)
    }
}

/// Read up to `max` digits of `radix`; returns their value (0 when there are none).
fn digits(chars: &mut std::iter::Peekable<std::str::Chars<'_>>, radix: u32, max: usize) -> u16 {
    let mut value: u32 = 0;
    for _ in 0..max {
        match chars.peek().and_then(|c| c.to_digit(radix)) {
            Some(d) => {
                value = value.saturating_mul(radix).saturating_add(d);
                chars.next();
            }
            None => break,
        }
    }
    u16::try_from(value).unwrap_or(u16::MAX)
}

/// Encode a value so QSettings reads it back unchanged. Quoted only when needed, to keep the
/// file readable for users who edit it by hand.
pub fn encode(value: &str) -> String {
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
    let needs_quotes = value.contains([';', ',', '=', '"']) || value.starts_with(' ') || value.ends_with(' ');
    if needs_quotes { format!("\"{escaped}\"") } else { escaped }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_mo2_byte_arrays_with_utf8_and_backslashes() {
        let ini = Ini::parse(concat!(
            "[General]\n",
            "gamePath=@ByteArray(D:\\\\STEAM\\\\steamapps\\\\common\\\\Sekiro)\n",
            "selected_profile=@ByteArray(\\xe3\\x82\\xaa\\xe3\\x83\\xaa)\n",
            "[Settings]\n",
            "base_directory=D:/GAME/Mod Organizer Games/Sekiro\n",
            "name=caf\\xe9\n",
        ));
        assert_eq!(ini.get("General", "gamePath").unwrap(), r"D:\STEAM\steamapps\common\Sekiro");
        assert_eq!(ini.get("General", "selected_profile").unwrap(), "オリ");
        assert_eq!(ini.get("Settings", "base_directory").unwrap(), "D:/GAME/Mod Organizer Games/Sekiro");
        assert_eq!(ini.get("Settings", "name").unwrap(), "café");
    }

    #[test]
    fn decodes_qsettings_values() {
        let ini = Ini::parse(
            "[General]\ngamePath=@ByteArray(C:\\\\Games\\\\Skyrim)\nname=\"a, b\"\n[customExecutables]\n1\\title=SKSE\n",
        );
        assert_eq!(ini.get("General", "gamePath").unwrap(), r"C:\Games\Skyrim");
        assert_eq!(ini.get("General", "name").unwrap(), "a, b");
        assert_eq!(ini.get("customExecutables", r"1\title").unwrap(), "SKSE");
    }

    #[test]
    fn set_roundtrips_and_keeps_unknown_keys() {
        let mut ini = Ini::parse("[General]\nother=1\n");
        ini.set("General", "path", r#"C:\x "y", z"#);
        let again = Ini::parse(&ini.to_string());
        assert_eq!(again.get("General", "path").unwrap(), r#"C:\x "y", z"#);
        assert_eq!(again.get("General", "other").unwrap(), "1");
    }
}
