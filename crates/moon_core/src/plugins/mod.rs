//! The load order of a Bethesda game's plugins (`.esp`, `.esm`, `.esl`): MO2's plugins tab.
//!
//! The list is stored per profile (in the home's store) as names in load order with their
//! enabled state. It is reconciled with the plugins that exist (game data directory plus the
//! active mods' roots) whenever the mod list changes, as MO2 does:
//!
//! * the game's primary plugins (`Skyrim.esm`, ...) come first and are always enabled;
//! * masters (ESM/ESL or master-flagged) load before the other plugins;
//! * new plugins are appended, enabled when a mod provides them; plugins that are gone are
//!   dropped.

mod header;
pub mod morrowind;
pub mod txt;

use std::{ops::Deref, path::PathBuf, sync::Arc};

use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};

pub use self::header::Header;
use crate::ModId;

/// Give `files` increasing modification times, in order: the load order of the games that
/// sort plugins by file time (MO2 does the same before a launch). Times start in 2002, before
/// any real plugin, a minute apart.
///
/// # Errors
/// Fails when a file's time cannot be set.
pub fn set_file_times(files: &[PathBuf]) -> std::io::Result<()> {
    const START: u64 = 1_009_843_200; // 2002-01-01
    for (i, path) in (0u64..).zip(files) {
        let since_epoch = std::time::Duration::from_secs(START.saturating_add(i.saturating_mul(60)));
        let time = std::time::UNIX_EPOCH.checked_add(since_epoch).ok_or(std::io::ErrorKind::InvalidInput)?;
        let file = std::fs::File::options().write(true).open(path);
        file.and_then(|f| f.set_modified(time))
            .map_err(|e| std::io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
    }
    Ok(())
}

/// A plugin file that exists: what does not depend on its place in the load order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginFile {
    pub name: String,
    /// `name` in lower case, by which plugins are looked up. Kept because the list is searched
    /// on every edit, and on every frame of the plugins tab.
    pub key: String,
    /// The mod that provides it; `None` for the game's own data directory.
    pub origin: Option<ModId>,
    pub header: Header,
    /// The file (games ordered by file time get theirs set before a launch).
    pub path: PathBuf,
}

impl PluginFile {
    pub fn new(name: impl Into<String>, origin: Option<ModId>, header: Header, path: PathBuf) -> Self {
        let name = name.into();
        Self { key: name.to_lowercase(), name, origin, header, path }
    }
}

/// One plugin of the load order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plugin {
    /// Shared with the session's cache: rebuilding the list after an edit copies no strings.
    pub file: Arc<PluginFile>,
    pub enabled: bool,
    /// A primary plugin of the game: loaded first, cannot be disabled.
    pub primary: bool,
}

impl Deref for Plugin {
    type Target = PluginFile;

    fn deref(&self) -> &PluginFile {
        &self.file
    }
}

/// `name.to_lowercase()` written into `buffer`: looking up many names allocates once.
pub(crate) fn lower<'a>(name: &str, buffer: &'a mut String) -> &'a str {
    if name.is_ascii() {
        buffer.clear();
        buffer.push_str(name);
        buffer.make_ascii_lowercase();
    } else {
        *buffer = name.to_lowercase();
    }
    buffer
}

impl Plugin {
    /// Loaded before regular plugins (ESM, ESL, or master flag).
    pub fn is_master(&self) -> bool {
        self.header.master
    }
}

/// The stored form: names in load order and whether they are enabled.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored(pub Vec<(String, bool)>);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginList {
    plugins: Vec<Plugin>,
    /// Absolute priorities by folded name, including temporarily absent plugins.
    locks: FxHashMap<String, usize>,
}

impl PluginList {
    pub fn plugins(&self) -> &[Plugin] {
        &self.plugins
    }

    /// A user lock fixes priority only. Primaries are fixed by the game itself.
    pub fn is_locked(&self, plugin: &Plugin) -> bool {
        plugin.primary || (!self.locks.is_empty() && self.locks.contains_key(&plugin.key))
    }

    pub(crate) fn set_locks(&mut self, locks: &[(String, u32)]) {
        self.locks = locks.iter().map(|(name, index)| (name.to_lowercase(), *index as usize)).collect();
        self.apply_locks();
    }

