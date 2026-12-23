//! Using MO2 instances as they are, in one click: from the wizard's first step and from the
//! welcome screen (where a user moving from MO2 starts).

use moon_i18n::{k, tf};
use std::path::Path;

use moon_core::{
    GameDef,
    mo2::{self, instances::FoundInstance},
};

use super::Next;
use crate::app::{Action, App};

/// Ask for a folder and find the MO2 instances it holds: a folder of instances (MO2's
/// `%LOCALAPPDATA%/ModOrganizer`) gives all of them, an instance or its data folder gives the
/// instance using it. `None` when the dialog is cancelled.
pub(in crate::ui) fn pick_mo2_folder() -> Option<Next> {
    let dir = rfd::FileDialog::new().set_title("MO2 instance or its data folder").pick_folder()?;
    let many = mo2::instances::instances_in(&dir);
    Some(match mo2::instances::find(&dir) {
        _ if !many.is_empty() => Next::Mo2All(many),
        Some(found) => Next::Mo2Open(found.dir, found.name),
        None => Next::Error(tf(k::new_game::NO_MO2_USES_HINT, &[("dir", &dir.display().to_string())])),
    })
}

impl App {
    /// Quick import: every MO2 setting kept (mods, downloads and overwrite read in place, no
    /// copy), profiles copied; an unknown game gets its guessed definition.
    fn use_mo2_instance(&mut self, dir: &Path, name: &str) -> Result<String, String> {
        if self.instances.iter().any(|i| i == name) {
            return Ok(name.to_owned());
        }
        let (game_name, mut config) = mo2::read_raw(dir).map_err(|e| e.to_string())?;
        let id = match self.games.by_mo2_name(&game_name) {
            Some(def) => def.id.clone(),
            None => {
                let def = GameDef::for_mo2(&game_name, &config.game_dir);
                let id = def.id.clone();
                self.games.save_user_game(&self.home, def).map_err(|e| e.to_string())?;
                id
            }
        };
        config.game = id;
        let instance = mo2::import_config(&self.home, &self.games, name, config).map_err(|e| e.to_string())?;
        self.instances = self.home.instance_names().unwrap_or_default();
        Ok(instance.name().to_owned())
    }

    /// Import (or find) one MO2 instance and open it.
    pub(in crate::ui) fn open_mo2(&mut self, dir: &Path, name: &str) -> Result<(), String> {
        let name = self.use_mo2_instance(dir, name)?;
        self.actions.push(Action::OpenInstance(name));
        Ok(())
    }

    /// Import every instance not imported yet; the failures are returned, one per line.
    pub(in crate::ui) fn mo2_all(&mut self, found: &[FoundInstance]) -> Result<(), String> {
        let mut failed = Vec::new();
        let mut added = 0usize;
        for f in found {
            let existed = self.instances.contains(&f.name);
            match self.use_mo2_instance(&f.dir, &f.name) {
                Ok(_) => added = added.saturating_add(usize::from(!existed)),
                Err(e) => failed.push(format!("{}: {e}", f.name)),
            }
        }
        self.info(tf(k::new_game::IMPORTED_MO2_INSTANCES, &[("n", &added.to_string())]));
        if failed.is_empty() { Ok(()) } else { Err(failed.join("\n")) }
    }

    /// Carry out an MO2 step asked outside the wizard. Returns the error to show.
    pub(in crate::ui) fn run_mo2(&mut self, next: Next) -> Option<String> {
        match next {
            Next::Mo2All(found) => self.mo2_all(&found).err(),
            Next::Mo2Open(dir, name) => self.open_mo2(&dir, &name).err(),
            Next::Error(e) => Some(e),
            _ => None,
        }
    }
}
