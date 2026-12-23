//! Morrowind's plugin list: the `[Game Files]` section of `Morrowind.ini` in the game folder
//! (`GameFile0=Morrowind.esm`, ...), enabled plugins only. The load order itself comes from
//! the files' times.
//!
//! The INI is Windows-1252 (or another ANSI code page): it is edited as bytes, one char per
//! byte, so text outside the section comes back unchanged.

use super::Plugin;

const SECTION: &str = "[Game Files]";

/// `ini` (the current `Morrowind.ini`; empty when there is none) with its `[Game Files]`
/// section listing the enabled `plugins` in order. Other sections are kept as they are.
pub fn game_files_ini(ini: &[u8], plugins: &[Plugin]) -> Vec<u8> {
    let text: String = ini.iter().map(|&b| char::from(b)).collect();
    let mut section = format!("{SECTION}\r\n");
    for (i, p) in plugins.iter().filter(|p| p.enabled).enumerate() {
        section.push_str(&format!("GameFile{i}={}\r\n", p.name));
    }

    let mut out = String::with_capacity(text.len().saturating_add(section.len()));
    let mut lines = text.split_inclusive('\n').peekable();
    let mut written = false;
    while let Some(line) = lines.next() {
        if line.trim().eq_ignore_ascii_case(SECTION) {
            out.push_str(&section);
            written = true;
            // Skip the old section up to the next one.
            while lines.peek().is_some_and(|l| !l.trim_start().starts_with('[')) {
                lines.next();
            }
            if lines.peek().is_some() {
                out.push_str("\r\n");
            }
        } else {
            out.push_str(line);
        }
    }
    if !written {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push_str("\r\n");
        }
        out.push_str(&section);
    }
    // Back to one byte per char; a name the code page cannot hold could not load anyway.
    out.chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::Header;

    fn plugin(name: &str, enabled: bool) -> Plugin {
        Plugin {
            name: name.into(),
            enabled,
            origin: None,
            header: Header::default(),
            primary: false,
            path: name.into(),
        }
    }

    #[test]
    fn replaces_the_section_and_keeps_the_rest() {
        let ini = b"[General]\r\nA=1\r\n[Game Files]\r\nGameFile0=Morrowind.esm\r\nGameFile1=Old.esp\r\n\r\n[Archives]\r\nArchive 0=Tribunal.bsa\r\nCaf\xe9=1\r\n";
        let plugins = [plugin("Morrowind.esm", true), plugin("Off.esp", false), plugin("New.esp", true)];
        let out = game_files_ini(ini, &plugins);
        assert_eq!(
            out,
            b"[General]\r\nA=1\r\n[Game Files]\r\nGameFile0=Morrowind.esm\r\nGameFile1=New.esp\r\n\r\n[Archives]\r\nArchive 0=Tribunal.bsa\r\nCaf\xe9=1\r\n"
        );
    }

    #[test]
    fn adds_the_section_when_missing() {
        let out = game_files_ini(b"[General]\r\nA=1", &[plugin("Morrowind.esm", true)]);
        assert_eq!(out, b"[General]\r\nA=1\r\n[Game Files]\r\nGameFile0=Morrowind.esm\r\n");
    }
}
