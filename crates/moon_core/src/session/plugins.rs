//! The session's plugin load order: found in the game data directory and the active mods'
//! roots, reconciled after every change of the mod list, saved with the profile.
//!
//! Plugin headers are read once per file and cached: reconciling after a drag in the mod
//! grid reads nothing from disk except plugins that just appeared.

use std::path::{Path, PathBuf};

use moon_overlay::ModFiles;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::{
    ModId, Session,
    error::Result,
    game::PluginListFile,
    home::ns,
    plugins::{Found, Header, PluginList, Stored, morrowind, txt},
};

/// Namespace of an instance's plugin orders (one row per profile).
pub(super) fn namespace(instance: &str) -> String {
    format!("{}/{instance}", ns::PLUGINS)
}

/// Root files collected in the existing scan, so switching plugin tabs or changing
/// load order does not walk the data directory again.
#[derive(Debug, Default)]
pub(super) struct RootFiles {
    plugins: Vec<String>,
    companions: Vec<String>,
}

impl RootFiles {
    fn collect(names: impl Iterator<Item = String>) -> Self {
        let mut files = Self::default();
        for name in names {
            let Some((_, extension)) = name.rsplit_once('.') else { continue };
            match extension.to_ascii_lowercase().as_str() {
                "esp" | "esm" | "esl" => files.plugins.push(name),
                "ini" | "bsa" | "ba2" => files.companions.push(name),
                _ => {}
            }
        }
        files
    }

    pub(super) fn scanned(files: &ModFiles) -> Self {
        Self::collect(files.iter().filter(|f| !f.rel.contains('/')).map(|f| f.rel.to_string()))
    }

    pub(super) fn directory(dir: &Path) -> Self {
        Self::collect(
            std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .filter_map(|e| e.ok())
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .filter_map(|e| e.file_name().into_string().ok()),
        )
    }
}

/// Session state for plugins.
#[derive(Debug, Default)]
pub(super) struct PluginState {
    pub(super) list: PluginList,
    /// The remembered order, including plugins not present right now (a mod switched off),
    /// so switching it on again restores their place.
    pub(super) order: Stored,
    /// Plugins and related files of each scanned mod.
    pub(super) by_mod: FxHashMap<ModId, RootFiles>,
    /// Plugins of the game data directory.
    pub(super) base: RootFiles,
    /// Related file names by lower-case plugin stem, independent of plugin load order.
    companions: FxHashMap<String, Vec<String>>,
    /// Primary plugins: the game's, then its Creation Club list.
    pub(super) primary: Vec<String>,
    headers: FxHashMap<PathBuf, Header>,
}

impl Session {
    pub fn plugins(&self) -> &PluginList {
        &self.plugin_state.list
    }

    /// Matching root INI and BSA/BA2 names, even for a disabled plugin.
    pub fn plugin_companions(&self, name: &str) -> &[String] {
        let stem = super::archives::stem(name).to_lowercase();
        self.plugin_state.companions.get(&stem).map_or(&[], Vec::as_slice)
    }

