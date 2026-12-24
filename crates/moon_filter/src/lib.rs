//! What a list's filter box means. Always case-insensitive:
//!
//! * `armor`: contains the text;
//! * `*.dds`, `a?c*`: with a `*` or `?`, a wildcard for the whole name, or for the end of a path
//!   from any folder on (`textures/**/*_n.dds`). `*` and `?` stay within a folder, `**` does not;
//! * `re:^(cbbe|3ba)`: after `re:`, a regular expression found anywhere.
//!
//! `[` is plain text in a wildcard, unlike in a shell: mod names are full of `[SE]` tags.
//!
//! All three compile to one regex: it searches without allocating, which matters for file trees
//! of hundreds of thousands of paths.

use regex::{Regex, RegexBuilder};

/// Starts a regular expression.
pub const REGEX_PREFIX: &str = "re:";

/// A compiled filter.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    /// `None` lets everything through.
    regex: Option<Regex>,
    error: Option<String>,
}

impl Filter {
    /// Never fails: an invalid expression (one half typed) shows everything, as in MO2, and
    /// says why in [`Self::error`].
    pub fn new(text: &str) -> Self {
        let text = text.trim();
        let pattern = match text.strip_prefix(REGEX_PREFIX) {
            Some(regex) => regex.trim_start().to_owned(),
            None if text.contains(['*', '?']) => wildcard(text),
            None => regex::escape(text),
        };
        if pattern.is_empty() {
            return Self::default();
        }
        match RegexBuilder::new(&pattern).case_insensitive(true).build() {
            Ok(regex) => Self { regex: Some(regex), error: None },
            Err(e) => Self { regex: None, error: Some(e.to_string()) },
        }
    }

    /// Whether everything matches: nothing (valid) was typed.
    pub const fn is_empty(&self) -> bool {
        self.regex.is_none()
    }

    pub fn matches(&self, text: &str) -> bool {
        self.regex.as_ref().is_none_or(|r| r.is_match(text))
    }

    /// Why the expression is invalid.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

/// The regex of a wildcard. Either slash separates folders, in the pattern and in the text.
fn wildcard(pattern: &str) -> String {
    let mut out = String::from(r"(?:^|[/\\])");
    let mut rest = pattern;
    while let Some(c) = rest.chars().next() {
        let (token, regex) = if rest.starts_with("**/") || rest.starts_with(r"**\") {
            (3, r"(?:.*[/\\])?")
        } else if rest.starts_with("**") {
            (2, ".*")
        } else {
            match c {
                '*' => (1, r"[^/\\]*"),
                '?' => (1, r"[^/\\]"),
                '/' | '\\' => (1, r"[/\\]"),
                _ => {
                    let end = rest.find(['*', '?', '/', '\\']).unwrap_or(rest.len());
                    out.push_str(&regex::escape(&rest[..end]));
                    (end, "")
                }
            }
        };
        out.push_str(regex);
        rest = &rest[token..];
    }
    out.push('$');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(filter: &str, text: &str) -> bool {
        let filter = Filter::new(filter);
        assert_eq!(filter.error(), None);
        filter.matches(text)
    }

    #[test]
    fn plain_text_is_contained_in_any_case() {
        assert!(hit(" ArM ", "Heavy armor"));
        assert!(hit("[se] a.b", "Mod [SE] A.B"));
        assert!(!hit("a.b", "axb"), "a dot is a dot");
        assert!(hit("É", "é.esp"));
        for empty in ["", "  ", "re:"] {
            assert!(Filter::new(empty).is_empty());
            assert!(hit(empty, "anything"));
        }
    }

    #[test]
    fn wildcards_match_whole_names() {
        assert!(hit("sky*ui", "SkyUI"));
        assert!(!hit("sky*ui", "SkyUI SE"));
        assert!(hit("*[SE]*", "Mod [SE] x"));
        assert!(!hit("*[SE]*", "Mod SE x"), "brackets are text");
        assert!(hit("a?c", "abc") && !hit("a?c", "ac"));
    }

    #[test]
    fn wildcards_match_paths_from_any_folder() {
        assert!(hit("*.dds", "textures/a/b.DDS"));
        assert!(!hit("*.dds", "textures/a/b.dds.bak"));
        assert!(hit("a/*.dds", r"textures\a\b.dds"));
        assert!(!hit("textures/*.dds", "textures/a/b.dds"));
        assert!(hit("textures/**/*.dds", "textures/a/b/c.dds"));
        assert!(hit("textures/**/*.dds", "textures/c.dds"));
        assert!(hit("textures/**", "textures/a/b.dds"));
        assert!(!hit("b*.dds", "textures/ab.dds"), "names match from their start");
    }

    #[test]
    fn regular_expressions_and_their_errors() {
        assert!(hit("re:^(cbbe|3ba)", "CBBE body"));
        assert!(hit(r"re: \d+$", "patch 12"));
        assert!(!hit("re:^body", "cbbe body"));
        let half = Filter::new("re:(cbbe");
        assert!(half.error().is_some());
        assert!(half.is_empty() && half.matches("anything"));
    }
}
