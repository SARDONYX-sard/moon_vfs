//! Per-profile options beside the mod list (MO2's `settings.ini` of a profile and its small
//! files), one row per profile in the store.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::Instance;
use crate::error::{IoAt as _, Result};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileSettings {
    /// Saves live in the profile folder (MO2's "local savegames").
    pub local_saves: bool,
    /// Game INIs live in the profile folder (MO2's "local game settings").
    pub local_inis: bool,
    /// MO2's automatic archive invalidation.
    pub archive_invalidation: bool,
    /// Names of the folded separators, kept between sessions.
    pub collapsed: Vec<String>,
    /// Plugins locked to a load order index (MO2's `lockedorder.txt`).
    pub locked_plugins: Vec<(String, u32)>,
    /// Archive order (MO2's `archives.txt`).
    pub archives: Vec<String>,
    /// The mod order follows profile `order_from`; the checks stay this profile's own.
    pub sync_order: bool,
    /// The profile whose mod order this one follows while `sync_order` is on. Kept when the
    /// switch goes off, so switching it back on needs no new choice.
    pub order_from: Option<String>,
    /// Libraries loaded into each program once hooked, by the program's title.
    pub forced_libraries: std::collections::BTreeMap<String, super::ForcedLibraries>,
}

impl ProfileSettings {
    /// The profile this one takes its mod order from, when following is on.
    pub fn follows(&self) -> Option<&str> {
        self.order_from.as_deref().filter(|_| self.sync_order)
    }
}

/// The game INIs in `dir` (not MO2's own files of a profile folder); none when it is missing.
fn game_inis_in(dir: &Path) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().filter_map(|e| e.ok()).map(|e| e.path()).filter(|path| {
        let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        name.ends_with(".ini") && !matches!(name.as_str(), "settings.ini" | "initweaks.ini") && path.is_file()
    })
}

/// Copy the game INIs of `from` to the profile folder `to`, unless it has some: those may be
/// edited by hand.
fn seed_inis(from: &Path, to: &Path) -> Result<()> {
    if game_inis_in(to).next().is_some() {
        return Ok(());
    }
    for path in game_inis_in(from) {
        std::fs::create_dir_all(to).at(to)?;
        let Some(name) = path.file_name() else { continue };
        let target = to.join(name);
        std::fs::copy(&path, &target).at(&target)?;
    }
    Ok(())
}

pub(super) fn ns(instance: &str) -> String {
    format!("profile_settings/{instance}")
}

impl Instance {
    /// The settings of a profile; defaults when it has none.
    ///
    /// # Errors
    /// Fails on a store error.
    pub fn profile_settings(&self, profile: &str) -> Result<ProfileSettings> {
        Ok(self.store().get(&ns(self.name()), profile)?.unwrap_or_default())
    }

    /// Store new options of a profile and prepare its folder as MO2 does: switching on
    /// profile INIs copies the game's current INIs into the profile (when it has none), and
    /// profile saves create `<profile>/saves`.
    ///
    /// # Errors
    /// Fails when a file cannot be copied or the store written.
    pub fn apply_profile_settings(&self, profile: &str, settings: &ProfileSettings) -> Result<()> {
        let before = self.profile_settings(profile)?;
        let dir = self.profiles_dir().join(profile);
        if settings.local_inis
            && !before.local_inis
            && let Some(docs) = self.game_documents_dir()
        {
            seed_inis(&docs, &dir)?;
        }
        if settings.local_saves {
            let saves = dir.join("saves");
            std::fs::create_dir_all(&saves).at(&saves)?;
        }
        self.save_profile_settings(profile, settings)
    }

    /// Give a profile with its own INIs the game's current ones when its folder has none (made
    /// before copies took the INIs along, or the folder was deleted). Without them the game
    /// silently reads the documents folder's, and there is nothing to edit.
    ///
    /// # Errors
    /// Fails when a file cannot be copied or on a store error.
    pub(crate) fn restore_local_inis(&self, profile: &str) -> Result<()> {
        if self.profile_settings(profile)?.local_inis
            && let Some(docs) = self.game_documents_dir()
        {
            seed_inis(&docs, &self.profiles_dir().join(profile))?;
        }
        Ok(())
    }

    /// # Errors
    /// Fails on a store error.
    pub fn save_profile_settings(&self, profile: &str, settings: &ProfileSettings) -> Result<()> {
        Ok(self.store().put(&ns(self.name()), profile, settings)?)
    }

    /// Forget a profile's settings, so a new profile of the same name starts from defaults.
    pub(crate) fn remove_profile_settings(&self, profile: &str) -> Result<()> {
        self.store().remove(&ns(self.name()), profile)?;
        Ok(())
    }

    /// The settings of every profile that has a row (profiles without one follow nothing).
    ///
    /// # Errors
    /// Fails on a store error.
    pub fn all_profile_settings(&self) -> Result<Vec<(String, ProfileSettings)>> {
        let ns = ns(self.name());
        let store = self.store();
        let mut all = Vec::new();
        for key in store.keys(&ns)? {
            if let Some(settings) = store.get(&ns, &key)? {
                all.push((key, settings));
            }
        }
        Ok(all)
    }

    /// Point the profiles that follow `from` at `to` (a rename), or at nothing (a delete):
    /// a follower of a profile that no longer exists would fail at every spread.
    pub(crate) fn retarget_order_from(&self, from: &str, to: Option<&str>) -> Result<()> {
        for (name, mut settings) in self.all_profile_settings()? {
            if settings.order_from.as_deref() == Some(from) {
                settings.order_from = to.map(str::to_owned);
                if to.is_none() {
                    settings.sync_order = false;
                }
                self.save_profile_settings(&name, &settings)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::{AppHome, GameRegistry, ModList, Session, instance::InstanceConfig};

    /// An instance whose game documents are in the temporary folder.
    fn setup() -> (tempfile::TempDir, Instance) {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
        let config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
        let mut instance = Instance::create(&home, &GameRegistry::default(), "I", config).unwrap();
        instance.game.documents_dir = "%GAME_PATH%/docs".into();
        let docs = instance.game_documents_dir().unwrap();
        fs::create_dir_all(&docs).unwrap();
        fs::write(docs.join("SkyrimPrefs.ini"), "docs").unwrap();
        (tmp, instance)
    }

    fn local() -> ProfileSettings {
        ProfileSettings { local_inis: true, ..Default::default() }
    }

    #[test]
    fn opening_a_profile_restores_missing_inis_and_keeps_the_ones_it_has() {
        let (_tmp, instance) = setup();
        instance.create_profile("P", ModList::new()).unwrap();
        instance.save_profile_settings("P", &local()).unwrap();
        let ini = instance.profiles_dir().join("P/SkyrimPrefs.ini");

        let session = Session::open(instance.clone(), "P").unwrap();
        assert_eq!(session.game_inis(), std::slice::from_ref(&ini));
        assert_eq!(fs::read_to_string(&ini).unwrap(), "docs");

        fs::write(&ini, "mine").unwrap();
        Session::open(instance, "P").unwrap();
        assert_eq!(fs::read_to_string(&ini).unwrap(), "mine");
    }
}