    /// Read what the plugin list needs from disk: stored order, game data plugins, CC list.
    pub(super) fn load_plugin_state(&mut self) -> Result<()> {
        let Some(rules) = &self.instance.game.plugins else { return Ok(()) };
        let state = &mut self.plugin_state;
        state.list.set_locks(&self.instance.profile_settings(&self.profile.name)?.locked_plugins);
        state.order =
            self.instance.store().get(&namespace(self.instance.name()), &self.profile.name)?.unwrap_or_default();
        state.base = RootFiles::directory(&self.instance.target_dir());
        state.primary = rules.primary.clone();
        if let Some(ccc) = &rules.ccc
            && let Ok(text) = std::fs::read_to_string(self.instance.config.game_dir.join(ccc))
        {
            state.primary.extend(text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned));
        }
        Ok(())
    }

    /// Rebuild the plugin list from the active mods (called by `resolve`).
    pub(super) fn reconcile_plugins(&mut self) {
        let Some(rules) = &self.instance.game.plugins else { return };
        let record_len = usize::from(rules.record_len);
        let target = self.instance.target_dir();
        let mods_dir = self.instance.mods_dir();
        let state = &mut self.plugin_state;

        // Later sources replace earlier ones: game data, then mods by priority, then overwrite.
        let mut found: FxHashMap<String, (String, Option<ModId>, PathBuf)> = FxHashMap::default();
        let mut add = |name: &str, origin: Option<ModId>, path: PathBuf| {
            found.insert(name.to_lowercase(), (name.to_owned(), origin, path));
        };
        let mut companions = FxHashMap::default();
        let mut collect = |files: &RootFiles| {
            for name in &files.companions {
                companions.insert(name.to_lowercase(), name.clone());
            }
        };
        collect(&state.base);
        for name in &state.base.plugins {
            add(name, None, target.join(name));
        }
        for entry in self.profile.mods.active_layers() {
            let Some(files) = state.by_mod.get(&entry.id) else { continue };
            collect(files);
            for name in &files.plugins {
                add(name, Some(entry.id), mods_dir.join(&*entry.name).join(name));
            }
        }
        let overwrite = self.instance.overwrite_dir();
        let files = RootFiles::scanned(&self.overwrite);
        collect(&files);
        for name in files.plugins {
            let path = overwrite.join(&name);
            add(&name, None, path);
        }

        let stems: FxHashSet<_> = found.keys().map(|key| super::archives::stem(key)).collect();
        state.companions.clear();
        for (key, name) in companions {
            let owner = if key.ends_with(".ini") {
                Some(super::archives::stem(&key)).filter(|stem| stems.contains(stem))
            } else {
                super::archives::candidates(&key).find(|stem| stems.contains(stem))
            };
            if let Some(stem) = owner {
                state.companions.entry(stem.to_owned()).or_default().push(name);
            }
        }
        for names in state.companions.values_mut() {
            names.sort_unstable();
        }
        let found: Vec<Found> = found
            .into_values()
            .map(|(name, origin, path)| {
                let header =
                    state.headers.entry(path.clone()).or_insert_with_key(|p| Header::read(p, record_len)).clone();
                Found { name, origin, header, path }
            })
            .collect();
        state.list.reconcile(&state.order, found, &state.primary);
        state.order = merge_order(&state.list.stored(), &state.order);
    }

    /// Lock selected plugins at their current priorities or release their profile locks.
    ///
    /// # Errors
    /// Fails if the profile settings cannot be read or saved.
    pub fn set_plugins_locked(&mut self, names: &[String], locked: bool) -> Result<()> {
        let mut settings = self.instance.profile_settings(&self.profile.name)?;
        let names: FxHashSet<_> = names.iter().map(|n| n.to_lowercase()).collect();
        let locks = &mut settings.locked_plugins;
        if locked {
            for (index, plugin) in self.plugins().plugins().iter().enumerate() {
                if !self.plugins().is_locked(plugin) && names.contains(&plugin.name.to_lowercase()) {
                    locks.push((plugin.name.clone(), index as u32));
                }
            }
        } else {
            locks.retain(|(name, _)| !names.contains(&name.to_lowercase()));
        }
        self.instance.save_profile_settings(&self.profile.name, &settings)?;
        self.edit_plugins(|list| list.set_locks(&settings.locked_plugins))
    }

    /// Change the plugin list, then remember and save the new order.
    ///
    /// # Errors
    /// Fails when the order cannot be stored.
    pub fn edit_plugins(&mut self, edit: impl FnOnce(&mut PluginList)) -> Result<()> {
        edit(&mut self.plugin_state.list);
        let state = &mut self.plugin_state;
        state.order = merge_order(&state.list.stored(), &state.order);
        self.save_plugins()
    }

    pub(super) fn save_plugins(&self) -> Result<()> {
        if self.instance.game.plugins.is_none() {
            return Ok(());
        }
        let ns = namespace(self.instance.name());
        Ok(self.instance.store().put(&ns, &self.profile.name, &self.plugin_state.order)?)
    }

    /// The load order files the game reads, with their contents: `plugins.txt` (and
    /// `loadorder.txt`) in `%LOCALAPPDATA%/<game>`, Morrowind's `Morrowind.ini`, Parless's MLO
    /// or a Reloaded-II program's `AppConfig.json`. Written before a launch.
    pub fn load_order_files(&self) -> Vec<(PathBuf, Vec<u8>)> {
        if let Some(dir) = self.instance.parless_dir() {
            return self.parless_files(&dir);
        }
        if self.instance.game.reloaded {
            return self.reloaded_files();
        }
        let Some(rules) = &self.instance.game.plugins else { return Vec::new() };
        let plugins = self.plugin_state.list.plugins();
        match rules.list {
            PluginListFile::PluginsTxt => {
                let Some(local) = dirs::data_local_dir() else { return Vec::new() };
                let dir = local.join(&rules.appdata);
                self.plugin_txt_files().into_iter().map(|(name, text)| (dir.join(name), text.into_bytes())).collect()
            }
            PluginListFile::MorrowindIni => {
                let path = self.instance.config.game_dir.join("Morrowind.ini");
                let ini = std::fs::read(&path).unwrap_or_default();
                vec![(path, morrowind::game_files_ini(&ini, plugins))]
            }
        }
    }

    /// `plugins.txt` and `loadorder.txt` by name: what MO2 keeps in a profile, whichever file
    /// the game reads.
    pub fn plugin_txt_files(&self) -> [(&'static str, String); 2] {
        let plugins = self.plugin_state.list.plugins();
        let star = self.instance.game.plugins.as_ref().is_some_and(|r| r.star_format);
        [("plugins.txt", txt::plugins_txt(plugins, star)), ("loadorder.txt", txt::loadorder_txt(plugins))]
    }

    /// The plugin files in load order when the game orders plugins by file time; empty for
    /// the other games.
    pub fn file_time_order(&self) -> Vec<PathBuf> {
        if !self.instance.game.plugins.as_ref().is_some_and(|r| r.file_times) {
            return Vec::new();
        }
        self.plugin_state.list.plugins().iter().map(|p| p.path.clone()).collect()
    }
}

