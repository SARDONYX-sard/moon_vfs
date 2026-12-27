//! An opened profile: the mod list plus its scanned files and resolved overlay.
//!
//! The session is the one place that ties the model to `moon_overlay`. It keeps one scan per
//! mod directory and rebuilds only the overlay after an edit, so dragging a mod in a list of
//! thousands costs a hash pass over the files, never a disk scan.

mod archives;
mod backup;
pub(crate) use self::backup::backup_ns;
mod conflicts;
mod content;
pub use content::ContentKind;
mod export;
mod flagrum;
pub(crate) mod hidden;
mod loader_import;
pub use loader_import::ImportProgress;
mod manage;
mod move_files;
mod order_sync;
mod overwrite;
mod parless;
mod plugins;
mod problems;
mod provided;
mod reloaded;
pub mod root;

pub use self::{
    archives::Archive,
    backup::{BackupKind, backup_label, utc_label},
    conflicts::FileConflicts,
    export::copy_dir,
    flagrum::FlagrumRun,
    manage::validate_name,
    problems::{MasterState, Problem},
};

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use moon_overlay::{ExtraKind, ExtraLink, LayerConflicts, ModFiles, MountPlan, Overlay, scan_dir, scan_dirs};
use rayon::prelude::*;
use rustc_hash::FxHashMap;

use crate::{Instance, ModId, ModKind, ModList, ModMeta, Profile, error::Result, instance::Executable};

#[derive(Debug)]
pub struct Session {
    pub instance: Instance,
    pub profile: Profile,
    /// Scans by mod id. Ids are stable for the life of the session, so a resolve looks scans
    /// up without building a key string per mod.
    scans: FxHashMap<ModId, Arc<ModFiles>>,
    contents: FxHashMap<ModId, Vec<ContentKind>>,
    /// Files of each mod's `%GAME_DIR%/` folder, for the game folder instead of the data folder
    /// (see [`root`]); empty when the data folder is the game folder.
    roots: FxHashMap<ModId, Vec<moon_overlay::FileEntry>>,
    /// `meta.ini` of each mod (separators included: they carry the color).
    metas: FxHashMap<ModId, ModMeta>,
    overwrite: Arc<ModFiles>,
    /// Plugin load order (Bethesda games), see `plugins`.
    plugin_state: plugins::PluginState,
    overlay: Overlay,
    /// Mod of each overlay layer, by layer index; the last layer is the overwrite directory.
    layers: Vec<ModId>,
    /// The inverse of `layers`. The grid asks "conflicts of this row?" for every visible row
    /// every frame; a linear search there would be O(rows x mods) per frame.
    layer_index: FxHashMap<ModId, u32>,
    /// Hash of the order last spread to the synced profiles (see `order_sync`); atomic so
    /// `save` stays `&self`.
    synced_order: std::sync::atomic::AtomicU64,
}

impl Session {
    /// Load a profile, scan every mod and resolve.
    ///
    /// # Errors
    /// Fails when the profile cannot be loaded.
    pub fn open(instance: Instance, profile: &str) -> Result<Self> {
        let profile = instance.load_profile(profile)?;
        let mut session = Self {
            instance,
            profile,
            scans: FxHashMap::default(),
            contents: FxHashMap::default(),
            roots: FxHashMap::default(),
            metas: FxHashMap::default(),
            overwrite: Arc::default(),
            plugin_state: plugins::PluginState::default(),
            overlay: Overlay::default(),
            layers: Vec::new(),
            layer_index: FxHashMap::default(),
            synced_order: std::sync::atomic::AtomicU64::default(),
        };
        session.load_plugin_state()?;
        session.rescan_all();
        session.mark_order_synced();
        Ok(session)
    }

    pub fn mods(&self) -> &ModList {
        &self.profile.mods
    }

    /// Edit the mod list, then re-resolve. Returns what `edit` returns.
    ///
    /// Going through this method is what guarantees the overlay never shows a stale order.
    pub fn edit<R>(&mut self, edit: impl FnOnce(&mut ModList) -> R) -> R {
        let result = edit(&mut self.profile.mods);
        self.resolve();
        result
    }

    /// Persist the mod list.
    ///
    /// # Errors
    /// Fails when `modlist.txt` cannot be written.
    pub fn save(&self) -> Result<()> {
        self.profile.save()?;
        self.save_plugins()?;
        self.sync_order(false)
    }