    fn apply_locks(&mut self) {
        if self.locks.is_empty() {
            return;
        }
        // Game rules take precedence. Reserve positions within each group, filling
        // the other slots in the order requested by the user or sorter.
        let first = self.plugins.partition_point(|p| p.primary);
        let regular = self.plugins.partition_point(|p| p.primary || p.is_master());
        let regular = self.plugins.split_off(regular);
        let masters = self.plugins.split_off(first);
        for group in [masters, regular] {
            let end = self.plugins.len().saturating_add(group.len());
            let mut fixed = Vec::new();
            let mut free = Vec::new();
            for p in group {
                if let Some(&at) = self.locks.get(&p.key) {
                    fixed.push((at, p));
                } else {
                    free.push(p);
                }
            }
            fixed.sort_by(|(a, p), (b, q)| a.cmp(b).then_with(|| p.name.cmp(&q.name)));
            let mut free = free.into_iter();
            let latest_slots = end.saturating_sub(fixed.len())..end;
            for (latest, (at, plugin)) in latest_slots.zip(fixed) {
                // Leave room for later locks if the list shrank or positions collide.
                self.plugins.extend(free.by_ref().take(at.min(latest).saturating_sub(self.plugins.len())));
                self.plugins.push(plugin);
            }
            self.plugins.extend(free);
        }
    }

    pub fn stored(&self) -> Stored {
        Stored(self.plugins.iter().map(|p| (p.name.clone(), p.enabled)).collect())
    }

    /// Bring the list in line with the plugins that exist, keeping the stored order and
    /// states (`order`: the stored list, or the current one). Of files with the same name in
    /// `found` the last one counts.
    pub fn reconcile(&mut self, order: &Stored, found: &[Arc<PluginFile>], primary: &[String]) {
        let mut by_name: FxHashMap<&str, &Arc<PluginFile>> = found.iter().map(|f| (f.key.as_str(), f)).collect();
        let mut plugins = Vec::with_capacity(by_name.len());
        let plugin = |file: &Arc<PluginFile>, enabled, primary| Plugin { file: Arc::clone(file), enabled, primary };
        let mut key = String::new();
        // Primaries first, in the game's order, when they exist.
        for name in primary {
            if let Some(f) = by_name.remove(lower(name, &mut key)) {
                plugins.push(plugin(f, true, true));
            }
        }
        for (name, enabled) in &order.0 {
            if let Some(f) = by_name.remove(lower(name, &mut key)) {
                plugins.push(plugin(f, *enabled, false));
            }
        }
        // New plugins: in a stable order (masters first, then by name). Those of a mod start
        // enabled: the user just switched that mod on, and a plugin left off is easily
        // overlooked, while one that is not wanted is switched off on purpose.
        let mut new: Vec<_> = by_name.into_values().collect();
        new.sort_by(|a, b| b.header.master.cmp(&a.header.master).then_with(|| a.key.cmp(&b.key)));
        plugins.extend(new.into_iter().map(|f| plugin(f, f.origin.is_some(), false)));
        // Masters before regular plugins; a stable sort keeps the user's order within each.
        plugins.sort_by_key(|p| (!p.primary, !p.is_master()));
        self.plugins = plugins;
        self.apply_locks();
    }

    /// Enable or disable plugins by name (primaries stay enabled).
    pub fn set_enabled(&mut self, names: &[String], enabled: bool) {
        let names: FxHashSet<String> = names.iter().map(|n| n.to_lowercase()).collect();
        for p in &mut self.plugins {
            if !p.primary && names.contains(&p.key) {
                p.enabled = enabled;
            }
        }
    }

    /// Move plugins (by name) to `index` in the list; masters stay above regular plugins.
    pub fn move_to(&mut self, names: &[String], index: usize) {
        let names: FxHashSet<String> = names.iter().map(|n| n.to_lowercase()).collect();
        let (moved, mut rest): (Vec<Plugin>, Vec<Plugin>) =
            std::mem::take(&mut self.plugins).into_iter().partition(|p| !self.is_locked(p) && names.contains(&p.key));
        let at = index.min(rest.len());
        rest.splice(at..at, moved);
        rest.sort_by_key(|p| (!p.primary, !p.is_master()));
        self.plugins = rest;
        self.apply_locks();
    }

