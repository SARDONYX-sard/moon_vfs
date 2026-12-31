//! Reading the mods from disk, the only slow part of a session: opening an instance reads all
//! of them, a change to one mod reads that one, and another profile reads only what is new.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use moon_archive::{Progress, Step};
use moon_overlay::{FileEntry, ModFiles, scan_dir};
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};

use super::{Session, content, plugins, read_or_create_meta, root};
use crate::{
    ModEntry, ModId, ModKind, ModMeta,
    error::Result,
    plugins::{Header, PluginFile},
};

/// All that is read of one mod.
struct ModScan {
    meta: ModMeta,
    /// `None` for a separator.
    content: Option<Content>,
}

struct Content {
    files: ModFiles,
    kinds: Vec<content::ContentKind>,
    root: Vec<FileEntry>,
    root_files: plugins::RootFiles,
    /// The plugins, with their headers read; of an active mod only, as only those are needed.
    plugins: Vec<PluginFile>,
}

/// What reading a mod depends on, shared by the threads.
struct Reader<'a> {
    mods_dir: PathBuf,
    split_root: bool,
    /// Length of a plugin record's head; `None`: the game has no plugins.
    record_len: Option<usize>,
    /// Plugins read before.
    known: &'a FxHashMap<PathBuf, Arc<PluginFile>>,
}

impl Reader<'_> {
    fn read(&self, entry: &ModEntry) -> ModScan {
        let dir = self.mods_dir.join(&*entry.dir_name());
        let content = (entry.kind == ModKind::Regular).then(|| {
            let mut files = scan_dir(&dir).unwrap_or_default();
            let kinds = content::classify(&files);
            let root = if self.split_root { files.split_off_dir(root::DIR) } else { Vec::new() };
            let root_files = plugins::RootFiles::scanned(&files);
            let plugins = if entry.enabled { self.plugins(entry.id, &dir, &root_files) } else { Vec::new() };
            Content { files, kinds, root, root_files, plugins }
        });
        ModScan { meta: read_or_create_meta(&dir), content }
    }

    fn plugins(&self, id: ModId, dir: &Path, files: &plugins::RootFiles) -> Vec<PluginFile> {
        let Some(record_len) = self.record_len else { return Vec::new() };
        let unknown =
            files.plugins.iter().map(|name| (name, dir.join(name))).filter(|(_, p)| !self.known.contains_key(p));
        unknown.map(|(name, path)| PluginFile::new(name, Some(id), Header::read(&path, record_len), path)).collect()
    }
}