    /// Directory of a mod.
    pub fn mod_dir(&self, name: &str) -> PathBuf {
        self.instance.mods_dir().join(name)
    }

    /// Scan every mod directory again (in parallel) and resolve.
    ///
    /// A directory that cannot be read counts as empty: the grid still shows the mod, and the
    /// error is visible as a mod without files rather than a session that fails to open.
    pub fn rescan_all(&mut self) {
        let mods_dir = self.instance.mods_dir();
        let (ids, dirs): (Vec<ModId>, Vec<PathBuf>) = self
            .profile
            .mods
            .entries()
            .iter()
            .filter(|e| e.kind == ModKind::Regular)
            .map(|e| (e.id, mods_dir.join(&*e.name)))
            .unzip();
        let scans = scan_dirs(&dirs);
        let split = self.splits_root();
        self.roots.clear();
        self.contents.clear();
        self.scans = ids
            .into_iter()
            .zip(scans)
            .map(|(id, s)| {
                let mut files = s.unwrap_or_default();
                self.contents.insert(id, content::classify(&files));
                if split {
                    self.roots.insert(id, files.split_off_dir(root::DIR));
                }
                (id, Arc::new(files))
            })
            .collect();
        self.plugin_state.by_mod =
            self.scans.iter().map(|(&id, files)| (id, plugins::RootFiles::scanned(files))).collect();
        self.plugin_state.base = plugins::RootFiles::directory(&self.instance.target_dir());
        // One small file per mod: read in parallel, thousands of mods are common.
        let entries: Vec<(ModId, PathBuf)> = self
            .profile
            .mods
            .entries()
            .iter()
            .filter(|e| e.kind != ModKind::Foreign)
            .map(|e| (e.id, mods_dir.join(&*e.dir_name())))
            .collect();
        self.metas = entries.into_par_iter().map(|(id, dir)| (id, read_or_create_meta(&dir))).collect();
        let mut overwrite = scan_dir(&self.instance.overwrite_dir()).unwrap_or_default();
        if split {
            overwrite.split_off_dir(root::DIR);
        }
        self.overwrite = Arc::new(overwrite);
        self.resolve();
    }

    /// Bring the mod list in line with the mods directory (folders added or removed by hand
    /// since the profile was loaded): new folders come last, disabled. Returns whether the
    /// list changed; then it should be saved.
    ///
    /// # Errors
    /// Fails when the mods directory cannot be listed.
    pub fn sync_installed(&mut self) -> Result<bool> {
        let installed = self.instance.installed_mods()?;
        let before: Vec<(ModId, bool)> = self.profile.mods.entries().iter().map(|e| (e.id, e.enabled)).collect();
        self.profile.mods.reconcile(installed.iter().map(String::as_str));
        let after = self.profile.mods.entries().iter().map(|e| (e.id, e.enabled));
        Ok(!before.iter().copied().eq(after))
    }

    /// Scan one mod again (after installing or editing its files) and resolve.
    pub fn rescan(&mut self, id: ModId) {
        if let Some(entry) = self.profile.mods.get(id) {
            let dir = self.mod_dir(&entry.dir_name());
            let mut files = scan_dir(&dir).unwrap_or_default();
            self.contents.insert(id, content::classify(&files));
            if self.splits_root() {
                self.roots.insert(id, files.split_off_dir(root::DIR));
            }
            self.metas.insert(id, ModMeta::read(&dir));
            self.plugin_state.by_mod.insert(id, plugins::RootFiles::scanned(&files));
            self.scans.insert(id, Arc::new(files));
            self.resolve();
        }
    }

