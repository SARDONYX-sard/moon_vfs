//! Per-profile options beside the mod list (MO2's `settings.ini` of a profile and its small
//! files), one row per profile in the store.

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

/// Whether the profile folder already has game INIs (not MO2's own `settings.ini`).
fn has_game_inis(dir: &std::path::Path) -> bool {
    std::fs::read_dir(dir).into_iter().flatten().filter_map(|e| e.ok()).any(|e| {
        let name = e.file_name().to_string_lossy().to_lowercase();
        name.ends_with(".ini") && !matches!(name.as_str(), "settings.ini" | "initweaks.ini")
    })
}

fn ns(instance: &str) -> String {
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
            && !has_game_inis(&dir)
            && let Some(docs) = self.game_documents_dir()
        {
            std::fs::create_dir_all(&dir).at(&dir)?;
            for entry in std::fs::read_dir(&docs).into_iter().flatten().filter_map(|e| e.ok()) {
                let path = entry.path();
                if path.is_file() && path.extension().is_some_and(|x| x.eq_ignore_ascii_case("ini")) {
                    let to = dir.join(entry.file_name());
                    std::fs::copy(&path, &to).at(&to)?;
                }
            }
        }
        if settings.local_saves {
            let saves = dir.join("saves");
            std::fs::create_dir_all(&saves).at(&saves)?;
        }
        self.save_profile_settings(profile, settings)
    }

    /// # Errors
    /// Fails on a store error.
    pub fn save_profile_settings(&self, profile: &str, settings: &ProfileSettings) -> Result<()> {
        Ok(self.store().put(&ns(self.name()), profile, settings)?)
    }

    /// Give profile `to` the settings of `from` (a copied or renamed profile): the row is
    /// keyed by name, so without this a renamed profile would lose its options, sync included.
    pub(crate) fn copy_profile_settings(&self, from: &str, to: &str) -> Result<()> {
        match self.store().get::<ProfileSettings>(&ns(self.name()), from)? {
            Some(settings) => self.save_profile_settings(to, &settings),
            None => self.remove_profile_settings(to),
        }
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