impl Session {
    fn reader(&self) -> Reader<'_> {
        Reader {
            mods_dir: self.instance.mods_dir(),
            split_root: self.splits_root(),
            record_len: self.instance.game.plugins.as_ref().map(|rules| usize::from(rules.record_len)),
            known: &self.plugin_state.files,
        }
    }

    fn keep(&mut self, id: ModId, scan: ModScan) {
        self.metas.insert(id, scan.meta);
        let Some(content) = scan.content else { return };
        self.contents.insert(id, content.kinds);
        if self.splits_root() {
            self.roots.insert(id, content.root);
        }
        self.plugin_state.by_mod.insert(id, content.root_files);
        self.plugin_state.files.extend(content.plugins.into_iter().map(|p| (p.path.clone(), Arc::new(p))));
        self.scans.insert(id, Arc::new(content.files));
    }

    /// Scan every mod directory again and resolve.
    pub fn rescan_all(&mut self) {
        self.rescan_all_with(&|_| {});
    }

    /// [`Self::rescan_all`], telling `progress` how many mods are read (as [`Step::files`]).
    ///
    /// A directory that cannot be read counts as empty: the grid still shows the mod, and the
    /// error is visible as a mod without files rather than a session that fails to open.
    pub fn rescan_all_with(&mut self, progress: Progress<'_>) {
        // Plugins may have changed on disk too.
        self.plugin_state.files.clear();
        let reader = self.reader();
        let entries: Vec<&ModEntry> = self.mods().entries().iter().filter(|e| e.kind != ModKind::Foreign).collect();

        let (total_files, done) = (entries.len() as u64, AtomicU64::new(0));
        progress(Step { total_files, ..Step::default() });
        // One task per mod, for all that is read of it: sizes vary a lot, and with nothing left
        // for later the count tells how much time is left.
        let scans: Vec<(ModId, ModScan)> = entries
            .into_par_iter()
            .map(|entry| {
                let scan = reader.read(entry);
                let files = done.fetch_add(1, Ordering::Relaxed).saturating_add(1);
                progress(Step { files, total_files, ..Step::default() });
                (entry.id, scan)
            })
            .collect();

        self.scans.clear();
        self.contents.clear();
        self.roots.clear();
        self.metas.clear();
        self.plugin_state.by_mod.clear();
        for (id, scan) in scans {
            self.keep(id, scan);
        }
        self.plugin_state.base = plugins::RootFiles::directory(&self.instance.target_dir());
        let mut overwrite = scan_dir(&self.instance.overwrite_dir()).unwrap_or_default();
        if self.splits_root() {
            overwrite.split_off_dir(root::DIR);
        }
        self.overwrite = Arc::new(overwrite);
        self.resolve();
    }

    /// Scan one mod again (after installing or editing its files) and resolve.
    pub fn rescan(&mut self, id: ModId) {
        self.rescan_mods(&[id]);
    }

    /// [`Self::rescan`] of several mods, resolving once.
    pub fn rescan_mods(&mut self, ids: &[ModId]) {
        for &id in ids {
            let Some(entry) = self.mods().get(id).filter(|e| e.kind != ModKind::Foreign).cloned() else { continue };
            let dir = self.mod_dir(&entry.dir_name());
            // A new version of a plugin has the same path, and maybe other masters.
            self.plugin_state.files.retain(|path, _| !path.starts_with(&dir));
            let scan = self.reader().read(&entry);
            self.keep(id, scan);
        }
        self.resolve();
    }

    /// Go on with another profile of the instance. The mods are the same, only their order and
    /// state differ: nothing is scanned but folders that are new since.
    ///
    /// # Errors
    /// Fails when the profile cannot be loaded; the open one stays then.
    pub fn switch_profile(&mut self, name: &str) -> Result<()> {
        let mut profile = self.instance.load_profile(name)?;
        profile.mods.adopt_ids(&self.profile.mods);
        let old = std::mem::replace(&mut self.profile, profile);
        if let Err(e) = self.load_plugin_state() {
            self.profile = old;
            self.load_plugin_state()?;
            return Err(e);
        }

        let now: FxHashSet<ModId> = self.mods().entries().iter().map(|e| e.id).collect();
        for entry in old.mods.entries().iter().filter(|e| !now.contains(&e.id)) {
            self.forget(entry.id);
        }
        let new: Vec<ModEntry> = self
            .mods()
            .entries()
            .iter()
            .filter(|e| e.kind != ModKind::Foreign && !self.metas.contains_key(&e.id))
            .cloned()
            .collect();
        let reader = self.reader();
        let scans: Vec<(ModId, ModScan)> = new.par_iter().map(|entry| (entry.id, reader.read(entry))).collect();
        for (id, scan) in scans {
            self.keep(id, scan);
        }
        self.resolve();
        self.mark_order_synced();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, sync::Mutex};

    use super::*;
    use crate::{AppHome, GameRegistry, Instance, InstanceConfig, ModList};

    fn session(dir: &Path) -> Session {
        let home = AppHome::open(dir.join(".moon_vfs")).unwrap();
        let config = InstanceConfig::new("skyrimse", dir.join("game"));
        let instance = Instance::create(&home, &GameRegistry::default(), "I", config).unwrap();
        for (name, file) in [("A", "a.esp"), ("B", "b.esp"), ("S_separator", "meta.ini")] {
            fs::create_dir_all(instance.mods_dir().join(name)).unwrap();
            fs::write(instance.mods_dir().join(name).join(file), "").unwrap();
        }
        for (profile, order) in [("P", [("A", true), ("B", false)]), ("Q", [("B", true), ("A", true)])] {
            let mut list = ModList::new();
            for (name, enabled) in order {
                list.push(name, enabled, ModKind::Regular);
            }
            instance.create_profile(profile, list).unwrap();
        }
        Session::open(instance, "P").unwrap()
    }

    fn plugins(s: &Session) -> Vec<&str> {
        s.plugins().plugins().iter().map(|p| p.name.as_str()).collect()
    }

    #[test]
    fn another_profile_is_shown_without_reading_the_mods_again() {
        let tmp = tempfile::tempdir().unwrap();
        let mut s = session(tmp.path());
        let id = |s: &Session, name: &str| s.mods().find(name).unwrap().id;
        let (a, b) = (id(&s, "A"), id(&s, "B"));
        let scan = Arc::clone(&s.scans[&a]);
        assert_eq!(plugins(&s), ["a.esp"]);
        // Changed behind its back: a scan would see it.
        fs::write(s.mod_dir("A").join("late.txt"), "").unwrap();
        // New and removed folders are noticed.
        fs::create_dir_all(s.mod_dir("C")).unwrap();
        fs::write(s.mod_dir("C").join("c.txt"), "").unwrap();
        fs::remove_dir_all(s.mod_dir("S_separator")).unwrap();

        s.switch_profile("Q").unwrap();
        assert_eq!(s.profile.name, "Q");
        assert_eq!((id(&s, "A"), id(&s, "B")), (a, b));
        assert!(Arc::ptr_eq(&scan, &s.scans[&a]));
        let order: Vec<_> = s.mods().entries().iter().map(|e| (e.name.as_str(), e.enabled)).collect();
        assert_eq!(order, [("B", true), ("A", true), ("C", false)]);
        assert_eq!(s.files(id(&s, "C")).map(ModFiles::len), Some(1));
        assert_eq!((s.metas.len(), s.scans.len()), (3, 3));
        assert_eq!(plugins(&s), ["a.esp", "b.esp"]);

        // The same as opened afresh.
        s.switch_profile("P").unwrap();
        let fresh = Session::open(s.instance.clone(), "P").unwrap();
        assert_eq!(plugins(&s), plugins(&fresh));
        let shown = |s: &Session| s.mods().entries().iter().map(|e| (e.name.clone(), e.enabled)).collect::<Vec<_>>();
        assert_eq!(shown(&s), shown(&fresh));

        assert!(s.switch_profile("none").is_err());
        assert_eq!((s.profile.name.as_str(), plugins(&s)), ("P", vec!["a.esp"]));
    }

    #[test]
    fn progress_counts_every_mod() {
        let tmp = tempfile::tempdir().unwrap();
        let mut s = session(tmp.path());
        let steps = Mutex::new(Vec::new());
        s.rescan_all_with(&|step| steps.lock().unwrap().push((step.files, step.total_files)));
        let mut steps = steps.into_inner().unwrap();
        steps.sort_unstable();
        assert_eq!(steps, [(0, 3), (1, 3), (2, 3), (3, 3)]);
    }

    #[test]
    fn a_changed_plugin_is_read_again() {
        let tmp = tempfile::tempdir().unwrap();
        let mut s = session(tmp.path());
        let a = s.mods().find("A").unwrap().id;
        assert!(!s.plugins().plugins()[0].is_master());
        // A TES4 record with the master flag.
        let mut plugin = b"TES4".to_vec();
        plugin.extend(0_u32.to_le_bytes());
        plugin.extend(1_u32.to_le_bytes());
        plugin.extend([0; 12]);
        fs::write(s.mod_dir("A").join("a.esp"), plugin).unwrap();
        s.rescan(a);
        assert!(s.plugins().plugins()[0].is_master());
    }
}
