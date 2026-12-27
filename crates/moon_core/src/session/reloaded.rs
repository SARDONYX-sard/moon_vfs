// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Reloaded-II (GPL-3.0, https://github.com/Reloaded-Project/Reloaded-II):
// - source/Reloaded.Mod.Loader/Loader.cs (the mods loaded into a program: its config's
//   `EnabledMods` with their dependencies)
// - source/Reloaded.Mod.Launcher.Lib/Utility/ApplicationLauncher.cs (a launch injects the
//   bootstrapper)

//! A run of a Reloaded-II game (see [`moon_reloaded`]).
//!
//! The VFS shows each mod of the profile in a folder of its own, named as the mod, in
//! Reloaded-II's mods folder (the instance's target). For a run the program's `AppConfig.json`
//! lists the enabled mods in load order (put back after the run), and the bootstrapper is
//! loaded into the program when the VFS hooks it, as Reloaded-II's launcher injects it. So
//! Reloaded-II's own launcher is not needed: only its loader, which reads that config.

use std::{borrow::Cow, path::PathBuf};

use moon_reloaded::{LoadOrder, LoaderConfig, ModConfig, app_config, bootstrap, discover, fold_id, load_order};
use rayon::prelude::*;
use rustc_hash::FxHashSet;

use super::Session;
use crate::game::ForceLoad;

/// Read `ModConfig.json` files: their bytes, and the active layer of the mod they come from.
type Configs = Vec<(Option<u32>, Vec<u8>)>;

impl Session {
    /// The program Reloaded-II is set up for: the game's first program.
    fn reloaded_program(&self) -> Option<PathBuf> {
        let exe = self.instance.game.executables.first()?;
        Some(self.instance.config.game_dir.join(&exe.binary))
    }

    // Reloaded-II (GPL-3.0) https://github.com/Reloaded-Project/Reloaded-II/tree/4523c1bffadd9fb563d0afa3cee1078b440e006f
    // GetAllMods stops descending at the first manifest in each subtree.
    // source/Reloaded.Mod.Loader.IO/Config/ModConfig.cs:291 (GetAllMods passes false)
    // source/Reloaded.Mod.Loader.IO/ConfigReader.cs:25 (ReadConfigurations, recurseOnFound)
    /// Manifests in a single row, including disabled mods and multi-mod packages.
    pub fn reloaded_manifests(&self, id: crate::ModId) -> Vec<PathBuf> {
        let Some(entry) = self.mods().get(id) else { return Vec::new() };
        let Some(files) = self.files(id) else { return Vec::new() };
        let dir = self.mod_dir(&entry.dir_name());
        discover::mod_configs_in(files.iter().map(|f| &*f.key))
            .into_iter()
            .filter_map(|key| files.get(key))
            .map(|f| moon_overlay::path::join(&dir, &f.rel))
            .collect()
    }

    /// Every `ModConfig.json` of the profile's mods that the loader would read, enabled or
    /// not, read in parallel.
    fn reloaded_configs(&self) -> Configs {
        let paths: Vec<(Option<u32>, PathBuf)> = self
            .scans
            .keys()
            .flat_map(|&id| {
                let layer = self.layer_of(id);
                self.reloaded_manifests(id).into_iter().map(move |path| (layer, path))
            })
            .collect();
        paths.into_par_iter().filter_map(|(layer, path)| Some((layer, std::fs::read(path).ok()?))).collect()
    }