    /// Put the plugins in `order` (names, any case), as a sorter (LOOT) computed it. Plugins
    /// not named keep their relative order after the named ones; primaries stay first and
    /// masters above regular plugins whatever the order says.
    pub fn set_order(&mut self, order: &[String]) {
        let rank: FxHashMap<String, usize> = order.iter().enumerate().map(|(i, n)| (n.to_lowercase(), i)).collect();
        let first = self.plugins.partition_point(|p| p.primary);
        self.plugins[first..].sort_by_key(|p| (!p.is_master(), rank.get(&p.key).copied().unwrap_or(usize::MAX)));
        self.apply_locks();
    }

    /// The load order index shown in the list: `0A` for regular slots, `FE:01F` for light
    /// plugins (which share slot FE), `None` for disabled plugins.
    pub fn indexes(&self, light_supported: bool) -> Vec<Option<String>> {
        let (mut regular, mut light) = (0u32, 0u32);
        self.plugins
            .iter()
            .map(|p| {
                if !p.enabled {
                    return None;
                }
                if light_supported && p.header.light {
                    let index = light;
                    light = light.saturating_add(1);
                    Some(format!("FE:{index:03X}"))
                } else {
                    let index = regular;
                    regular = regular.saturating_add(1);
                    Some(format!("{index:02X}"))
                }
            })
            .collect()
    }

