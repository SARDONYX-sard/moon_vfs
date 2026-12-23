//! Files for the game folder rather than the data folder: a mod's `%GAME_DIR%/` folder.
//!
//! A game whose mods go to a data folder (`<game>/Data` for Bethesda games) still needs some
//! files beside its executable: ENB's `d3d11.dll` and `enbseries.ini`, the SKSE loader and
//! its DLL. A mod keeps them in a folder named like the instance placeholder for the game
//! folder, `%GAME_DIR%/` (MO2 Root Builder's `Root/`, with a name no game uses for a folder
//! of its own), and they are not part of the data overlay. A run makes them real files in the game folder: the
//! Windows loader reads a game's DLLs before any hook exists, and a program must exist to
//! start (see `moon_deploy::root`).

use std::path::Path;

use moon_overlay::{MountPlan, PlannedFile, scan_dir};
use rustc_hash::FxHashMap;

use super::Session;

/// The name of a mod's folder for the game folder: the instance placeholder for it.
pub const DIR_NAME: &str = crate::instance::config::GAME_DIR;

/// [`DIR_NAME`] folded, as index keys are (names are matched in any case).
pub const DIR: &str = "%game_dir%";

impl Session {
    /// Whether mods' `%GAME_DIR%/` folders go to the game folder: only when the data folder is
    /// another folder than the game folder (there, the folder would be data like any).
    pub(super) fn splits_root(&self) -> bool {
        if self.instance.game.parless {
            return false;
        }
        let (game, target) = (&self.instance.config.game_dir, self.instance.target_dir());
        !same_dir(game, &target)
    }

    /// The `%GAME_DIR%/` files of the active mods, for the game folder: by priority (a later mod
    /// wins), then those the game left in `plan`'s overwrite folder (`<overwrite>/%GAME_DIR%`).
    /// Paths are relative to the game folder.
    pub fn root_files(&self, plan: &MountPlan) -> Vec<PlannedFile> {
        if !self.splits_root() {
            return Vec::new();
        }
        let mods_dir = self.instance.mods_dir();
        let mut winners: FxHashMap<String, PlannedFile> = FxHashMap::default();
        let mut add = |key: &str, rel: &str, dir: &Path| {
            // The folded name is as long as the name (ASCII): the rest is the path in the game folder.
            let (Some(key), Some(inner)) =
                (key.get(DIR.len().saturating_add(1)..), rel.get(DIR.len().saturating_add(1)..))
            else {
                return;
            };
            let source = dir.join(&rel[..DIR.len()]).join(inner);
            winners.insert(key.to_owned(), PlannedFile { rel: inner.to_owned(), source });
        };
        for entry in self.profile.mods.active_layers() {
            let dir = mods_dir.join(&*entry.name);
            for file in self.roots.get(&entry.id).into_iter().flatten() {
                add(&file.key, &file.rel, &dir);
            }
        }
        if let Some(overwrite) = &plan.overwrite {
            let mut files = scan_dir(overwrite).unwrap_or_default();
            for file in files.split_off_dir(DIR) {
                add(&file.key, &file.rel, overwrite);
            }
        }
        let mut files: Vec<PlannedFile> = winners.into_values().collect();
        files.sort_unstable_by(|a, b| a.rel.cmp(&b.rel));
        files
    }

    /// `path` as the game sees it: a file in a mod's `%GAME_DIR%/` folder (a program picked there,
    /// the SKSE loader) is in the game folder during a run, and must be started from there
    /// (it looks for the game beside itself). Other paths are returned as they are.
    pub fn in_game_folder(&self, path: &Path) -> std::path::PathBuf {
        if !self.splits_root() {
            return path.to_path_buf();
        }
        let below = |dir: &Path| path.strip_prefix(dir).ok().map(Path::to_path_buf);
        let rest = below(&self.instance.mods_dir())
            .and_then(|rest| rest.iter().skip(1).collect::<std::path::PathBuf>().into())
            .or_else(|| below(&self.instance.overwrite_dir()));
        let Some(rest) = rest else { return path.to_path_buf() };
        let mut parts = rest.iter();
        match parts.next() {
            Some(first) if first.to_string_lossy().eq_ignore_ascii_case(DIR) => {
                self.instance.config.game_dir.join(parts.collect::<std::path::PathBuf>())
            }
            _ => path.to_path_buf(),
        }
    }

    /// Where the game's new and changed `%GAME_DIR%/` files are kept after a run.
    pub fn root_save_dir(plan: &MountPlan) -> Option<std::path::PathBuf> {
        plan.overwrite.as_ref().map(|o| o.join(DIR_NAME))
    }
}

/// Whether two paths name the same folder (case and separators aside on Windows).
fn same_dir(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        let s = p.to_string_lossy().replace('\\', "/");
        let s = s.trim_end_matches('/');
        if cfg!(windows) { s.to_lowercase() } else { s.to_owned() }
    };
    norm(a) == norm(b)
}
