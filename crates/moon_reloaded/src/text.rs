// SPDX-License-Identifier: GPL-3.0-or-later

//! A JSON string borrowed from the parsed bytes when it can be.

use std::{borrow::Cow, fmt};

use serde::{
    Deserialize, Deserializer,
    de::{self, Visitor},
};

/// A string of a JSON document: borrowed from the document's bytes unless it holds escapes
/// (`\\` in a path), which need a decoded copy. `null` reads as empty, as Reloaded-II's own
/// configs sanitize it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Text<'a>(pub Cow<'a, str>);

impl<'a> Text<'a> {
    /// A borrowed text.
    pub const fn new(s: &'a str) -> Self {
        Self(Cow::Borrowed(s))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::ops::Deref for Text<'_> {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Text<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de: 'a, 'a> Deserialize<'de> for Text<'a> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(TextVisitor)
    }
}

struct TextVisitor;

impl<'de> Visitor<'de> for TextVisitor {
    type Value = Text<'de>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a string or null")
    }

    fn visit_borrowed_str<E: de::Error>(self, v: &'de str) -> Result<Self::Value, E> {
        Ok(Text(Cow::Borrowed(v)))
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        Ok(Text(Cow::Owned(v.to_owned())))
    }

    fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
        Ok(Text(Cow::Owned(v)))
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(Text::default())
    }

    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(Text::default())
    }
}

/// Deserialize `T`, taking `null` as `T::default()` (Reloaded-II writes `null` for an empty
/// list in older configs).
pub(crate) fn or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Option::<T>::deserialize(deserializer).map(Option::unwrap_or_default)
}

/// `bytes` without a UTF-8 byte order mark.
pub(crate) fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)
}

/// `s` with ASCII letters lowercased, borrowed when it has none in upper case: ids are
/// compared ignoring case, and nearly all of them are already lowercase.
pub fn fold(s: &str) -> Cow<'_, str> {
    if s.bytes().any(|b| b.is_ascii_uppercase()) { Cow::Owned(s.to_ascii_lowercase()) } else { Cow::Borrowed(s) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn borrows_plain_strings_and_decodes_escaped_ones() {
        let json = br#"["plain", "C:\\Games", null]"#;
        let list: Vec<Text<'_>> = serde_json::from_slice(json).unwrap();
        assert!(matches!(list[0].0, Cow::Borrowed("plain")));
        assert_eq!(list[1].as_str(), "C:\\Games");
        assert!(matches!(list[1].0, Cow::Owned(_)));
        assert_eq!(list[2].as_str(), "");
    }

    #[test]
    fn folds_without_copying_lowercase() {
        assert!(matches!(fold("p5rpc.modloader"), Cow::Borrowed(_)));
        assert_eq!(fold("P5R.Mod"), "p5r.mod");
        assert_eq!(strip_bom(b"\xEF\xBB\xBF{}"), b"{}");
    }
}
