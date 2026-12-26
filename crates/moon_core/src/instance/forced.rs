//! MO2 keeps each executable's library selection in the active profile.
use super::Instance;
use std::collections::BTreeMap;

use crate::{error::Result, game::ForceLoad};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryRule {
    pub process: String,
    pub library: String,
    pub enabled: bool,
}

impl LibraryRule {
    fn matches(&self, other: &Self) -> bool {
        self.process.trim().eq_ignore_ascii_case(other.process.trim())
            && self.library.trim().replace('\\', "/").eq_ignore_ascii_case(&other.library.trim().replace('\\', "/"))
    }

    pub fn complete(&self) -> bool {
        !self.process.trim().is_empty() && !self.library.trim().is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForcedLibraries {
    pub enabled: bool,
    pub rules: Vec<LibraryRule>,
}

impl Default for ForcedLibraries {
    fn default() -> Self {
        Self { enabled: true, rules: Vec::new() }
    }
}

impl ForcedLibraries {
    /// Game entries come first. A stored match overrides only the checkbox.
    pub fn merged(&self, defaults: &[ForceLoad]) -> Self {
        let mut rules = Vec::new();
        for group in defaults {
            for library in &group.libraries {
                let mut rule = LibraryRule { process: group.process.clone(), library: library.clone(), enabled: true };
                if let Some(saved) = self.rules.iter().find(|r| r.matches(&rule)) {
                    rule.enabled = saved.enabled;
                }
                rules.push(rule);
            }
        }
        for rule in &self.rules {
            if rule.complete() && !rules.iter().any(|r| r.matches(rule)) {
                rules.push(rule.clone());
            }
        }
        Self { enabled: self.enabled, rules }
    }

    /// Whether the game definition lists `rule` itself: it can be switched off, not removed.
    pub fn is_default(rule: &LibraryRule, defaults: &[ForceLoad]) -> bool {
        defaults.iter().any(|group| {
            group.libraries.iter().any(|library| {
                rule.matches(&LibraryRule { process: group.process.clone(), library: library.clone(), enabled: true })
            })
        })
    }

    /// The part worth storing: what differs from the game definition, so that a later change of
    /// the definition still reaches the program. Half-filled rows are dropped.
    pub fn overrides(&self, defaults: &[ForceLoad]) -> Self {
        let keep = |r: &&LibraryRule| r.complete() && !(r.enabled && Self::is_default(r, defaults));
        Self { enabled: self.enabled, rules: self.rules.iter().filter(keep).cloned().collect() }
    }

    pub(crate) fn active(&self, defaults: &[ForceLoad]) -> Vec<ForceLoad> {
        if !self.enabled {
            return Vec::new();
        }
        self.merged(defaults)
            .rules
            .into_iter()
            .filter(|r| r.enabled && r.complete())
            .map(|r| ForceLoad { process: r.process.trim().into(), libraries: vec![r.library.trim().into()] })
            .collect()
    }
}

/// The libraries of one program, as edited.
#[derive(Debug, Clone)]
pub struct ProgramLibraries {
    /// The title of its entries in the [`ForcedByProfile`]; `None` for a new program.
    pub stored_title: Option<String>,
    pub title: String,
    pub libraries: ForcedLibraries,
}

/// The stored libraries of every profile, by profile name and program title.
#[derive(Debug, Clone, Default)]
pub struct ForcedByProfile(BTreeMap<String, BTreeMap<String, ForcedLibraries>>);

impl ForcedByProfile {
    /// What `profile` stores for the program `title`.
    pub fn get(&self, profile: &str, title: &str) -> ForcedLibraries {
        self.0.get(profile).and_then(|programs| programs.get(title)).cloned().unwrap_or_default()
    }
}

impl Instance {
    /// The libraries every profile has stored, to edit them (see [`Self::save_forced_libraries`]).
    ///
    /// # Errors
    /// Fails on a store error.
    pub fn forced_libraries(&self) -> Result<ForcedByProfile> {
        let all = self.all_profile_settings()?;
        Ok(ForcedByProfile(all.into_iter().map(|(name, settings)| (name, settings.forced_libraries)).collect()))
    }

    /// Store the libraries of every program in `profile`. The entries are keyed by title, so the
    /// other profiles follow the renames and drop the removed programs as well.
    ///
    /// `before`: what was stored when the edit began. Every save of one edit starts from it, not
    /// from the save before: so a program that was removed, or had the title of another one for a
    /// while, still gets its entries back.
    ///
    /// # Errors
    /// Fails on a store error.
    pub fn save_forced_libraries(
        &self,
        profile: &str,
        programs: &[ProgramLibraries],
        before: &ForcedByProfile,
    ) -> Result<()> {
        let defaults = &self.game.force_load;
        let mut all = self.all_profile_settings()?;
        if !all.iter().any(|(name, _)| name == profile) {
            all.push((profile.to_owned(), Default::default()));
        }
        for (name, mut settings) in all {
            let mut entries = BTreeMap::new();
            for program in programs {
                let libraries = if name == profile {
                    program.libraries.overrides(defaults)
                } else {
                    program.stored_title.as_ref().map(|t| before.get(&name, t)).unwrap_or_default()
                };
                if libraries != ForcedLibraries::default() {
                    entries.insert(program.title.clone(), libraries);
                }
            }
            if settings.forced_libraries != entries {
                settings.forced_libraries = entries;
                self.save_profile_settings(&name, &settings)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_can_be_switched_off_without_losing_custom_entries() {
        let game = [ForceLoad { process: "Game.exe".into(), libraries: vec!["bin/a.dll".into(), "b.dll".into()] }];
        let mut settings = ForcedLibraries {
            enabled: false,
            rules: vec![
                LibraryRule { process: "game.EXE".into(), library: r"BIN\A.dll".into(), enabled: false },
                LibraryRule { process: "Tool.exe".into(), library: " c.dll ".into(), enabled: true },
            ],
        };
        assert!(settings.active(&game).is_empty());
        settings.enabled = true;
        let active = settings.active(&game);
        assert_eq!(active.len(), 2);
        assert_eq!(active[0].libraries, ["b.dll"]);
        assert_eq!(active[1].libraries, ["c.dll"]);
    }

    #[test]
    fn only_differences_from_the_game_are_stored() {
        let game = [ForceLoad { process: "Game.exe".into(), libraries: vec!["a.dll".into(), "b.dll".into()] }];
        let mut edited = ForcedLibraries::default().merged(&game);
        assert_eq!(edited.overrides(&game), ForcedLibraries::default());
        edited.rules[1].enabled = false;
        edited.rules.push(LibraryRule { process: "Game.exe".into(), library: String::new(), enabled: true });
        let stored = edited.overrides(&game);
        assert_eq!(stored.rules, [LibraryRule { process: "Game.exe".into(), library: "b.dll".into(), enabled: false }]);
        assert_eq!(stored.merged(&game).rules, edited.rules[..2]);
    }

    #[test]
    fn a_rename_keeps_the_libraries_of_every_profile() {
        let tmp = tempfile::tempdir().unwrap();
        let home = crate::AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
        let config = crate::InstanceConfig::new("skyrimse", tmp.path().join("game"));
        let instance = Instance::create(&home, &crate::game::GameRegistry::default(), "I", config).unwrap();
        let custom = |library: &str| ForcedLibraries {
            enabled: true,
            rules: vec![LibraryRule { process: "g.exe".into(), library: library.into(), enabled: true }],
        };
        for (profile, library) in [("P", "p.dll"), ("Q", "q.dll")] {
            let forced = [("Game".to_owned(), custom(library)), ("Gone".to_owned(), custom("x.dll"))];
            let settings = super::super::ProfileSettings { forced_libraries: forced.into(), ..Default::default() };
            instance.save_profile_settings(profile, &settings).unwrap();
        }
        let before = instance.forced_libraries().unwrap();
        let program = |stored: &str, title: &str, library: &str| ProgramLibraries {
            stored_title: Some(stored.into()),
            title: title.into(),
            libraries: custom(library),
        };
        let renamed = program("Game", "Renamed", "new.dll");
        instance.save_forced_libraries("Q", std::slice::from_ref(&renamed), &before).unwrap();
        let stored = |profile: &str| instance.profile_settings(profile).unwrap().forced_libraries;
        assert_eq!(stored("P"), [("Renamed".to_owned(), custom("p.dll"))].into());
        assert_eq!(stored("Q"), [("Renamed".to_owned(), custom("new.dll"))].into());

        // The removed program comes back in the same edit, in every profile.
        instance.save_forced_libraries("Q", &[renamed, program("Gone", "Gone", "x.dll")], &before).unwrap();
        assert_eq!(stored("P").get("Gone"), Some(&custom("x.dll")));
    }
}
