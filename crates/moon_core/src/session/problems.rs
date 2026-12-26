//! What is wrong with the open profile and would make the game fail: plugins that need a master
//! that is not loaded (Bethesda games then crash at their start, without a word on the reason).

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::{
    ModId, Session,
    plugins::{Plugin, PluginFile, lower},
};

/// Why a master of a plugin is not loaded before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MasterState {
    /// Neither the game nor any installed mod has the file.
    NotInstalled,
    /// This mod has it, and is switched off.
    ModOff(ModId),
    /// The file is there, its plugin is not enabled.
    PluginOff,
    /// Enabled, below the plugin that needs it.
    LoadedLater,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// `plugin` is enabled, its master `master` is not loaded before it.
    Master { plugin: Arc<PluginFile>, master: String, state: MasterState },
    /// The profile has this plugin enabled, and no installed mod has its file any more (its mod
    /// was removed or changed). The game starts, without the plugin. A plugin whose mod is only
    /// switched off is no problem: it comes back with its mod.
    PluginGone { name: String },
}

impl Problem {
    /// Whether the game cannot start with it.
    pub const fn is_error(&self) -> bool {
        matches!(self, Self::Master { .. })
    }
}

impl Session {
    /// The problems of the open profile, the ones that stop the game first.
    ///
    /// Reads nothing from the disk, but looks at every plugin: call it when a list changed.
    pub fn problems(&self) -> Vec<Problem> {
        let list = self.plugins();
        let missing = list.missing_masters();
        let gone = self.remembered_only();
        if gone.is_empty() && missing.iter().all(Vec::is_empty) {
            return Vec::new();
        }

        let present: FxHashMap<&str, &Plugin> = list.plugins().iter().map(|p| (p.key.as_str(), p)).collect();
        let off = self.plugins_of_mods_off();
        let mut key = String::new();
        let mut problems = Vec::new();
        for (plugin, masters) in list.plugins().iter().zip(&missing) {
            for &master in masters {
                let name = lower(master, &mut key);
                let state = match (present.get(name), off.get(name)) {
                    (Some(p), _) if p.enabled => MasterState::LoadedLater,
                    (Some(_), _) => MasterState::PluginOff,
                    (None, Some(&id)) => MasterState::ModOff(id),
                    (None, None) => MasterState::NotInstalled,
                };
                problems.push(Problem::Master { plugin: Arc::clone(&plugin.file), master: master.to_owned(), state });
            }
        }

        let gone = gone.into_iter().filter(|name| !off.contains_key(lower(name, &mut key)));
        problems.extend(gone.map(|name| Problem::PluginGone { name: name.to_owned() }));
        problems
    }

    /// Enabled plugins the profile remembers that no active mod provides, in load order.
    fn remembered_only(&self) -> Vec<&str> {
        let present: FxHashSet<&str> = self.plugins().plugins().iter().map(|p| p.key.as_str()).collect();
        let mut key = String::new();
        let order = &self.plugin_state.order.0;
        order
            .iter()
            .filter(|(name, enabled)| *enabled && !present.contains(lower(name, &mut key)))
            .map(|(name, _)| name.as_str())
            .collect()
    }

    /// The plugins in mods that are switched off, by lowercase name; of several mods with the
    /// same plugin the one that wins in the list, as if all were on.
    fn plugins_of_mods_off(&self) -> FxHashMap<String, ModId> {
        let mods = self.mods().entries().iter().filter(|e| !e.enabled);
        mods.filter_map(|e| Some((e.id, self.plugin_state.by_mod.get(&e.id)?)))
            .flat_map(|(id, files)| files.plugins.iter().map(move |name| (name.to_lowercase(), id)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppHome, GameRegistry, Instance, InstanceConfig};

    /// A minimal `TES4` record naming its masters, as `Header::read` expects it.
    fn plugin_bytes(masters: &[&str]) -> Vec<u8> {
        let mut fields = Vec::new();
        for master in masters {
            fields.extend(b"MAST");
            fields.extend(u16::try_from(master.len().saturating_add(1)).unwrap().to_le_bytes());
            fields.extend(master.as_bytes());
            fields.push(0);
        }
        let mut bytes = b"TES4".to_vec();
        bytes.extend(u32::try_from(fields.len()).unwrap().to_le_bytes());
        // Flags, form id, version control, version: 24 bytes in all since Oblivion's successors.
        bytes.extend([0; 16]);
        bytes.extend(fields);
        bytes
    }

    #[test]
    fn tells_why_a_master_is_missing_and_which_plugins_are_gone() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join("h")).unwrap();
        std::fs::create_dir_all(tmp.path().join("game/Data")).unwrap();
        let mut config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
        config.base_dir = Some(tmp.path().join("d"));
        let instance = Instance::create(&home, &GameRegistry::default(), "I", config).unwrap();
        for (dir, file, masters) in [
            ("User", "User.esp", &["Lib.esp", "Nowhere.esp"][..]),
            ("Library", "lib.ESP", &[]),
            ("Old", "Old.esp", &[]),
        ] {
            let dir = instance.mods_dir().join(dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(file), plugin_bytes(masters)).unwrap();
        }
        let mut s = Session::open(instance, "Default").unwrap();
        let id = |s: &Session, name: &str| s.mods().entries().iter().find(|e| e.name == name).unwrap().id;
        let (user, library, old) = (id(&s, "User"), id(&s, "Library"), id(&s, "Old"));
        // The state of `Lib.esp`; `Nowhere.esp` is never installed.
        let lib = |s: &Session| {
            let states: Vec<MasterState> = s
                .problems()
                .into_iter()
                .filter_map(|p| match p {
                    Problem::Master { master, state, .. } if master == "Lib.esp" => Some(state),
                    _ => None,
                })
                .collect();
            states.first().copied()
        };
        assert_eq!(s.problems(), [], "nothing is enabled");

        s.edit(|m| m.set_enabled(&[user], true));
        assert_eq!(lib(&s), Some(MasterState::ModOff(library)));
        let problems = s.problems();
        assert_eq!(problems.len(), 2);
        assert!(problems.iter().all(Problem::is_error));
        assert!(matches!(
            &problems[1],
            Problem::Master { master, state: MasterState::NotInstalled, .. } if master == "Nowhere.esp"
        ));

        s.edit(|m| m.set_enabled(&[library], true));
        s.edit_plugins(|p| p.set_order(&["User.esp".into(), "lib.ESP".into()])).unwrap();
        assert_eq!(lib(&s), Some(MasterState::LoadedLater));
        s.edit_plugins(|p| p.set_enabled(&["lib.esp".into()], false)).unwrap();
        assert_eq!(lib(&s), Some(MasterState::PluginOff));
        s.edit_plugins(|p| {
            p.set_enabled(&["lib.esp".into()], true);
            p.set_order(&["lib.ESP".into(), "User.esp".into()]);
        })
        .unwrap();
        assert_eq!(lib(&s), None);

        // A plugin that leaves with its mod is fine; one whose file was deleted is gone.
        s.edit(|m| m.set_enabled(&[old], true));
        s.edit(|m| m.set_enabled(&[old], false));
        assert_eq!(s.problems().len(), 1);
        std::fs::remove_file(s.mod_dir("Old").join("Old.esp")).unwrap();
        s.rescan(old);
        assert_eq!(s.problems()[1], Problem::PluginGone { name: "Old.esp".into() });
        s.forget_plugins(&["old.esp".into(), "User.esp".into()]).unwrap();
        assert_eq!(s.problems().len(), 1);
        assert!(s.plugins().plugins().iter().any(|p| p.name == "User.esp"), "a plugin that is there stays");
    }
}