    /// Call `then` with the load order of the enabled mods and the folded ids of every mod of
    /// the profile (the ids this manager decides about). `installed`: ids the loader finds in
    /// its own folder (dependencies on them are not missing).
    fn with_reloaded_order<R>(
        &self,
        installed: &FxHashSet<Cow<'_, str>>,
        then: impl FnOnce(&LoadOrder<'_>, &FxHashSet<Cow<'_, str>>) -> R,
    ) -> R {
        let configs = self.reloaded_configs();
        let mut parsed: Vec<(Option<u32>, ModConfig<'_>)> =
            configs.iter().filter_map(|(layer, bytes)| Some((*layer, ModConfig::parse(bytes).ok()?))).collect();
        let managed: FxHashSet<Cow<'_, str>> =
            parsed.iter().map(|(_, c)| fold_id(&c.mod_id).into_owned().into()).collect();
        // Enabled, lowest priority first; a mod's own configs in path order (stable sort).
        parsed.retain(|(layer, _)| layer.is_some());
        parsed.sort_by_key(|(layer, _)| *layer);
        let enabled: Vec<ModConfig<'_>> = parsed.into_iter().map(|(_, c)| c).collect();
        then(&load_order(&enabled, installed), &managed)
    }

    /// The `AppConfig.json` of the program for a run: its `EnabledMods` in this profile's
    /// load order. Empty when Reloaded-II is not set up.
    pub(super) fn reloaded_files(&self) -> Vec<(PathBuf, Vec<u8>)> {
        self.instance.reloaded_loader().map(|loader| self.reloaded_files_for(&loader)).unwrap_or_default()
    }

    /// [`Self::reloaded_files`] with Reloaded-II's configuration `loader`.
    fn reloaded_files_for(&self, loader: &LoaderConfig) -> Vec<(PathBuf, Vec<u8>)> {
        let Some(program) = self.reloaded_program() else { return Vec::new() };
        // The loader stops without the hooks library: the shipped one, when none is there.
        if let Some(bundle) = moon_reloaded::bundle::Bundle::next_to_exe() {
            let _ = bundle.ensure_hooks(&loader.mods_dir);
        }
        let path = app_config::find(&loader.apps_dir, &program)
            .unwrap_or_else(|| app_config::new_path(&loader.apps_dir, &program));
        let previous = std::fs::read(&path).ok();
        let app_id = app_config::app_id(&program);
        let app = app_config::RunApp { app_id: &app_id, name: &self.instance.game.name, program: &program };
        let bytes = self.with_reloaded_order(&FxHashSet::default(), |order, managed| {
            let managed = |id: &str| managed.contains(fold_id(id).as_ref());
            app_config::run_config(previous.as_deref(), app, &order.enabled, managed)
        });
        vec![(path, bytes)]
    }

    /// Why a Reloaded-II game cannot run with mods (Reloaded-II not set up, or its
    /// bootstrapper missing), or `None`; also `None` for other games.
    pub fn reloaded_problem(&self) -> Option<String> {
        if !self.instance.game.reloaded {
            return None;
        }
        let Some(loader) = self.instance.reloaded_loader() else {
            let path = LoaderConfig::path().unwrap_or_default();
            return Some(format!(
                "{} not found: Reloaded-II's loader is not set up; install Reloaded-II (its loader loads the mods) and start it once",
                path.display()
            ));
        };
        self.bootstrap_problem(&loader)
    }

    /// Why the bootstrapper cannot be brought into the program, or `None`.
    fn bootstrap_problem(&self, loader: &LoaderConfig) -> Option<String> {
        let program = self.reloaded_program()?;
        if self.reloaded_asi_deployed(&program) || bootstrap::inject(loader, &program).is_some() {
            return None;
        }
        let arch = usize::from(bootstrap::is_64bit(&program).unwrap_or(true));
        Some(format!("Reloaded-II's bootstrapper is missing: {}", loader.bootstrapper[arch].display()))
    }

    /// What may keep mods from loading, not stopping a run: two mods with one id, and
    /// dependencies installed nowhere. Empty for other games.
    pub fn reloaded_warnings(&self) -> Vec<String> {
        if !self.instance.game.reloaded {
            return Vec::new();
        }
        let own = self.instance.reloaded_loader().map(|loader| own_mods(&loader.mods_dir)).unwrap_or_default();
        self.reloaded_warnings_with(&own)
    }

    /// [`Self::reloaded_warnings`] with `own`, the `ModConfig.json` files of the mods
    /// installed with Reloaded-II itself.
    fn reloaded_warnings_with(&self, own: &[Vec<u8>]) -> Vec<String> {
        let own: Vec<ModConfig<'_>> = own.iter().filter_map(|b| ModConfig::parse(b).ok()).collect();
        let installed: FxHashSet<Cow<'_, str>> = own.iter().map(|c| fold_id(&c.mod_id)).collect();
        self.with_reloaded_order(&installed, |order, _| {
            let mut out: Vec<String> = order
                .duplicates
                .iter()
                .map(|id| {
                    format!(
                        "Two enabled mods have the id {id}: Reloaded-II loads only one of them, either; disable one"
                    )
                })
                .collect();
            out.extend(order.missing.iter().map(|(id, dep)| format!("{id} needs {dep}, which is not installed")));
            out
        })
    }

    /// Libraries to load into the game's programs once hooked: the game's own, and for a
    /// Reloaded-II game the bootstrapper (the launcher's injection), unless an ASI loader
    /// already loads it.
    pub fn force_load(&self) -> Vec<ForceLoad> {
        self.with_loader(self.instance.game.force_load.clone())
    }

    /// The same for the program `title`: its own choices in the active profile on top of the game's
    /// libraries. The Reloaded-II loader does not depend on them.
    ///
    /// # Errors
    /// When the profile's settings cannot be read.
    pub fn force_load_for(&self, title: &str) -> crate::Result<Vec<ForceLoad>> {
        let mut settings = self.instance.profile_settings(&self.profile.name)?;
        let selection = settings.forced_libraries.remove(title).unwrap_or_default();
        Ok(self.with_loader(selection.active(&self.instance.game.force_load)))
    }

    fn with_loader(&self, mut rules: Vec<ForceLoad>) -> Vec<ForceLoad> {
        if self.instance.game.reloaded
            && let Some(loader) = self.instance.reloaded_loader()
        {
            rules.extend(self.injection(&loader));
        }
        rules
    }

    /// The bootstrapper loaded into the program, as Reloaded-II's launcher injects it; `None`
    /// when an ASI loader loads it, or it is not installed.
    fn injection(&self, loader: &LoaderConfig) -> Option<ForceLoad> {
        let program = self.reloaded_program()?;
        if self.reloaded_asi_deployed(&program) {
            return None;
        }
        Some(ForceLoad {
            process: program.file_name()?.to_string_lossy().into_owned(),
            libraries: vec![bootstrap::inject(loader, &program)?.to_string_lossy().into_owned()],
        })
    }

    /// Take the game's mods out of Reloaded-II's mods folder (see [`moon_reloaded::import`]):
    /// each becomes a mod of this profile, after the current ones, enabled as in Reloaded-II.
    /// Mods already in the list are left alone. Saves the list and scans. Returns how many
    /// mods were added.
    ///
    /// # Errors
    /// Not a Reloaded-II game, Reloaded-II not set up, or a file could not be placed (the
    /// mods placed until then are kept).
    pub fn import_reloaded(&mut self) -> crate::Result<usize> {
        self.import_reloaded_with_progress(&|_| {})
    }

    /// Like [`Self::import_reloaded`], reporting each new mod and the final rescan.
    ///
    /// # Errors
    /// See [`Self::import_reloaded`].
    pub fn import_reloaded_with_progress(
        &mut self,
        progress: &(dyn Fn(super::ImportProgress) + Sync),
    ) -> crate::Result<usize> {
        let fail = |what: String| crate::Error::Invalid(what);
        if !self.instance.game.reloaded {
            return Err(fail(format!("{} is not modded through Reloaded-II", self.instance.game.name)));
        }
        let loader = self.instance.reloaded_loader().ok_or_else(|| {
            fail(
                "Reloaded-II was not found: set its folder as the mod loader folder in the instance's paths".to_owned(),
            )
        })?;
        let program = self.reloaded_program().ok_or_else(|| fail("the game has no program".to_owned()))?;
        let plan = moon_reloaded::import::plan(&loader, &program);
        self.import_loader_plan(plan.into_iter().map(|m| (m.folder, m.dir, m.enabled)), progress)
    }

    /// Whether the bootstrapper is deployed as an ASI plugin for `program`, in the game
    /// folder or by a mod's `%GAME_DIR%` folder.
    fn reloaded_asi_deployed(&self, program: &std::path::Path) -> bool {
        let game_dir = &self.instance.config.game_dir;
        // An Unreal game's program at the root starts `<name>/Binaries/Win64/<name>.exe`,
        // where its ASI loader is (Persona 3 Reload).
        let unreal = program.file_stem().map(|stem| game_dir.join(stem).join("Binaries").join("Win64"));
        let dirs = [game_dir.as_path()].into_iter().chain(program.parent()).chain(unreal.as_deref());
        bootstrap::is_deployed(dirs) || self.roots.values().flatten().any(|f| bootstrap::is_asi_rel(&f.rel))
    }
}

/// The `ModConfig.json` files of the mods installed in Reloaded-II's own `mods_dir`, read in
/// parallel: the loader finds them there, so dependencies on them are not missing.
fn own_mods(mods_dir: &std::path::Path) -> Vec<Vec<u8>> {
    discover::scan_dir(mods_dir).into_par_iter().filter_map(|p| std::fs::read(p).ok()).collect()
}

#[cfg(test)]
#[path = "reloaded_tests.rs"]
mod tests;
