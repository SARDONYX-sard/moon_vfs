//! JSON for the code editor, colored line by line: keys, strings, numbers, words, and the `//`
//! and `/* */` comments many mods' config files have (a block comment on its first line only).

use std::ops::Range;

use egui::Color32;
use egui_code_editor::{Comment, Language, languages::Palette};

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Json;

impl Language for Json {
    fn comment(&self) -> Option<Comment> {
        Some(Comment::Line("//"))
    }

    /// Ranges are in chars, as the editor counts them.
    fn highlight(&self, line: &str, visuals: &egui::Visuals) -> Vec<(Range<usize>, Color32)> {
        let p = Palette::new(visuals.dark_mode);
        let chars: Vec<char> = line.chars().collect();
        let mut out = Vec::new();
        let mut at = 0_usize;
        while let Some(&c) = chars.get(at) {
            let rest = &chars[at..];
            let (len, color) = match c {
                '"' => {
                    let len = string_len(rest);
                    let key = rest[len..].iter().find(|c| !c.is_whitespace()) == Some(&':');
                    (len, Some(if key { p.tag } else { p.string }))
                }
                '/' if rest.starts_with(&['/', '/']) => (rest.len(), Some(p.comment)),
                '/' if rest.starts_with(&['/', '*']) => (block_len(rest), Some(p.comment)),
                '{' | '}' | '[' | ']' | ':' | ',' => (1, Some(p.punct)),
                '-' | '+' | '.' | '0'..='9' => (word_len(rest), Some(p.number)),
                // `true`, `false`, `null`.
                _ if c.is_alphabetic() => (word_len(rest), Some(p.number)),
                _ => (1, None),
            };
            let end = at.saturating_add(len);
            out.extend(color.map(|color| (at..end, color)));
            at = end;
        }
        out
    }
}

/// Length of the string `rest` starts with, both quotes included; to the end if it is not closed.
fn string_len(rest: &[char]) -> usize {
    let mut escaped = false;
    for (i, &c) in rest.iter().enumerate().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => return i.saturating_add(1),
            _ => {}
        }
    }
    rest.len()
}

fn block_len(rest: &[char]) -> usize {
    // From after `/*`: `/*/` does not close itself.
    let close = rest[2..].windows(2).position(|pair| pair == ['*', '/']);
    close.map_or(rest.len(), |i| i.saturating_add(4))
}

/// Length of a number or word; at least 1, as `rest` starts with one.
fn word_len(rest: &[char]) -> usize {
    let part = |c: &char| c.is_alphanumeric() || matches!(c, '-' | '+' | '.' | '_');
    rest.iter().position(|c| !part(c)).unwrap_or(rest.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The colored parts of `line`, as text.
    fn parts(line: &str) -> Vec<(String, Color32)> {
        let chars: Vec<char> = line.chars().collect();
        let ranges = Json.highlight(line, &egui::Visuals::dark());
        ranges.into_iter().map(|(range, color)| (chars[range].iter().collect(), color)).collect()
    }

    #[test]
    fn keys_values_and_comments() {
        let p = Palette::new(true);
        let expect = |line: &str, expected: &[(&str, Color32)]| {
            let expected: Vec<_> = expected.iter().map(|(text, color)| ((*text).to_owned(), *color)).collect();
            assert_eq!(parts(line), expected, "{line}");
        };
        expect(
            r#"  "名前" : "月", // note"#,
            &[(r#""名前""#, p.tag), (":", p.punct), (r#""月""#, p.string), (",", p.punct), ("// note", p.comment)],
        );
        expect(
            "[-1.5e+3, true]",
            &[("[", p.punct), ("-1.5e+3", p.number), (",", p.punct), ("true", p.number), ("]", p.punct)],
        );
        // An escaped quote, and a colon or slashes inside a string.
        expect(r#""a\"b: //c""#, &[(r#""a\"b: //c""#, p.string)]);
        expect("/*/ x */ 1", &[("/*/ x */", p.comment), ("1", p.number)]);
        // Not closed on this line, and characters that are no JSON.
        expect(r#""open\"#, &[(r#""open\"#, p.string)]);
        expect("/* open", &[("/* open", p.comment)]);
        expect("/ @", &[]);
    }
}