/// `current` in order, then each remembered name that is not present now, placed after the
/// name it followed before.
fn merge_order(current: &Stored, remembered: &Stored) -> Stored {
    let mut out = current.0.clone();
    let present = |out: &[(String, bool)], name: &str| out.iter().any(|(n, _)| n.eq_ignore_ascii_case(name));
    for (i, (name, enabled)) in remembered.0.iter().enumerate() {
        if present(&out, name) {
            continue;
        }
        let at = remembered.0[..i]
            .iter()
            .rev()
            .find_map(|(prev, _)| out.iter().position(|(n, _)| n.eq_ignore_ascii_case(prev)))
            .map_or(0, |p| p.saturating_add(1));
        out.insert(at, (name.clone(), *enabled));
    }
    Stored(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_companions_follow_the_virtual_data_root() {
        use crate::{AppHome, GameRegistry, Instance, InstanceConfig};
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join("h")).unwrap();
        let data = tmp.path().join("game/Data");
        std::fs::create_dir_all(&data).unwrap();
        for name in ["Cool.esp", "Cool - Patch.esp", "Cool.ini", "Cool - Textures.bsa", "Cooler.bsa"] {
            std::fs::write(data.join(name), "").unwrap();
        }
        let mut config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
        config.base_dir = Some(tmp.path().join("d"));
        let instance = Instance::create(&home, &GameRegistry::default(), "I", config).unwrap();
        let dir = instance.mods_dir().join("Extras");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        for file in ["COOL.INI", "cool - Patch - Main.ba2", "sub/Cool.bsa", "Cool - Old.bsa.mohidden"] {
            std::fs::write(dir.join(file), "").unwrap();
        }
        let mut session = Session::open(instance, "Default").unwrap();
        let id = session.mods().entries()[0].id;
        assert_eq!(session.plugin_companions("Cool.esp"), ["Cool - Textures.bsa", "Cool.ini"]);
        session.edit(|m| m.set_enabled(&[id], true));
        assert_eq!(session.plugin_companions("COOL.esp"), ["COOL.INI", "Cool - Textures.bsa"]);
        assert_eq!(session.plugin_companions("Cool - Patch.esp"), ["cool - Patch - Main.ba2"]);
        session.hide_files(id, &["COOL.INI"]).unwrap();
        assert_eq!(session.plugin_companions("Cool.esp"), ["Cool - Textures.bsa", "Cool.ini"]);
        session.edit(|m| m.set_enabled(&[id], false));
        assert!(session.plugin_companions("Cool - Patch.esp").is_empty());
    }

    #[test]
    fn plugins_follow_the_active_mods() {
        use crate::{AppHome, GameRegistry, Instance, InstanceConfig};
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join("h")).unwrap();
        let data = tmp.path().join("game/Data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("Skyrim.esm"), "").unwrap();
        let mut config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
        config.base_dir = Some(tmp.path().join("d"));
        let instance = Instance::create(&home, &GameRegistry::default(), "I", config).unwrap();
        let mod_dir = instance.mods_dir().join("M");
        std::fs::create_dir_all(&mod_dir).unwrap();
        std::fs::write(mod_dir.join("M.esp"), "").unwrap();

        let mut s = Session::open(instance, "Default").unwrap();
        let names = |s: &Session| s.plugins().plugins().iter().map(|p| (p.name.clone(), p.enabled)).collect::<Vec<_>>();
        assert_eq!(names(&s), [("Skyrim.esm".to_owned(), true)]);
        let id = s.mods().entries()[0].id;
        s.edit(|m| m.set_enabled(&[id], true));
        assert_eq!(names(&s)[1], ("M.esp".to_owned(), true), "a plugin seen for the first time is on");
        s.edit_plugins(|p| p.set_enabled(&["M.esp".into()], false)).unwrap();
        s.save().unwrap();

        // Saved with the profile; a switched-off mod keeps its plugin's state for later.
        let reopened = Session::open(s.instance.clone(), "Default").unwrap();
        assert_eq!(names(&reopened)[1], ("M.esp".to_owned(), false));
        s.edit(|m| m.set_enabled(&[id], false));
        assert_eq!(names(&s).len(), 1);
        s.edit(|m| m.set_enabled(&[id], true));
        assert_eq!(names(&s)[1], ("M.esp".to_owned(), false));
        s.edit_plugins(|p| p.set_enabled(&["M.esp".into()], true)).unwrap();
        assert!(s.plugin_txt_files()[0].1.contains("*M.esp"));
        assert!(s.file_time_order().is_empty());
    }

    #[test]
    fn priority_locks_are_profile_specific_and_round_trip_through_mo2() {
        use crate::{AppHome, GameRegistry, Instance, InstanceConfig};
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join("h")).unwrap();
        let data = tmp.path().join("game/Data");
        std::fs::create_dir_all(&data).unwrap();
        for file in ["Skyrim.esm", "A.esp", "B.esp", "C.esp"] {
            std::fs::write(data.join(file), "").unwrap();
        }
        let instance = Instance::create(
            &home,
            &GameRegistry::default(),
            "I",
            InstanceConfig::new("skyrimse", tmp.path().join("game")),
        )
        .unwrap();
        instance.create_profile("Other", Default::default()).unwrap();
        let mut s = Session::open(instance.clone(), "Default").unwrap();
        s.set_plugins_locked(&["Skyrim.esm".into(), "b.ESP".into()], true).unwrap();
        s.edit_plugins(|list| list.set_enabled(&["B.esp".into()], true)).unwrap();
        let mut s = Session::open(instance.clone(), "Default").unwrap();
        assert!(s.plugins().is_locked(&s.plugins().plugins()[2]));
        assert!(s.plugins().plugins()[2].enabled);
        let other = Session::open(instance.clone(), "Other").unwrap();
        assert!(!other.plugins().is_locked(&other.plugins().plugins()[2]));
        crate::mo2::export(&instance, &tmp.path().join("mo2")).unwrap();
        let path = instance.profiles_dir().join("Default/lockedorder.txt");
        assert_eq!(std::fs::read_to_string(&path).unwrap().trim(), "B.esp|2");
        s.set_plugins_locked(&["b.esp".into()], false).unwrap();
        assert!(!s.plugins().is_locked(&s.plugins().plugins()[2]));
        instance.import_mo2_profiles().unwrap();
        let mut s = Session::open(instance.clone(), "Default").unwrap();
        assert!(s.plugins().is_locked(&s.plugins().plugins()[2]));
        s.set_plugins_locked(&["B.esp".into()], false).unwrap();
        crate::mo2::export(&instance, &tmp.path().join("mo2")).unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), "");
    }

    #[test]
    fn absent_plugins_keep_their_place() {
        let remembered = Stored(vec![("a.esp".into(), true), ("b.esp".into(), true), ("c.esp".into(), false)]);
        let current = Stored(vec![("a.esp".into(), true), ("c.esp".into(), false)]);
        assert_eq!(merge_order(&current, &remembered), remembered);
    }
}
