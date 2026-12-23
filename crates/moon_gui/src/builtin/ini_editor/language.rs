//! INI for the code editor: `[section]`, `key=value`, `;` and `#` comments, as the games'
//! INIs are written. Line-local, like every service of the editor.

use std::ops::Range;

use egui::Color32;
use egui_code_editor::{Comment, Language, languages::Palette};

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Ini;

impl Language for Ini {
    fn comment(&self) -> Option<Comment> {
        Some(Comment::Line(";"))
    }

    /// Ranges are in chars, as the editor counts them.
    fn highlight(&self, line: &str, visuals: &egui::Visuals) -> Vec<(Range<usize>, Color32)> {
        let p = Palette::new(visuals.dark_mode);
        let chars: Vec<char> = line.chars().collect();
        let start = chars.iter().position(|c| !c.is_whitespace()).unwrap_or(chars.len());
        let end = chars.len();
        match chars.get(start) {
            None => Vec::new(),
            Some(';' | '#') => vec![(start..end, p.comment)],
            Some('[') => {
                let close = chars[start..]
                    .iter()
                    .position(|&c| c == ']')
                    .map_or(end, |i| start.saturating_add(i).saturating_add(1));
                vec![(start..close, p.tag)]
            }
            Some(_) => match chars[start..].iter().position(|&c| c == '=') {
                Some(i) => {
                    let eq = start.saturating_add(i);
                    let value = &chars[eq.saturating_add(1)..];
                    let numeric = !value.is_empty()
                        && value.iter().all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | ' '));
                    let color = if numeric { p.number } else { p.string };
                    vec![(start..eq, p.attr), (eq..eq.saturating_add(1), p.punct), (eq.saturating_add(1)..end, color)]
                }
                None => Vec::new(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_keys_values_and_comments() {
        let v = egui::Visuals::dark();
        let p = Palette::new(true);
        assert_eq!(Ini.highlight("  [Display]", &v), vec![(2..11, p.tag)]);
        assert_eq!(Ini.highlight("; note", &v), vec![(0..6, p.comment)]);
        assert_eq!(Ini.highlight("iSize W=1920", &v), vec![(0..7, p.attr), (7..8, p.punct), (8..12, p.number)]);
        assert_eq!(Ini.highlight("sName=Ä", &v)[2], (6..7, p.string));
        assert!(Ini.highlight("plain", &v).is_empty());
    }
}
