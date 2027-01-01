// SPDX-License-Identifier: GPL-3.0-or-later

//! Machine translation of mod descriptions and installers into the UI's language, by
//! Google Translate's public endpoint (no key). Only the text is sent; results are kept for
//! the session.

use std::collections::hash_map::Entry;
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

    /// The translation of `text`, asked for if nobody did; the UI repaints when it is there.
    pub(crate) fn lookup(&self, text: &str, target: &str, ctx: &egui::Context) -> Translation {
        self.get(text, target).unwrap_or_else(|| {
            let ctx = ctx.clone();
            self.request(text, target, move || ctx.request_repaint());
            Translation::Pending
        })
    }

    /// Lets failed translations be asked for again.
    pub(crate) fn forget_failures(&self) {
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        cache.retain(|_, translation| !matches!(translation, Translation::Failed(_)));
    }

    /// Asks for many short texts, such as the labels of a page, with one request: one for
    /// each could make Google refuse them. Those asked for before are left out.
    pub(crate) fn request_labels<'a>(
        &self,
        labels: impl IntoIterator<Item = &'a str>,
        target: &str,
        ctx: &egui::Context,
    ) {
        let mut missing = Vec::new();
        {
            let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
            for label in labels.into_iter().filter(|l| !l.trim().is_empty()) {
                if let Entry::Vacant(entry) = cache.entry((target.to_owned(), label.to_owned())) {
                    entry.insert(Translation::Pending);
                    missing.push(label.to_owned());
                }
            }
        }
        if missing.is_empty() {
            return;
        }
        let (cache, target, ctx) = (Arc::clone(&self.cache), target.to_owned(), ctx.clone());
        let _ = std::thread::Builder::new().name("translate".into()).spawn(move || {
            let results = translate_labels(&missing, |text| translate(text, &target));
            let mut cache = cache.lock().unwrap_or_else(PoisonError::into_inner);
            cache.extend(missing.into_iter().map(|label| (target.clone(), label)).zip(results));
            drop(cache);
            ctx.request_repaint();
        });
    }
}

/// One translation per label: all of them as the lines of one text, or one by one when the
/// lines do not come back as they were.
fn translate_labels(labels: &[String], translate: impl Fn(&str) -> Result<String, String>) -> Vec<Translation> {
    let lines: Vec<String> = labels.iter().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    let text = match translate(&lines.join("\n")) {
        Ok(text) => text,
        Err(error) => return vec![Translation::Failed(error); labels.len()],
    };
    let translated: Vec<&str> = text.trim_end().split('\n').map(str::trim).collect();
    if translated.len() == lines.len() && translated.iter().all(|line| !line.is_empty()) {
        return translated.into_iter().map(|line| Translation::Done(line.to_owned())).collect();
    }
    lines.iter().map(|line| translate(line).map_or_else(Translation::Failed, Translation::Done)).collect()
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
    fn labels_go_as_one_text() {
        let labels = ["High\n quality".to_owned(), "Low".to_owned()];
        let calls = std::cell::Cell::new(0);
        let results = translate_labels(&labels, |text| {
            calls.set(calls.get() + 1);
            assert_eq!(text, "High quality\nLow");
            Ok("高画質\n低\n".into())
        });
        assert_eq!(results, [Translation::Done("高画質".into()), Translation::Done("低".into())]);
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn labels_whose_lines_got_lost_go_one_by_one() {
        let labels = ["A".to_owned(), "B".to_owned()];
        let results = translate_labels(&labels, |text| Ok(text.replace('\n', " ").to_lowercase()));
        assert_eq!(results, [Translation::Done("a".into()), Translation::Done("b".into())]);
        let failed = translate_labels(&labels, |_| Err("offline".into()));
        assert_eq!(failed, vec![Translation::Failed("offline".into()); 2]);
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
        let labels = ["Main Files", "Choose one", "2K Textures", "None", "ENB Patch"].map(str::to_owned);
        println!("{:?}", translate_labels(&labels, |text| translate(text, "ja")));
    }
}