    /// Rebuild the overlay from the current order. No I/O.
    pub fn resolve(&mut self) {
        let empty = ModFiles::default();
        // Reuse the buffers of the previous resolve: this runs on every edit.
        self.layers.clear();
        self.layer_index.clear();
        let mut files: Vec<&ModFiles> = Vec::with_capacity(self.layers.capacity().saturating_add(1));
        // Reloaded-II games: each mod in a folder of its name (see `MountPlan::nested`). Flagrum
        // mods too: their files are built, not shown, and every one has a `project.fproj`; the
        // game's plain mods stay where they are.
        let (reloaded, flagrum) = (self.instance.game.reloaded, self.instance.game.flagrum);
        let nested = reloaded || flagrum;
        let mut dirs: Vec<Option<&str>> = Vec::with_capacity(if nested { files.capacity() } else { 0 });
        for entry in self.profile.mods.active_layers() {
            self.layer_index.insert(entry.id, self.layers.len() as u32);
            self.layers.push(entry.id);
            let scan = self.scans.get(&entry.id).map_or(&empty, |s| s);
            files.push(scan);
            if reloaded
                || (flagrum
                    && (scan.get(moon_flagrum::PROJECT_FILE).is_some()
                        || flagrum::is_flagrum_mod(&self.instance.mods_dir().join(&*entry.name))))
            {
                dirs.push(Some(&entry.name));
            } else if nested {
                dirs.push(None);
            }
        }
        files.push(&self.overwrite);
        self.overlay = Overlay::resolve_in(files, &dirs);
        self.reconcile_plugins();
    }

    pub fn overlay(&self) -> &Overlay {
        &self.overlay
    }

    /// Overlay layer index of a mod, `None` when it is not an active layer.
    pub fn layer_of(&self, id: ModId) -> Option<u32> {
        self.layer_index.get(&id).copied()
    }

    /// Mod of an overlay layer; `None` for the overwrite layer.
    pub fn mod_of_layer(&self, layer: u32) -> Option<ModId> {
        self.layers.get(layer as usize).copied()
    }

    /// Conflict summary of an active mod.
    pub fn conflicts(&self, id: ModId) -> Option<&LayerConflicts> {
        self.overlay.conflicts(self.layer_of(id)?)
    }

    /// `meta.ini` of a mod.
    pub fn meta(&self, id: ModId) -> Option<&ModMeta> {
        self.metas.get(&id)
    }

    /// Scanned files of a mod (also of disabled ones, for the info panel).
    pub fn files(&self, id: ModId) -> Option<&ModFiles> {
        self.scans.get(&id).map(|s| &**s)
    }

    /// The mount plan of the current order. Layer indexes match [`Self::overlay`].
    pub fn plan(&self) -> MountPlan {
        self.plan_to(None)
    }

    /// The mount plan of a program, with its settings on where files go.
    pub fn plan_for(&self, exe: &Executable) -> MountPlan {
        let keep_mods = exe.keep_mods && !exe.output_mod.is_empty();
        MountPlan { keep_mods, ..self.plan_to(Some(&exe.output_mod)) }
    }

    /// The mount plan with new files going to the mod `output` instead of the overwrite
    /// directory (an executable's "create files in mod" setting).
    pub fn plan_to(&self, output: Option<&str>) -> MountPlan {
        let mods_dir = self.instance.mods_dir();
        let overwrite = match output.filter(|o| !o.is_empty()) {
            Some(name) => mods_dir.join(name),
            None => self.instance.overwrite_dir(),
        };
        let mut layers: Vec<PathBuf> = self.profile.mods.active_layers().map(|e| mods_dir.join(&*e.name)).collect();
        if self.instance.game.flagrum {
            // The Flagrum mods are shown as their build (see `flagrum`), above the plain mods.
            layers.retain(|dir| !flagrum::is_flagrum_mod(dir));
            layers.push(self.instance.flagrum_build_dir());
        }
        MountPlan {
            target: self.instance.target_dir(),
            layers,
            overwrite: Some(overwrite),
            keep_mods: false,
            extra: self.profile_links(),
            nested: self.instance.game.reloaded,
        }
    }

