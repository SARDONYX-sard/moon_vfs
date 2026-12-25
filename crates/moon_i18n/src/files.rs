//! Translation files: finding a language, and reading it again when its file changes.

use std::{
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex, PoisonError},
    time::{Duration, Instant, SystemTime},
};

use crate::{BUILT_IN, Catalog, set, set_texts};

/// How often the file in use is checked for changes: a `stat` a second is free, and an edit
/// shows about as fast as one can switch windows.
const CHECK_EVERY: Duration = Duration::from_secs(1);

/// The file the current language came from, to see it change.
struct Watched {
    path: PathBuf,
    modified: Option<SystemTime>,
    checked: Instant,
}

static WATCHED: Mutex<Option<Watched>> = Mutex::new(None);

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Load the language `lang` (a file stem such as `ja` or `pt-BR`), falling back to its base
/// language (`pt`) and then English. Each name is looked for in `dirs` in order, then among
/// the built-in ones; `en` is English.
///
/// # Errors
/// When a file exists but cannot be read or parsed; English stays in use.
pub fn load(dirs: &[PathBuf], lang: &str) -> Result<(), String> {
    let mut watched = WATCHED.lock().unwrap_or_else(PoisonError::into_inner);
    *watched = None;
    let base = lang.split(['-', '_']).next().unwrap_or(lang);
    for name in [lang, base] {
        if name.eq_ignore_ascii_case("en") {
            break;
        }
        let file = format!("{name}.json");
        if let Some(path) = dirs.iter().map(|d| d.join(&file)).find(|p| p.is_file()) {
            let stamp = modified(&path);
            *watched = Some(Watched { path: path.clone(), modified: stamp, checked: Instant::now() });
            return read(&path);
        }
        // Built in (generated from `locales/`), so a single executable has them; a file of the
        // same name in a locales directory replaces one.
        if let Some(&(_, texts)) = BUILT_IN.iter().find(|(l, _)| l.eq_ignore_ascii_case(name)) {
            set_texts(Some(texts));
            return Ok(());
        }
    }
    set(None);
    Ok(())
}

fn read(path: &Path) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let catalog = Catalog::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    set(Some(catalog));
    Ok(())
}

/// Read the current language's file again if it changed since it was read. Cheap enough for
/// every frame: it looks at the file at most once a second.
///
/// Returns `None` when nothing was read, else whether the new file parsed (a half-saved file
/// keeps the previous texts).
pub fn reload_if_changed() -> Option<Result<(), String>> {
    let mut watched = WATCHED.lock().unwrap_or_else(PoisonError::into_inner);
    let w = watched.as_mut()?;
    if w.checked.elapsed() < CHECK_EVERY {
        return None;
    }
    w.checked = Instant::now();
    let stamp = modified(&w.path);
    if stamp == w.modified {
        return None;
    }
    w.modified = stamp;
    Some(read(&w.path))
}

/// Whether a file is watched: the caller then draws a frame now and then to show a change.
pub fn watching() -> bool {
    WATCHED.lock().unwrap_or_else(PoisonError::into_inner).is_some()
}

/// The language of the system, as `ll` or `ll-CC` (for the "system" setting). Asked for once:
/// the GUI needs it every frame.
pub fn system_language() -> String {
    static LANGUAGE: LazyLock<String> = LazyLock::new(|| sys_locale::get_locale().unwrap_or_else(|| "en".into()));
    LANGUAGE.clone()
}

/// The languages available: built in and in `dirs` (file stems), English first.
pub fn languages(dirs: &[PathBuf]) -> Vec<String> {
    let mut found: Vec<String> = dirs
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flatten()
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let path = e.path();
            (path.extension()? == "json").then(|| path.file_stem()?.to_str().map(str::to_owned))?
        })
        .filter(|l| l != "en")
        .collect();
    found.extend(BUILT_IN.iter().map(|(l, _)| (*l).to_owned()));
    found.sort();
    found.dedup();
    found.insert(0, "en".into());
    found
}

/// The locales of the source tree in a debug build: editing them shows in a running build.
pub const DEV_DIR: Option<&str> =
    if cfg!(debug_assertions) { Some(concat!(env!("CARGO_MANIFEST_DIR"), "/locales")) } else { None };

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{k, t};

    #[test]
    fn an_edited_file_is_read_again() {
        let _turn = crate::TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("xx.json");
        std::fs::write(&path, r#"{ "menu": { "file": { "title": "A" } } }"#).unwrap();
        load(&[dir.path().to_path_buf()], "xx").unwrap();
        assert_eq!(t(k::menu::file::TITLE), "A");
        std::fs::write(&path, r#"{ "menu": { "file": { "title": "B" } } }"#).unwrap();
        // Make the change visible regardless of the file system's time resolution.
        let later = SystemTime::now() + Duration::from_secs(5);
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(later).unwrap();
        if let Some(w) = WATCHED.lock().unwrap().as_mut() {
            w.checked -= CHECK_EVERY;
        }
        assert_eq!(reload_if_changed(), Some(Ok(())));
        assert_eq!(t(k::menu::file::TITLE), "B");
        load(&[], "en").unwrap();
    }
}
