//! A small reader for Valve's text KeyValues format (`.vdf`, `.acf`).
//!
//! Only what Steam's library files use is supported: quoted or bare tokens, nested `{ }`
//! blocks, `//` comments and the `\\` / `\"` escapes. A full KeyValues implementation
//! (conditionals, `#include`) is not needed to find games and would only add code to maintain.
//!
//! Format example (`steamapps/libraryfolders.vdf`):
//!
//! ```text
//! "libraryfolders"
//! {
//!     "0" { "path" "C:\\Program Files (x86)\\Steam"  "apps" { "489830" "12345" } }
//! }
//! ```

/// A value: a string, or a block of key/value pairs in file order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Str(String),
    Block(Vec<(String, Value)>),
}

impl Value {
    /// The first child with `key` (keys compare ASCII case-insensitively, as Steam does).
    pub fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Block(items) => items.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v),
            Self::Str(_) => None,
        }
    }

    /// Children of a block, empty for a string.
    pub fn entries(&self) -> &[(String, Self)] {
        match self {
            Self::Block(items) => items,
            Self::Str(_) => &[],
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            Self::Block(_) => None,
        }
    }
}

/// Parse a document into its top-level block.
///
/// Returns `None` on malformed input. Steam rewrites these files itself, so a broken one is
/// rare; callers treat it as "no data" instead of failing the whole detection.
pub fn parse(text: &str) -> Option<Value> {
    let mut tokens = Tokens { rest: text };
    let items = parse_block(&mut tokens, false)?;
    Some(Value::Block(items))
}

#[derive(Debug, PartialEq, Eq)]
enum Token {
    Str(String),
    Open,
    Close,
}

fn parse_block(tokens: &mut Tokens<'_>, nested: bool) -> Option<Vec<(String, Value)>> {
    let mut items = Vec::new();
    loop {
        let key = match tokens.next() {
            Some(Token::Str(key)) => key,
            Some(Token::Close) if nested => return Some(items),
            None if !nested => return Some(items),
            _ => return None,
        };
        let value = match tokens.next()? {
            Token::Str(value) => Value::Str(value),
            Token::Open => Value::Block(parse_block(tokens, true)?),
            Token::Close => return None,
        };
        items.push((key, value));
    }
}

struct Tokens<'a> {
    rest: &'a str,
}

impl Tokens<'_> {
    fn next(&mut self) -> Option<Token> {
        self.skip_space_and_comments();
        let mut chars = self.rest.chars();
        let token = match chars.next()? {
            '{' => Token::Open,
            '}' => Token::Close,
            '"' => return self.quoted(),
            _ => return self.bare(),
        };
        self.rest = chars.as_str();
        Some(token)
    }

    fn skip_space_and_comments(&mut self) {
        loop {
            self.rest = self.rest.trim_start();
            match self.rest.strip_prefix("//") {
                Some(comment) => self.rest = comment.split_once('\n').map_or("", |(_, after)| after),
                None => return,
            }
        }
    }

    fn quoted(&mut self) -> Option<Token> {
        let mut out = String::new();
        let mut chars = self.rest[1..].chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => {
                    self.rest = chars.as_str();
                    return Some(Token::Str(out));
                }
                '\\' => match chars.next()? {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    other => out.push(other),
                },
                c => out.push(c),
            }
        }
        None // unterminated string
    }

    fn bare(&mut self) -> Option<Token> {
        let end =
            self.rest.find(|c: char| c.is_whitespace() || matches!(c, '{' | '}' | '"')).unwrap_or(self.rest.len());
        let (word, rest) = self.rest.split_at(end);
        self.rest = rest;
        Some(Token::Str(word.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_library_folders() {
        let text = r#"
            "libraryfolders"
            {
                // comment
                "0" { "path" "C:\\Steam" "apps" { "489830" "1" } }
                "1" { "path" "D:\\Games" }
            }"#;
        let doc = parse(text).unwrap();
        let folders = doc.get("libraryfolders").unwrap();
        assert_eq!(folders.entries().len(), 2);
        let first = &folders.entries()[0].1;
        assert_eq!(first.get("path").and_then(Value::as_str), Some(r"C:\Steam"));
        assert!(first.get("apps").unwrap().get("489830").is_some());
    }

    #[test]
    fn rejects_unbalanced() {
        assert_eq!(parse(r#""a" { "b" "c""#), None);
        assert_eq!(parse(r#""a" }"#), None);
    }
}