    /// The game INIs the game reads with this profile: the profile's own (MO2's "local game
    /// settings") or the documents folder's, by name.
    pub fn game_inis(&self) -> Vec<PathBuf> {
        let settings = self.instance.profile_settings(&self.profile.name).unwrap_or_default();
        let dir = if settings.local_inis { Some(self.profile.dir.clone()) } else { self.instance.game_documents_dir() };
        let Some(dir) = dir else { return Vec::new() };
        let mut inis: Vec<PathBuf> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
                // MO2's own files in the profile folder are not game INIs.
                p.is_file() && name.ends_with(".ini") && !matches!(name.as_str(), "settings.ini" | "initweaks.ini")
            })
            .collect();
        inis.sort();
        inis
    }

    /// MO2's profile-local game INIs and saves: the profile folder's INIs over the game's
    /// documents folder, and `<profile>/saves` over the saves folder.
    pub fn profile_links(&self) -> Vec<ExtraLink> {
        let settings = self.instance.profile_settings(&self.profile.name).unwrap_or_default();
        let mut links = Vec::new();
        if settings.local_inis
            && let Some(docs) = self.instance.game_documents_dir()
            && let Ok(entries) = std::fs::read_dir(&self.profile.dir)
        {
            for entry in entries.filter_map(|e| e.ok()) {
                let name = entry.file_name().to_string_lossy().to_lowercase();
                // MO2's own files in the profile folder are not game INIs.
                if name.ends_with(".ini") && !matches!(name.as_str(), "settings.ini" | "initweaks.ini") {
                    links.push(ExtraLink {
                        source: entry.path(),
                        target: docs.join(entry.file_name()),
                        kind: ExtraKind::File,
                    });
                }
            }
            links.sort_by(|a, b| a.source.cmp(&b.source));
        }
        if settings.local_saves
            && let Some(saves) = self.instance.saves_dir()
        {
            links.push(ExtraLink { source: self.profile.dir.join("saves"), target: saves, kind: ExtraKind::Folder });
        }
        links
    }
}

/// A mod's `meta.ini`; a mod folder without one gets an empty one written, as MO2 does, so
/// the folder is a complete mod from then on. A missing folder writes nothing.
fn read_or_create_meta(dir: &Path) -> ModMeta {
    let meta = ModMeta::read(dir);
    if dir.is_dir() && !dir.join(crate::mod_meta::META_FILE).exists() {
        let _ = meta.write(dir);
    }
    meta
}

#[cfg(test)]
mod tests {
    use std::fs;

    use crate::{AppHome, GameRegistry, Instance, InstanceConfig, Session};

    fn setup() -> (tempfile::TempDir, AppHome, GameRegistry) {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
        (tmp, home, GameRegistry::default())
    }