    /// Masters an enabled plugin needs that are not enabled before it, per plugin.
    pub fn missing_masters(&self) -> Vec<Vec<&str>> {
        let mut loaded: FxHashSet<&str> = FxHashSet::default();
        let mut key = String::new();
        self.plugins
            .iter()
            .map(|p| {
                let missing = if p.enabled {
                    p.header
                        .masters
                        .iter()
                        .filter(|m| !loaded.contains(lower(m, &mut key)))
                        .map(String::as_str)
                        .collect()
                } else {
                    Vec::new()
                };
                if p.enabled {
                    loaded.insert(&p.key);
                }
                missing
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(name: &str, master: bool) -> Arc<PluginFile> {
        Arc::new(PluginFile::new(name, None, Header { master, ..Header::default() }, name.into()))
    }

    #[test]
    fn primaries_first_masters_before_plugins_and_new_ones_last() {
        let mut list = PluginList::default();
        let stored = Stored(vec![("b.esp".into(), true), ("Mod.esm".into(), true), ("gone.esp".into(), true)]);
        let found =
            vec![found("Skyrim.esm", true), found("b.esp", false), found("Mod.esm", true), found("new.esp", false)];
        list.reconcile(&stored, &found, &["Skyrim.esm".into()]);
        let names: Vec<_> = list.plugins().iter().map(|p| (p.name.as_str(), p.enabled)).collect();
        assert_eq!(names, [("Skyrim.esm", true), ("Mod.esm", true), ("b.esp", true), ("new.esp", false)]);

        list.set_enabled(&["new.esp".into(), "Skyrim.esm".into()], true);
        list.move_to(&["new.esp".into()], 0);
        let names: Vec<_> = list.plugins().iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Skyrim.esm", "Mod.esm", "new.esp", "b.esp"]);
        assert_eq!(list.indexes(true), [Some("00".into()), Some("01".into()), Some("02".into()), Some("03".into())]);
    }

    #[test]
    fn new_plugins_of_a_mod_start_enabled_and_stay_off_once_switched_off() {
        let mut list = PluginList::default();
        let files = || {
            let of_mod = |name, master| {
                Arc::new(PluginFile { origin: Some(ModId(1)), ..Arc::unwrap_or_clone(found(name, master)) })
            };
            vec![found("Data.esp", false), of_mod("Mod.esm", true), of_mod("Mod.esp", false)]
        };
        let states = |l: &PluginList| l.plugins().iter().map(|p| (p.name.clone(), p.enabled)).collect::<Vec<_>>();
        list.reconcile(&Stored::default(), &files(), &[]);
        assert_eq!(states(&list), [("Mod.esm".into(), true), ("Data.esp".into(), false), ("Mod.esp".into(), true)]);
        list.set_enabled(&["Mod.esp".into()], false);
        let stored = list.stored();
        list.reconcile(&stored, &files(), &[]);
        assert_eq!(states(&list)[2], ("Mod.esp".into(), false));
    }

    #[test]
    fn locks_survive_moves_sorting_and_changes_in_available_plugins() {
        let mut list = PluginList::default();
        let primary = ["Game.esm".into(), "Update.esm".into()];
        let files = || {
            vec![
                found("Game.esm", true),
                found("Update.esm", true),
                found("Mod.esm", true),
                found("A.esp", false),
                found("B.esp", false),
                found("C.esp", false),
                found("D.esp", false),
            ]
        };
        list.reconcile(&Stored::default(), &files(), &primary);
        list.set_locks(&[("b.ESP".into(), 4), ("D.esp".into(), 6)]);
        let names = |l: &PluginList| l.plugins().iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        let sorted = ["Game.esm", "Update.esm", "Mod.esm", "C.esp", "B.esp", "A.esp", "D.esp"];
        list.move_to(&["C.esp".into(), "D.esp".into(), "Game.esm".into()], 0);
        assert_eq!(names(&list), sorted);
        list.move_to(&["B.esp".into()], usize::MAX);
        assert_eq!(names(&list), sorted);
        list.set_order(&["Update.esm".into(), "D.esp".into(), "C.esp".into(), "A.esp".into()]);
        assert_eq!(names(&list), sorted);
        let stored = list.stored();
        let without_c: Vec<_> = files().into_iter().filter(|f| f.name != "C.esp").collect();
        list.reconcile(&stored, &without_c, &primary);
        assert_eq!(names(&list), ["Game.esm", "Update.esm", "Mod.esm", "A.esp", "B.esp", "D.esp"]);
        list.reconcile(&stored, &files(), &primary);
        assert_eq!(names(&list), sorted);
        list.set_locks(&[]);
        list.move_to(&["D.esp".into()], 0);
        assert_eq!(names(&list)[3], "D.esp");
    }

    #[test]
    fn imported_locks_cannot_displace_primaries_or_cross_master_boundary() {
        let mut list = PluginList::default();
        list.set_locks(&[("A.esp".into(), 0), ("Mod.esm".into(), 99), ("B.esp".into(), 0)]);
        list.reconcile(
            &Stored::default(),
            &[
                found("Game.esm", true),
                found("Mod.esm", true),
                found("A.esp", false),
                found("B.esp", false),
                found("C.esp", false),
            ],
            &["Game.esm".into()],
        );
        let names: Vec<_> = list.plugins().iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Game.esm", "Mod.esm", "A.esp", "B.esp", "C.esp"]);
    }

    #[test]
    fn light_plugins_get_fe_slots_and_missing_masters_are_found() {
        let mut list = PluginList::default();
        let mut light = Arc::unwrap_or_clone(found("l.esp", false));
        light.header.light = true;
        light.header.masters = vec!["Absent.esm".into()];
        list.reconcile(
            &Stored(vec![("l.esp".into(), true)]),
            &[found("Skyrim.esm", true), Arc::new(light)],
            &["Skyrim.esm".into()],
        );
        assert_eq!(list.indexes(true), [Some("00".into()), Some("FE:000".into())]);
        assert_eq!(list.missing_masters()[1], ["Absent.esm"]);
    }

    #[test]
    fn file_times_follow_the_order() {
        let dir = tempfile::tempdir().unwrap();
        let files: Vec<PathBuf> = ["b.esp", "a.esm"].iter().map(|n| dir.path().join(n)).collect();
        files.iter().for_each(|f| std::fs::write(f, "").unwrap());
        set_file_times(&files).unwrap();
        let time = |f: &PathBuf| std::fs::metadata(f).unwrap().modified().unwrap();
        assert!(time(&files[0]) < time(&files[1]));
    }

    #[test]
    fn set_order_follows_the_sorter_but_keeps_masters_first() {
        let plugin = |name: &str, master| Plugin { file: found(name, master), enabled: true, primary: false };
        let mut list = PluginList {
            plugins: vec![plugin("a.esm", true), plugin("b.esp", false), plugin("c.esp", false)],
            ..Default::default()
        };
        list.set_order(&["C.esp".to_owned(), "b.esp".to_owned(), "a.esm".to_owned()]);
        let names: Vec<&str> = list.plugins().iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["a.esm", "c.esp", "b.esp"]);
    }
}
