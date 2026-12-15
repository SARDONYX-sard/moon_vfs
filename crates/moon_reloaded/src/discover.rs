// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Reloaded-II (GPL-3.0, https://github.com/Reloaded-Project/Reloaded-II):
// - source/Reloaded.Mod.Loader.IO/Config/ModConfig.cs (`GetAllMods`: configs at least one
//   folder down, at any depth, not looking inside a mod)
// - source/Reloaded.Mod.Loader.IO/ConfigReader.cs (`ReadConfigurations`)

//! Finding mods the way the loader does.
//!
//! The loader reads every `ModConfig.json` below its `Mods` folder, at least one folder down
//! and at any depth, but not inside a folder already found to be a mod: a mod's own folders
//! (a bundled copy of another mod, say) are its files, not mods.

use std::path::{Path, PathBuf};

use rustc_hash::FxHashSet;

use crate::mod_config::{FILE_NAME, is_config_key};

/// The `ModConfig.json` keys of `keys` (folded, `/` separated paths relative to the `Mods`
/// folder) that the loader reads: one folder down or deeper, not inside another mod.
/// Borrowed from `keys`, in their order.
pub fn mod_configs<'k>(keys: impl IntoIterator<Item = &'k str>) -> Vec<&'k str> {
    outermost(keys.into_iter().filter(|k| is_config_key(k) && k.contains('/')).collect())
}

/// [`mod_configs`] of the keys of one folder shown in the `Mods` folder (a mod of the
/// manager, keys relative to its own folder): its root counts, it is one folder down.
pub fn mod_configs_in<'k>(keys: impl IntoIterator<Item = &'k str>) -> Vec<&'k str> {
    outermost(keys.into_iter().filter(|k| is_config_key(k)).collect())
}

/// The configs of `configs` that are not inside the folder of another one.
fn outermost(configs: Vec<&str>) -> Vec<&str> {
    let dirs: FxHashSet<&str> = configs.iter().map(|k| parent(k)).collect();
    configs.into_iter().filter(|k| !ancestors(parent(k)).any(|a| dirs.contains(a))).collect()
}

/// Every `ModConfig.json` below the folder `mods_dir` that the loader reads (see
/// [`mod_configs`]). Unreadable folders are skipped.
pub fn scan_dir(mods_dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack: Vec<PathBuf> = Vec::new();
    push_dirs(mods_dir, &mut stack);
    while let Some(dir) = stack.pop() {
        let config = dir.join(FILE_NAME);
        if config.is_file() {
            found.push(config);
        } else {
            push_dirs(&dir, &mut stack);
        }
    }
    found.sort_unstable();
    found
}

fn push_dirs(dir: &Path, stack: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    stack.extend(entries.filter_map(Result::ok).filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()));
}

/// The folder part of a key (`a/b` of `a/b/modconfig.json`).
fn parent(key: &str) -> &str {
    key.rfind('/').map_or("", |at| &key[..at])
}

/// The folders above `dir`, nearest first (`a/b` of `a/b/c`, then `a`, then the root `""`).
fn ancestors(dir: &str) -> impl Iterator<Item = &str> {
    let root = (!dir.is_empty()).then_some("");
    dir.rmatch_indices('/').map(move |(at, _)| &dir[..at]).chain(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_one_folder_down_and_not_inside_a_mod() {
        let keys = [
            "modconfig.json",          // the Mods folder itself: not a mod
            "a/b/modconfig.json",      // inside mod `a`
            "a/modconfig.json",        // mod `a`
            "pack/one/modconfig.json", // a folder of mods
            "pack/two/modconfig.json",
            "c/readme.txt",
        ];
        assert_eq!(mod_configs(keys), ["a/modconfig.json", "pack/one/modconfig.json", "pack/two/modconfig.json"]);
    }

    #[test]
    fn keys_of_a_mod_shown_in_its_own_folder() {
        assert_eq!(mod_configs_in(["modconfig.json", "inner/modconfig.json", "a.dll"]), ["modconfig.json"]);
        assert_eq!(mod_configs_in(["one/modconfig.json", "two/modconfig.json"]).len(), 2);
    }

    #[test]
    fn scans_a_mods_folder() {
        let tmp = tempfile::tempdir().unwrap();
        for rel in ["ModConfig.json", "a/ModConfig.json", "a/inner/ModConfig.json", "g/x/ModConfig.json", "e/f.txt"] {
            let path = tmp.path().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "{}").unwrap();
        }
        let found = scan_dir(tmp.path());
        assert_eq!(found, [tmp.path().join("a/ModConfig.json"), tmp.path().join("g/x/ModConfig.json")]);
    }
}
