// SPDX-License-Identifier: GPL-3.0-or-later

//! Machine translation of mod descriptions (the mod site window) into the UI's language, by
//! Google Translate's public endpoint (no key). Only the text is sent; results are kept for
//! the session.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rustc_hash::FxHashMap;

const ENDPOINT: &str = "https://translate.googleapis.com/translate_a/single";
/// Most characters sent at once: Google refuses requests much longer than 5000.
const CHUNK_CHARS: usize = 3000;

/// Where a translation stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Translation {
    Pending,
    Done(String),
    Failed(String),
}

/// Translations made or under way, by target language and source text.
#[derive(Debug, Clone, Default)]
pub(crate) struct Translator {
    cache: Arc<Mutex<FxHashMap<(String, String), Translation>>>,
}

impl Translator {
    /// The translation of `text` into `target`, if asked for before.
    pub(crate) fn get(&self, text: &str, target: &str) -> Option<Translation> {
        let cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        cache.get(&(target.to_owned(), text.to_owned())).cloned()
    }

    /// Starts translating `text` into `target` on a thread of its own, unless it is done or
    /// under way; `done` is called when it is there (to repaint). A failed one is tried again.
    pub(crate) fn request(&self, text: &str, target: &str, done: impl Fn() + Send + 'static) {
        let key = (target.to_owned(), text.to_owned());
        {
            let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
            if matches!(cache.get(&key), Some(Translation::Pending | Translation::Done(_))) {
                return;
            }
            cache.insert(key.clone(), Translation::Pending);
        }
        let cache = Arc::clone(&self.cache);
        let _ = std::thread::Builder::new().name("translate".into()).spawn(move || {
            let result = match translate(&key.1, &key.0) {
                Ok(text) => Translation::Done(text),
                Err(error) => Translation::Failed(error),
            };
            cache.lock().unwrap_or_else(PoisonError::into_inner).insert(key, result);
            done();
        });
    }
}

/// The Google Translate code of a UI language (`ja`, `en-US`, `zh_TW`, ...).
pub(crate) fn target_of(ui_lang: &str) -> String {
    let lang = ui_lang.trim().replace('_', "-").to_ascii_lowercase();
    match lang.as_str() {
        // Google keeps the script apart for Chinese only.
        "zh-tw" | "zh-hk" | "zh-hant" => "zh-TW".to_owned(),
        "zh" | "zh-cn" | "zh-sg" | "zh-hans" => "zh-CN".to_owned(),
        _ => lang.split('-').next().filter(|l| !l.is_empty()).unwrap_or("en").to_owned(),
    }
}

/// `text` translated into `target`, the source language detected; lines stay lines. Long
/// texts go in chunks of whole lines.
fn translate(text: &str, target: &str) -> Result<String, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .user_agent(crate::APP_NAME)
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();
    let mut out = String::with_capacity(text.len());
    for chunk in chunks(text) {
        let body = agent
            .post(ENDPOINT)
            .query("client", "gtx")
            .query("sl", "auto")
            .query("tl", target)
            .query("dt", "t")
            .send_form([("q", chunk)])
            .map_err(|e| e.to_string())?
            .body_mut()
            .read_to_string()
            .map_err(|e| e.to_string())?;
        out.push_str(&parse_google(&body)?);
    }
    Ok(out)
}

/// `text` cut after lines into pieces of at most [`CHUNK_CHARS`] bytes where lines allow.
fn chunks(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut end = 0;
    for (at, _) in text.match_indices('\n').chain([(text.len(), "")]) {
        let line_end = at.saturating_add(1).min(text.len());
        if line_end.saturating_sub(start) > CHUNK_CHARS && end > start {
            out.push(&text[start..end]);
            start = end;
        }
        end = line_end;
    }
    if end > start {
        out.push(&text[start..end]);
    }
    out
}

/// Google's reply is `[[["translated", "source", ...], ...], ...]`: one entry per sentence.
fn parse_google(body: &str) -> Result<String, String> {
    let json: serde_json::Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
    let sentences = json[0].as_array().ok_or("unexpected translation reply")?;
    Ok(sentences.iter().filter_map(|s| s[0].as_str()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_sentences() {
        let reply =
            r#"[[["解像度を変更します。","Changes the resolution.",null],["\n60FPS","\n60FPS",null]],null,"en"]"#;
        assert_eq!(parse_google(reply).unwrap(), "解像度を変更します。\n60FPS");
        assert!(parse_google("{}").is_err());
    }

    #[test]
    fn ui_languages_become_google_codes() {
        assert_eq!(target_of("ja"), "ja");
        assert_eq!(target_of("en-US"), "en");
        assert_eq!(target_of("zh_TW"), "zh-TW");
        assert_eq!(target_of(""), "en");
    }

    #[test]
    fn long_texts_go_in_chunks_of_whole_lines() {
        let line = format!("{}\n", "a".repeat(1000));
        let text = line.repeat(7);
        let parts = chunks(&text);
        assert_eq!(parts.concat(), text);
        assert!(parts.len() == 4 && parts.iter().all(|p| p.len() <= CHUNK_CHARS && p.ends_with('\n')));
        assert_eq!(chunks("short"), ["short"]);
    }

    #[test]
    #[ignore = "uses the network"]
    fn translates() {
        println!("{:?}", translate("Changes the resolution.\nSecond line.", "ja"));
    }
}
