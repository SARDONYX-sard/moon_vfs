//! The session's plugin load order: found in the game data directory and the active mods'
//! roots, reconciled after every change of the mod list, saved with the profile.
//!
//! Plugin headers are read once per file and cached: reconciling after a drag in the mod
//! grid reads nothing from disk except plugins that just appeared.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use moon_overlay::ModFiles;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::{
    ModId, Session,
    error::Result,
    game::PluginListFile,
    home::ns,
    plugins::{Header, PluginFile, PluginList, Stored, morrowind, txt},
};

/// Namespace of an instance's plugin orders (one row per profile).
pub(super) fn namespace(instance: &str) -> String {
    format!("{}/{instance}", ns::PLUGINS)
}

/// Root files collected in the existing scan, so switching plugin tabs or changing
/// load order does not walk the data directory again.
#[derive(Debug, Default)]
pub(super) struct RootFiles {
    pub(super) plugins: Vec<String>,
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
    /// Every plugin met so far, with its header, by path.
    pub(super) files: FxHashMap<PathBuf, Arc<PluginFile>>,
}

/// The plugin `name` at `path`, from `files` when it was met before.
fn plugin_file(
    files: &mut FxHashMap<PathBuf, Arc<PluginFile>>,
    (path, name): (&Path, &str),
    origin: Option<ModId>,
    record_len: usize,
) -> Arc<PluginFile> {
    match files.get_mut(path) {
        Some(file) => {
            // Ids are given anew when a list is loaded, and Windows paths differ in case.
            if file.origin != origin {
                Arc::make_mut(file).origin = origin;
            }
            Arc::clone(file)
        }
        None => {
            let header = Header::read(path, record_len);
            let file = Arc::new(PluginFile::new(name, origin, header, path.to_path_buf()));
            files.insert(path.to_path_buf(), Arc::clone(&file));
            file
        }
    }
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
        let mut found: Vec<Arc<PluginFile>> = Vec::with_capacity(state.list.plugins().len());
        let mut companions: FxHashMap<String, &String> = FxHashMap::default();
        let overwrite = RootFiles::scanned(&self.overwrite);
        let mods =
            self.profile.mods.active_layers().filter_map(|entry| {
                Some((state.by_mod.get(&entry.id)?, Some(entry.id), mods_dir.as_path(), &*entry.name))
            });
        let overwrite_dir = self.instance.overwrite_dir();
        let sources = std::iter::once((&state.base, None, target.as_path(), "")).chain(mods).chain([(
            &overwrite,
            None,
            overwrite_dir.as_path(),
            "",
        )]);
        // One buffer for every path: this runs on each edit, for hundreds of mods.
        let mut path = PathBuf::new();
        for (files, origin, base, dir) in sources {
            companions.extend(files.companions.iter().map(|name| (name.to_lowercase(), name)));
            for name in &files.plugins {
                path.as_mut_os_string().clear();
                path.push(base);
                if !dir.is_empty() {
                    path.push(dir);
                }
                path.push(name);
                found.push(plugin_file(&mut state.files, (&path, name), origin, record_len));
            }
        }

        state.companions.clear();
        if !companions.is_empty() {
            let stems: FxHashSet<_> = found.iter().map(|file| super::archives::stem(&file.key)).collect();
            for (key, name) in companions {
                let owner = if key.ends_with(".ini") {
                    Some(super::archives::stem(&key)).filter(|stem| stems.contains(stem))
                } else {
                    super::archives::candidates(&key).find(|stem| stems.contains(stem))
                };
                if let Some(stem) = owner {
                    state.companions.entry(stem.to_owned()).or_default().push(name.clone());
                }
            }
        }
        for names in state.companions.values_mut() {
            names.sort_unstable();
        }
        state.list.reconcile(&state.order, &found, &state.primary);
        remember_order(&mut state.order, &state.list);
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
                if !self.plugins().is_locked(plugin) && names.contains(&plugin.key) {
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
        remember_order(&mut state.order, &state.list);
        self.save_plugins()
    }

    /// Drop plugins from the remembered order, for those whose file is gone for good. Plugins that
    /// are in the list stay.
    ///
    /// # Errors
    /// Fails when the order cannot be stored.
    pub fn forget_plugins(&mut self, names: &[String]) -> Result<()> {
        let state = &mut self.plugin_state;
        let is = |name: &str, other: &str| name.eq_ignore_ascii_case(other);
        let present = |name: &str| state.list.plugins().iter().any(|p| is(&p.name, name));
        state.order.0.retain(|(name, _)| !names.iter().any(|n| is(n, name)) || present(name));
        self.save_plugins()
    }

    /// The plugins in the folder of mod `id`, as of its last scan.
    pub(super) fn plugins_of(&self, id: ModId) -> &[String] {
        self.plugin_state.by_mod.get(&id).map_or(&[], |files| &files.plugins)
    }

    /// Drop from the order of every profile those of `names` that no mod (on or off), the game
    /// or the overwrite has any more. For plugins the user took away with their mod, or that its
    /// new version does without: remembered, they would be reported as missing.
    ///
    /// # Errors
    /// Fails when an order cannot be read or stored.
    pub(super) fn forget_plugins_gone(&mut self, mut names: Vec<String>) -> Result<()> {
        let overwrite = RootFiles::scanned(&self.overwrite);
        let state = &self.plugin_state;
        let sources = || state.by_mod.values().chain([&state.base, &overwrite]);
        names.retain(|name| !sources().flat_map(|s| &s.plugins).any(|p| p.eq_ignore_ascii_case(name)));
        if names.is_empty() {
            return Ok(());
        }

        let ns = namespace(self.instance.name());
        for profile in self.instance.profile_names()? {
            // The open one's order is the one in memory.
            if profile == self.profile.name {
                continue;
            }
            let Some(mut order) = self.instance.store().get::<Stored>(&ns, &profile)? else { continue };
            let before = order.0.len();
            order.0.retain(|(name, _)| !names.iter().any(|n| n.eq_ignore_ascii_case(name)));
            if order.0.len() != before {
                self.instance.store().put(&ns, &profile, &order)?;
            }
        }
        self.forget_plugins(&names)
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

/// Bring the remembered order in line with `list`: its plugins in order, then each remembered
/// name that is not present now, placed after the name it followed before.
fn remember_order(order: &mut Stored, list: &PluginList) {
    // Usually nothing moved (a mod toggle, a rescan): `list` is what is remembered, less the
    // absent names, and merging would only copy every name.
    let mut current = list.plugins().iter().peekable();
    for (name, enabled) in &order.0 {
        current.next_if(|p| p.name == *name && p.enabled == *enabled);
    }
    if current.next().is_some() {
        *order = merge_order(list.stored(), order);
    }
}

fn merge_order(Stored(mut out): Stored, remembered: &Stored) -> Stored {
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

        // The cached plugin follows its mod to a new folder.
        s.rename_mod(id, "Renamed").unwrap();
        assert!(s.plugins().plugins()[1].path.ends_with("Renamed/M.esp"));
        assert!(s.plugins().plugins()[1].enabled);
    }

    #[test]
    fn the_remembered_order_changes_only_with_the_list() {
        let list = |names: &[(&str, bool)]| {
            let order = Stored(names.iter().map(|&(n, on)| (n.to_owned(), on)).collect());
            let file = |n: &str| Arc::new(PluginFile::new(n, None, Header::default(), n.into()));
            let found: Vec<_> = names.iter().map(|(n, _)| file(n)).collect();
            let mut list = PluginList::default();
            list.reconcile(&order, &found, &[]);
            list
        };
        let before = Stored(vec![("a.esp".into(), true), ("gone.esp".into(), true), ("c.esp".into(), false)]);
        let after = |names: &[(&str, bool)]| {
            let mut order = before.clone();
            remember_order(&mut order, &list(names));
            order.0.into_iter().map(|(n, on)| format!("{n}{}", if on { "+" } else { "-" })).collect::<Vec<_>>()
        };
        assert_eq!(after(&[("a.esp", true), ("c.esp", false)]), ["a.esp+", "gone.esp+", "c.esp-"]);
        assert_eq!(after(&[("a.esp", true), ("c.esp", true)]), ["a.esp+", "gone.esp+", "c.esp+"]);
        assert_eq!(after(&[("c.esp", false), ("a.esp", true)]), ["c.esp-", "a.esp+", "gone.esp+"]);
        assert_eq!(after(&[("a.esp", true), ("c.esp", false), ("n.esp", true)]).len(), 4);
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
        assert_eq!(merge_order(current, &remembered), remembered);
    }
}
