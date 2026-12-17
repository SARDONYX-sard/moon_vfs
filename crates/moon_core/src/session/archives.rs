//! Bethesda archives (`.bsa`, `.ba2`) the game would see: MO2's Archives tab.
//!
//! The engine loads an archive with a plugin of the same name: `Mod.esp` loads `Mod.bsa`,
//! `Mod - Textures.bsa` and (Fallout 4) `Mod - Main.ba2`. Archives the game's INI lists are
//! loaded too; those are the game's own, which match its master files' names anyway.

use crate::{ModId, Session};

/// One archive at the root of the virtual data directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Archive {
    pub name: String,
    /// Physical path of the winning archive, including overwrite files.
    pub path: std::path::PathBuf,
    /// The mod that provides it; `None`: the game's data directory or the overwrite.
    pub origin: Option<ModId>,
    /// The enabled plugin that loads it, if any.
    pub plugin: Option<String>,
}

fn is_archive(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".bsa") || lower.ends_with(".ba2")
}

pub(super) fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(base, _)| base)
}

/// Prefer an exact match, then the longest matching plugin name before a suffix.
pub(super) fn candidates(archive: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(stem(archive)), |name| name.rsplit_once(" - ").map(|(base, _)| base))
}

/// The plugin among `plugins` (enabled ones, any case) that loads `archive`.
fn loader<'a>(archive: &str, plugins: &'a [String]) -> Option<&'a String> {
    candidates(&archive.to_lowercase())
        .find_map(|base| plugins.iter().find(|plugin| stem(plugin).to_lowercase() == base))
}

impl Session {
    /// The archives at the root of the data directory: the game's own, then the mods' (the
    /// winning copy of each name), by name.
    pub fn archives(&self) -> Vec<Archive> {
        let enabled: Vec<String> =
            self.plugins().plugins().iter().filter(|p| p.enabled).map(|p| p.name.clone()).collect();
        let mut found: Vec<Archive> = Vec::new();
        let game = std::fs::read_dir(self.instance.target_dir()).into_iter().flatten().filter_map(|e| e.ok());
        for entry in game.filter(|e| e.file_type().is_ok_and(|t| t.is_file())) {
            let Ok(name) = entry.file_name().into_string() else { continue };
            if is_archive(&name) {
                found.push(Archive {
                    plugin: loader(&name, &enabled).cloned(),
                    name,
                    origin: None,
                    path: entry.path(),
                });
            }
        }
        // Archives at the data folder's root only (a mod in a folder of its own has none).
        for slot in self.overlay().slots().filter(|s| s.dir.is_none()) {
            if slot.rel.contains(['/', '\\']) || !is_archive(&slot.rel) {
                continue;
            }
            let origin = self.mod_of_layer(slot.winner);
            // A mod's copy hides the game's of the same name.
            found.retain(|a| !a.name.eq_ignore_ascii_case(&slot.rel));
            let dir = origin
                .and_then(|id| self.mods().get(id))
                .map_or_else(|| self.instance.overwrite_dir(), |entry| self.mod_dir(&entry.dir_name()));
            found.push(Archive {
                name: slot.rel.to_string(),
                origin,
                plugin: loader(&slot.rel, &enabled).cloned(),
                path: dir.join(&*slot.rel),
            });
        }
        found.sort_by_cached_key(|a| a.name.to_lowercase());
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugins_load_archives_of_their_name() {
        let plugins = ["Skyrim.esm".to_owned(), "Cool Mod.esp".to_owned(), "Fallout4.esm".to_owned()];
        assert_eq!(loader("Skyrim - Textures0.bsa", &plugins).map(String::as_str), Some("Skyrim.esm"));
        assert_eq!(loader("cool mod.BSA", &plugins).map(String::as_str), Some("Cool Mod.esp"));
        assert_eq!(loader("Cool Mod - Textures.bsa", &plugins).map(String::as_str), Some("Cool Mod.esp"));
        assert_eq!(loader("Fallout4 - Main.ba2", &plugins).map(String::as_str), Some("Fallout4.esm"));
        assert_eq!(loader("Cool Modding.bsa", &plugins), None);
        assert_eq!(loader("Other.bsa", &plugins), None);
        let overlapping = ["Cool.esp".to_owned(), "Cool - Patch.esp".to_owned()];
        assert_eq!(loader("Cool - Patch - Main.ba2", &overlapping), Some(&overlapping[1]));
        assert!(is_archive("a.BA2") && !is_archive("a.esp"));
    }
}
