//! Compiled, case-insensitive glob patterns. Paths use `/` as their separator.
//! `*` and `?` stay within a segment; `**` crosses segments and `**/` may match no directory.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatternError {
    pub pos: usize,
    pub msg: &'static str,
}

impl fmt::Display for PatternError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid glob at character {}: {}", self.pos, self.msg)
    }
}

impl std::error::Error for PatternError {}

#[derive(Debug, Clone)]
enum Token {
    Literal(char),
    AnyChar,
    AnySegment,
    AnyPath,
    AnyDirectory,
    Class { negated: bool, ranges: Vec<(char, char)> },
}

#[derive(Debug, Clone)]
pub struct Pattern(Vec<Token>);

impl Pattern {
    /// Compile a pattern, rejecting malformed character classes.
    ///
    /// # Errors
    /// Returns an error for an unclosed or empty character class or a reversed range.
    pub fn new(pattern: &str) -> Result<Self, PatternError> {
        let chars: Vec<char> = pattern.to_lowercase().chars().collect();
        let mut tokens = Vec::new();
        let mut i = 0;
        while i < chars.len() {
            let token = match chars[i] {
                '*' if chars.get(i.saturating_add(1)) == Some(&'*') => {
                    i = i.saturating_add(1);
                    if chars.get(i.saturating_add(1)) == Some(&'/') {
                        i = i.saturating_add(1);
                        Token::AnyDirectory
                    } else {
                        Token::AnyPath
                    }
                }
                '*' => Token::AnySegment,
                '?' => Token::AnyChar,
                '[' => {
                    let start = i;
                    i = i.saturating_add(1);
                    let negated = chars.get(i) == Some(&'!');
                    i = i.saturating_add(usize::from(negated));
                    let first = i;
                    // A leading `]` is literal (e.g. `[]]`).
                    if chars.get(i) == Some(&']') {
                        i = i.saturating_add(1);
                    }
                    while i < chars.len() && chars[i] != ']' {
                        i = i.saturating_add(1);
                    }
                    if i == chars.len() || i == first {
                        return Err(PatternError { pos: start, msg: "unclosed or empty character class" });
                    }
                    let mut ranges = Vec::new();
                    let mut rest = &chars[first..i];
                    while let [a, after @ ..] = rest {
                        let (b, next) = match after {
                            ['-', b, next @ ..] => (b, next),
                            _ => (a, after),
                        };
                        if a > b {
                            let pos = i.saturating_sub(rest.len());
                            return Err(PatternError { pos, msg: "reversed character range" });
                        }
                        ranges.push((*a, *b));
                        rest = next;
                    }
                    Token::Class { negated, ranges }
                }
                c => Token::Literal(c),
            };
            tokens.push(token);
            i = i.saturating_add(1);
        }
        Ok(Self(tokens))
    }

    /// Match the entire path in O(pattern length * path length) time, with linear scratch space.
    #[must_use]
    pub fn matches(&self, path: &str) -> bool {
        let chars: Vec<char> = path.to_lowercase().chars().collect();
        let mut prev = vec![false; chars.len().saturating_add(1)];
        let mut next = prev.clone();
        prev[0] = true;
        for token in &self.0 {
            next.fill(false);
            match token {
                Token::AnySegment | Token::AnyPath => {
                    let mut reachable = prev[0];
                    next[0] = reachable;
                    for ((&c, &prev), next) in chars.iter().zip(&prev[1..]).zip(&mut next[1..]) {
                        reachable = prev || (reachable && (c != '/' || matches!(token, Token::AnyPath)));
                        *next = reachable;
                    }
                }
                Token::AnyDirectory => {
                    next[0] = prev[0];
                    let mut reachable = false;
                    for ((&c, &[before, after]), next) in chars.iter().zip(prev.array_windows()).zip(&mut next[1..]) {
                        reachable |= before;
                        *next = after || (reachable && c == '/');
                    }
                }
                _ => {
                    for ((&c, &prev), next) in chars.iter().zip(&prev).zip(&mut next[1..]) {
                        let hit = match token {
                            Token::Literal(literal) => c == *literal,
                            Token::AnyChar => c != '/',
                            Token::Class { negated, ranges } => {
                                c != '/' && (ranges.iter().any(|&(a, b)| a <= c && c <= b) != *negated)
                            }
                            _ => unreachable!(),
                        };
                        *next = prev && hit;
                    }
                }
            }
            std::mem::swap(&mut prev, &mut next);
        }
        prev[chars.len()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(pattern: &str, path: &str) -> bool {
        Pattern::new(pattern).unwrap().matches(path)
    }

    #[test]
    fn paths() {
        assert!(hit("**/*.pak", "a.pak"));
        assert!(hit("**/*.pak", "x/y/A.PAK"));
        assert!(!hit("*.pak", "x/a.pak"));
        assert!(hit("natives/**", "natives/stm/x.tex"));
        assert!(!hit("a?c", "a/c"));
        assert!(!hit("**/a", "ba"));
        assert!(hit("**/a", "b/a"));
        assert!(hit("", ""));
        assert!(hit("*.TXT", "\u{00c9}.txt"));
    }

    #[test]
    fn classes() {
        assert!(hit("00[1-3]??Slot.bin", "002abSLOT.BIN"));
        assert!(!hit("00[1-3]??Slot.bin", "004abSlot.bin"));
        assert!(hit("[!a-c]", "D"));
        assert!(!hit("[!a-c]", "/"));
        assert!(hit("[[]", "["));
        assert!(hit("[]]", "]"));
        assert!(hit("[-a]", "-"));
        for bad in ["[", "[]", "[!]", "[z-a]"] {
            assert!(Pattern::new(bad).is_err());
        }
    }
}
