// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Shin Ryu Mod Manager (MIT, https://github.com/SRMM-Studio/ShinRyuModManager):
// - ShinRyuModManager/ModLoadOrder/Generator.cs (the MLO written before a run)
// - ShinRyuModManager/ModLoadOrder/Mods/Mod.cs (folders that need PAR repacking)
// - ShinRyuModManager/Program.cs (the Parless and ASI loader checks)

//! A run of a Parless game (see [`crate::parless`]).

use std::path::{Path, PathBuf};

use super::Session;
use crate::parless;

impl Session {
    /// The files written for a run of a Parless game (in the program's folder `dir`, put back
    /// after it): the MLO listing every overlaid file, and Parless's INI set to read it.
    pub(super) fn parless_files(&self, dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let files = self.overlay().slots().map(|slot| &*slot.rel).filter(|rel| parless::is_game_file(rel));
        let ini = std::fs::read_to_string(dir.join(parless::INI_FILE)).ok();
        vec![
            (dir.join(parless::MLO_FILE), parless::mlo(files)),
            (dir.join(parless::INI_FILE), parless::run_ini(ini.as_deref()).into_bytes()),
        ]
    }

    /// Why a Parless game cannot run with mods (Parless not installed), or `None`; also `None`
    /// for other games.
    pub fn parless_problem(&self) -> Option<String> {
        let dir = self.instance.parless_dir()?;
        let missing = parless::missing(&dir)?;
        Some(format!(
            "{missing} is not in {}: install Shin Ryu Mod Manager there once (it ships Parless, which loads the mods)",
            dir.display()
        ))
    }

    /// Folders of the overlay that Parless reads only from repacked PAR archives, which this
    /// manager does not make: their files do not apply. Empty for other games.
    pub fn parless_unpacked(&self) -> Vec<String> {
        if !self.instance.game.parless {
            return Vec::new();
        }
        let mut dirs: Vec<String> =
            self.overlay().slots().filter_map(|slot| parless::needs_repack(&slot.rel).map(str::to_owned)).collect();
        dirs.sort_unstable();
        dirs.dedup();
        dirs
    }
}
