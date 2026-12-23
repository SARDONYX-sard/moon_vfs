//! Turns `locales/en.json` into typed keys: one module per JSON object, one constant per text,
//! documented with its English. A typo or a removed key is then a compile error, an editor
//! completes the keys, and hovering one shows its text; the JSON keeps its grouping.
//!
//! The texts of English and of every other file in `locales/` (the built-in languages) become
//! static arrays indexed by key: the program parses no JSON for them at run time, and a
//! built-in file with a key English lacks fails the build.

#![allow(clippy::expect_used, reason = "a build script reports a failure by panicking")]

use std::{collections::BTreeMap, fmt::Write as _, path::PathBuf};

use serde_json::{Map, Value};

fn main() {
    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let locales = dir.join("locales");
    let en = locales.join("en.json");
    // xtask also detects files copied with timestamps older than the previous build.
    println!("cargo::rerun-if-env-changed=MOON_LOCALES_HASH");
    println!("cargo::rerun-if-changed={}", locales.display());
    println!("cargo::rerun-if-changed={}", en.display());

    for entry in std::fs::read_dir(&locales).expect("locales/ is readable") {
        let path = entry.expect("locale entry is readable").path();
        if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("json")) && path != en {
            println!("cargo::rerun-if-changed={}", path.display());
        }
    }

    let text = std::fs::read_to_string(&en).expect("locales/en.json is readable");
    let Value::Object(root) = serde_json::from_str(&text).expect("locales/en.json is JSON") else {
        panic!("locales/en.json must be an object");
    };

    let mut names = Vec::new();
    let mut english = Vec::new();
    let mut module = String::new();
    write_module(&root, &mut String::new(), 0, &mut (&mut names, &mut english), &mut module);

    let mut out = String::from("/// The typed keys of `locales/en.json`, grouped as in the file.\npub mod k {\n");
    out.push_str(&module);
    out.push_str("}\n\n/// The dotted name of each key, by index.\n");
    let _ = writeln!(out, "pub(crate) const NAMES: [&str; {}] = [", names.len());
    for name in &names {
        let _ = writeln!(out, "    {name:?},");
    }
    out.push_str("];\n");
    texts(&mut out, &names, &english, &locales);

    let path = PathBuf::from(std::env::var("OUT_DIR").expect("set by cargo")).join("keys.rs");
    std::fs::write(path, out).expect("OUT_DIR is writable");
}

/// The dotted names and the English texts, both by key index.
type Found<'a> = (&'a mut Vec<String>, &'a mut Vec<String>);

fn write_module(map: &Map<String, Value>, prefix: &mut String, depth: usize, found: &mut Found<'_>, out: &mut String) {
    let pad = "    ".repeat(depth.saturating_add(1));
    // `"_note": "…"` is a comment for translators, not a text.
    for (key, value) in map.iter().filter(|(key, _)| !key.starts_with('_')) {
        let len = prefix.len();
        if !prefix.is_empty() {
            prefix.push('.');
        }
        prefix.push_str(key);
        match value {
            Value::Object(child) => {
                let _ = writeln!(out, "{pad}pub mod {} {{", ident(key));
                write_module(child, prefix, depth.saturating_add(1), found, out);
                let _ = writeln!(out, "{pad}}}");
            }
            Value::String(text) => {
                // Each line of the English as a doc line: what an editor shows on hover.
                for line in text.lines() {
                    let _ = writeln!(out, "{pad}#[doc = {:?}]", format!(" {line}"));
                }
                let index = found.0.len();
                let _ = writeln!(out, "{pad}pub const {}: crate::Key = crate::Key({index});", constant(key));
                found.0.push(prefix.clone());
                found.1.push(text.clone());
            }
            // `"_note": 1` and the like are comments, not texts.
            _ => {}
        }
        prefix.truncate(len);
    }
}

/// `ENGLISH`, and a `[Option<&str>; N]` per other file of `locales/` with `BUILT_IN` listing
/// them by language code.
fn texts(out: &mut String, names: &[String], english: &[String], locales: &std::path::Path) {
    let _ =
        writeln!(out, "\n/// The English text of each key.\npub(crate) static ENGLISH: [&str; {}] = [", names.len());
    for text in english {
        let _ = writeln!(out, "    {text:?},");
    }
    out.push_str("];\n");
    let mut files: Vec<PathBuf> = std::fs::read_dir(locales)
        .expect("locales/ is readable")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "json") && p.file_stem().is_some_and(|s| s != "en"))
        .collect();
    files.sort();
    let index: BTreeMap<&str, usize> = names.iter().enumerate().map(|(i, n)| (n.as_str(), i)).collect();
    let mut langs = Vec::new();
    for file in &files {
        let lang = file.file_stem().and_then(|s| s.to_str()).expect("a UTF-8 file name").to_owned();
        let text = std::fs::read_to_string(file).expect("a built-in translation is readable");
        let value: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        let mut row: Vec<Option<String>> = vec![None; names.len()];
        let mut unknown = Vec::new();
        flatten(&value, &mut String::new(), &mut |key, text| match index.get(key) {
            Some(&i) => row[i] = Some(text.to_owned()),
            None => unknown.push(key.to_owned()),
        });
        assert!(unknown.is_empty(), "{}: keys English lacks: {unknown:?}", file.display());
        let ident = format!("LANG_{}", lang.to_ascii_uppercase().replace('-', "_"));
        let _ = writeln!(out, "\nstatic {ident}: [Option<&str>; {}] = [", names.len());
        for text in &row {
            let _ = writeln!(out, "    {text:?},");
        }
        out.push_str("];\n");
        langs.push((lang, ident));
    }
    let _ = writeln!(out, "\n/// The built-in translations by language code.");
    let _ = writeln!(out, "pub(crate) static BUILT_IN: [(&str, &[Option<&str>]); {}] = [", langs.len());
    for (lang, ident) in &langs {
        let _ = writeln!(out, "    ({lang:?}, &{ident}),");
    }
    out.push_str("];\n");
}

/// Every text of a translation file with its dotted name; `_` keys are comments.
fn flatten(value: &Value, prefix: &mut String, out: &mut impl FnMut(&str, &str)) {
    match value {
        Value::Object(map) => {
            for (key, child) in map.iter().filter(|(key, _)| !key.starts_with('_')) {
                let len = prefix.len();
                if !prefix.is_empty() {
                    prefix.push('.');
                }
                prefix.push_str(key);
                flatten(child, prefix, out);
                prefix.truncate(len);
            }
        }
        Value::String(text) => out(prefix, text),
        _ => {}
    }
}

const KEYWORDS: [&str; 12] = ["as", "box", "fn", "impl", "in", "loop", "match", "mod", "move", "ref", "type", "use"];

fn ident(key: &str) -> String {
    if KEYWORDS.contains(&key) { format!("r#{key}") } else { key.to_owned() }
}

fn constant(key: &str) -> String {
    let upper = key.to_ascii_uppercase();
    if upper.starts_with(|c: char| c.is_ascii_digit()) { format!("_{upper}") } else { upper }
}