    fn add_mod(instance: &Instance, name: &str, files: &[&str]) {
        for file in files {
            let path = instance.mods_dir().join(name).join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, name).unwrap();
        }
    }

    #[test]
    fn data_on_another_drive_and_session_resolves() {
        let (tmp, home, games) = setup();
        let mut config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
        config.base_dir = Some(tmp.path().join("other_drive")); // stands in for e.g. `E:\Modding`
        let instance = Instance::create(&home, &games, "Skyrim", config).unwrap();

        // Nothing is created until data is written.
        assert!(!tmp.path().join("other_drive").exists());
        assert_eq!(instance.mods_dir(), tmp.path().join("other_drive/mods"));
        assert_eq!(instance.target_dir(), tmp.path().join("game").join("Data"));
        assert_eq!(home.instance_names().unwrap(), ["Skyrim"]);

        add_mod(&instance, "A", &["a.esp", "shared.txt"]);
        add_mod(&instance, "B", &["SHARED.txt"]);
        let mut session = Session::open(instance, "Default").unwrap();
        // New mods arrive disabled.
        assert_eq!(session.overlay().len(), 0);

        let ids: Vec<_> = session.mods().entries().iter().map(|e| e.id).collect();
        session.edit(|m| m.set_enabled(&ids, true));
        session.save().unwrap();
        assert_eq!(session.overlay().winner("shared.txt").and_then(|l| session.mod_of_layer(l)), Some(ids[1]));

        // Reorder: A above B now wins.
        session.edit(|m| m.move_to(&[ids[0]], 1));
        assert_eq!(session.overlay().winner("shared.txt").and_then(|l| session.mod_of_layer(l)), Some(ids[0]));
        assert_eq!(session.plan().layers.len(), 2);
    }

    #[test]
    fn mods_are_kept_only_with_an_output_mod() {
        let (tmp, home, games) = setup();
        let config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
        let session = Session::open(Instance::create(&home, &games, "I", config).unwrap(), "Default").unwrap();

        let mut exe = crate::instance::Executable { keep_mods: true, ..Default::default() };
        let plan = session.plan_for(&exe);
        assert_eq!((plan.keep_mods, plan.overwrite), (false, Some(session.instance.overwrite_dir())));

        exe.output_mod = "Output".into();
        let plan = session.plan_for(&exe);
        assert_eq!((plan.keep_mods, plan.overwrite), (true, Some(session.instance.mods_dir().join("Output"))));
    }

    #[test]
    fn refresh_picks_up_folders_added_by_hand_and_writes_their_meta_ini() {
        let (tmp, home, games) = setup();
        let instance =
            Instance::create(&home, &games, "I", InstanceConfig::new("skyrimse", tmp.path().join("game"))).unwrap();
        add_mod(&instance, "A", &["a.esp"]);
        let mut session = Session::open(instance, "Default").unwrap();
        assert!(!session.sync_installed().unwrap());

        // A folder copied in by hand, without a meta.ini.
        add_mod(&session.instance, "B", &["textures/b.dds"]);
        assert!(session.sync_installed().unwrap());
        session.rescan_all();
        let names: Vec<_> = session.mods().entries().iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["A", "B"]);
        assert!(session.mod_dir("B").join(crate::mod_meta::META_FILE).is_file());
        let b = session.mods().find("B").unwrap();
        assert!(!b.enabled);
        assert_eq!(session.files(b.id).map(|f| f.len()), Some(1));
    }

    #[test]
    fn root_folders_go_to_the_game_folder_not_the_data_overlay() {
        let (tmp, home, games) = setup();
        let instance =
            Instance::create(&home, &games, "I", InstanceConfig::new("skyrimse", tmp.path().join("game"))).unwrap();
        add_mod(
            &instance,
            "A",
            &["%GAME_DIR%/d3d11.dll", "%GAME_DIR%/enbseries/a.ini", "Root/x.txt", "textures/x.dds"],
        );
        add_mod(&instance, "B", &["%game_dir%/D3D11.dll"]);
        let mut session = Session::open(instance, "Default").unwrap();
        let ids: Vec<_> = session.mods().entries().iter().map(|e| e.id).collect();
        session.edit(|m| m.set_enabled(&ids, true));

        let mut keys: Vec<_> = session.overlay().iter().map(|(k, _)| k.to_string()).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["root/x.txt", "textures/x.dds"]);
        let plan = session.plan();
        let root = session.root_files(&plan);
        let got: Vec<_> = root.iter().map(|f| (f.rel.as_str(), f.source.clone())).collect();
        let mods = session.instance.mods_dir();
        let game = session.instance.config.game_dir.clone();
        assert_eq!(
            session.in_game_folder(&mods.join("A/%GAME_DIR%/skse64_loader.exe")),
            game.join("skse64_loader.exe")
        );
        assert_eq!(session.in_game_folder(&mods.join("A/textures/x.dds")), mods.join("A/textures/x.dds"));
        assert_eq!(
            got,
            [
                ("D3D11.dll", mods.join("B").join("%game_dir%").join("D3D11.dll")),
                ("enbseries/a.ini", mods.join("A").join("%GAME_DIR%").join("enbseries/a.ini")),
            ]
        );
    }

    #[test]
    fn profile_local_inis_and_saves_become_links() {
        let (tmp, home, games) = setup();
        let instance =
            Instance::create(&home, &games, "I", InstanceConfig::new("skyrimse", tmp.path().join("game"))).unwrap();
        let profile = instance.profiles_dir().join("Default");
        fs::create_dir_all(&profile).unwrap();
        for file in ["Skyrim.ini", "SkyrimPrefs.ini", "settings.ini", "initweaks.ini", "modlist.txt"] {
            fs::write(profile.join(file), "").unwrap();
        }
        let settings = crate::instance::ProfileSettings { local_inis: true, local_saves: true, ..Default::default() };
        instance.save_profile_settings("Default", &settings).unwrap();
        let session = Session::open(instance, "Default").unwrap();

        let links = session.profile_links();
        // Without a documents folder (some CI machines) there is nothing to map.
        let Some(docs) = session.instance.game_documents_dir() else { return };
        let names: Vec<_> = links.iter().map(|l| l.target.strip_prefix(&docs).unwrap().to_owned()).collect();
        assert_eq!(names, [std::path::PathBuf::from("Skyrim.ini"), "SkyrimPrefs.ini".into(), "Saves".into()]);
        assert_eq!(links[2].source, profile.join("saves"));
        assert_eq!(links[2].kind, moon_overlay::ExtraKind::Folder);
    }
}
