//! An instance: one game with its mods, profiles and overwrite directory.
//!
//! The configuration and the profiles' mod lists are rows of the home's store; the data
//! directories keep MO2's layout (`mods/<name>/`, `overwrite/`), so MO2 and this manager can
//! work on the same mods (see `mo2`).

mod auto;
pub mod config;
mod forced;
mod game_paths;
mod profile;
mod profile_settings;
mod registry;
mod relocate;

use std::path::{Path, PathBuf};

pub use self::{
    auto::{GameCandidate, SteamCandidate, steam_candidates, supported_candidates},
    config::{Executable, InstanceConfig, InstanceMode, ModMenuItem, ProcessPriority},
    forced::{ForcedByProfile, ForcedLibraries, LibraryRule, ProgramLibraries},
    game_paths::{PATH_VARIABLES, wildcard},
    profile::Profile,
    profile_settings::ProfileSettings,
    registry::{DataFolder, OwnFolder},
};
use crate::{
    AppHome, GameDef, GameRegistry, ModList,
    error::{Error, IoAt as _, Result},
    home::ns,
};

/// Placeholder for the user's documents directory in a game's data directory.
const DOCUMENTS: &str = "%DOCUMENTS%";
/// A Reloaded-II game's mods folder below the instance when Reloaded-II is not set up.
const FLAGRUM_BUILD: &str = "flagrum_build";
const RELOADED_MODS: &str = "reloaded_mods";

/// The user's documents directory (Bethesda games keep INIs and saves in `My Games` there).
pub fn documents_dir() -> Option<PathBuf> {
    dirs::document_dir()
}

#[derive(Debug, Clone)]
pub struct Instance {
    name: String,
    /// `<home>/instances/<name>`: the default base directory.
    dir: PathBuf,
    pub config: InstanceConfig,
    pub game: GameDef,
    store: moon_store::Store,
    /// Store namespace of this instance's profiles.
    profiles_ns: String,
}

impl Instance {
    /// Create a new instance. Profiles already in its profiles directory (MO2's `modlist.txt`)
    /// are copied; without any, the selected profile starts empty. Creates no directory.
    ///
    /// # Errors
    /// Fails when the name is taken, the game is unknown, or a directory cannot be created.
    pub fn create(home: &AppHome, games: &GameRegistry, name: &str, config: InstanceConfig) -> Result<Self> {
        if home.store().contains(ns::INSTANCE, name)? {
            return Err(Error::InstanceExists(name.to_owned()));
        }
        let game = games.get(&config.game).cloned().ok_or_else(|| Error::UnknownGame(config.game.clone()))?;
        let mut instance = Self::with(home, name, config, game);
        // No directory is created here: the data usually goes to another drive, chosen later.
        // Each directory is created when something is first written to it (install, launch).
        if instance.adopt_mo2_profiles()?.is_empty() {
            let profile = instance.config.selected_profile.clone();
            instance.create_profile(&profile, ModList::new())?;
        }
        instance.save()?;
        Ok(instance)
    }

    /// Open an instance of the home.
    ///
    /// # Errors
    /// Fails when the instance file is missing or invalid, or its game is unknown.
    pub fn open(home: &AppHome, games: &GameRegistry, name: &str) -> Result<Self> {
        let config: InstanceConfig =
            home.store().get(ns::INSTANCE, name)?.ok_or_else(|| Error::Invalid(format!("no instance `{name}`")))?;
        let game = games.get(&config.game).cloned().ok_or_else(|| Error::UnknownGame(config.game.clone()))?;
        let legacy = config.mode.is_none();
        let instance = Self::with(home, name, config, game);
        if legacy {
            instance.save()?;
        }
        Ok(instance)
    }

    /// The game program of instance `name`, read without opening the instance (its icon in
    /// the instance list): the game's own program, else the first program of its Run list,
    /// whichever is on disk. Script-extender loaders often come first in the Run list and
    /// carry no icon, and a library moved to another drive leaves the list's paths stale:
    /// the game's program, found from the game folder, avoids both. `None` when the
    /// instance or its game is unknown, or no program is on disk.
    pub fn program_of(home: &AppHome, games: &GameRegistry, name: &str) -> Option<PathBuf> {
        let config: InstanceConfig = home.store().get(ns::INSTANCE, name).ok()??;
        let game = games.get(&config.game)?.clone();
        let own = game.program(&config.game_dir);
        let instance = Self::with(home, name, config, game);
        let listed = instance.config.executables.iter().map(|e| instance.expand(&e.binary));
        own.into_iter().chain(listed).find(|p| p.is_file())
    }

    /// The Nexus site name of instance `name`'s game, read without opening the instance (to
    /// send a download to the instance of its game). `None`: unknown.
    pub fn nexus_domain_of(home: &AppHome, games: &GameRegistry, name: &str) -> Option<String> {
        let config: InstanceConfig = home.store().get(ns::INSTANCE, name).ok()??;
        games.get(&config.game).map(|g| g.nexus_domain.clone()).filter(|d| !d.is_empty())
    }

    fn with(home: &AppHome, name: &str, mut config: InstanceConfig, mut game: GameDef) -> Self {
        config.mode.get_or_insert_with(|| InstanceMode::for_game(&game)).apply(&mut game);
        Self {
            name: name.to_owned(),
            dir: home.instance_dir(name),
            config,
            game,
            store: home.store().clone(),
            profiles_ns: ns::profiles(name),
        }
    }

    pub fn mode(&self) -> InstanceMode {
        self.config.mode.unwrap_or_else(|| InstanceMode::for_game(&self.game))
    }

    /// Refresh game metadata while retaining this instance's loader.
    pub fn update_game(&mut self, mut game: GameDef) {
        self.mode().apply(&mut game);
        self.game = game;
    }

    /// Store the configuration.
    ///
    /// # Errors
    /// Fails on a store error.
    pub fn save(&self) -> Result<()> {
        Ok(self.store.put(ns::INSTANCE, &self.name, &self.config)?)
    }

    /// Save a context-menu layout for this instance. `None` restores its default.
    ///
    /// # Errors
    /// Fails on a store error and restores the previous layout.
    pub fn set_mod_menu_layout(&mut self, menu: &str, layout: Option<Vec<ModMenuItem>>) -> Result<()> {
        let layouts = &mut self.config.mod_menu_layouts;
        let before = match layout {
            Some(items) => layouts.insert(menu.to_owned(), items),
            None => layouts.remove(menu),
        };

        if let Err(error) = self.save() {
            let layouts = &mut self.config.mod_menu_layouts;
            if let Some(items) = before {
                layouts.insert(menu.to_owned(), items);
            } else {
                layouts.remove(menu);
            }
            return Err(error);
        }
        Ok(())
    }

    /// Save several menu layouts together, leaving unrelated settings untouched.
    ///
    /// # Errors
    /// save failed
    pub fn set_mod_menu_layouts(&mut self, layouts: &[(&str, Option<Vec<ModMenuItem>>)]) -> Result<()> {
        let before = self.config.mod_menu_layouts.clone();
        for (key, items) in layouts {
            if let Some(items) = items {
                self.config.mod_menu_layouts.insert((*key).to_owned(), items.clone());
            } else {
                self.config.mod_menu_layouts.remove(*key);
            }
        }
        if let Err(error) = self.save() {
            self.config.mod_menu_layouts = before;
            return Err(error);
        }
        Ok(())
    }

    /// The home's store (for per-instance rows such as plugin orders).
    pub const fn store(&self) -> &moon_store::Store {
        &self.store
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn expand(&self, template: &str) -> PathBuf {
        self.config.expand(template, &self.dir)
    }

    pub fn mods_dir(&self) -> PathBuf {
        self.expand(&self.config.mods_dir)
    }

    pub fn profiles_dir(&self) -> PathBuf {
        self.expand(&self.config.profiles_dir)
    }

    pub fn overwrite_dir(&self) -> PathBuf {
        self.expand(&self.config.overwrite_dir)
    }

    pub fn downloads_dir(&self) -> PathBuf {
        self.expand(&self.config.downloads_dir)
    }

    /// The directory the game reads mods from: what the VFS overlays.
    ///
    /// Usually below the game directory; some games read mods from the user's documents
    /// (`%DOCUMENTS%/...` in the game definition, as in MO2).
    ///
    /// `.` and `..` are resolved: MO2 plugins whose game path is the executable's folder
    /// reach the data with `%GAME_PATH%/../../..` (Kingdom Hearts III), and usvfs takes a
    /// `..` in a link target as a folder of that name, so nothing would be overlaid.
    pub fn target_dir(&self) -> PathBuf {
        // Reloaded-II reads mods from its own folder (`ReloadedII.json`), unless the instance
        // names another; without Reloaded-II set up, a folder of the instance.
        if self.game.reloaded && self.config.data_dir.is_none() {
            return self
                .reloaded_loader()
                .map_or_else(|| self.dir.join(RELOADED_MODS), |loader| clean(&loader.mods_dir));
        }
        let data = self.config.data_dir.as_deref().unwrap_or(&self.game.data_dir);
        if let Some(rest) = data.strip_prefix(DOCUMENTS)
            && let Some(docs) = dirs::document_dir()
        {
            return clean(&docs.join(rest.trim_start_matches('/')));
        }
        if data.is_empty() { clean(&self.config.game_dir) } else { clean(&self.config.game_dir.join(data)) }
    }

    /// Reloaded-II's configuration for this instance: from the instance's loader folder when
    /// set, else the one set up on this machine.
    pub fn reloaded_loader(&self) -> Option<std::sync::Arc<moon_reloaded::LoaderConfig>> {
        match &self.config.loader_dir {
            Some(dir) => moon_reloaded::LoaderConfig::from_dir(dir).map(std::sync::Arc::new),
            None => moon_reloaded::LoaderConfig::load().or_else(|| {
                // Reloaded-II never set up here: the loader shipped with moon_vfs, configured
                // on first use.
                let bundle = moon_reloaded::bundle::Bundle::next_to_exe()?;
                bundle.ensure_user_config().ok()?;
                moon_reloaded::LoaderConfig::load()
            }),
        }
    }

    /// Flagrum's folder for this instance: the instance's loader folder when set (a Flagrum
    /// data folder, with its `earc` folder), else Flagrum's own on this machine.
    pub fn flagrum_dir(&self) -> Option<moon_flagrum::FlagrumDir> {
        match &self.config.loader_dir {
            Some(dir) => moon_flagrum::FlagrumDir::at(dir),
            None => moon_flagrum::FlagrumDir::locate(),
        }
    }

    /// Where a Flagrum game's mods are built for runs (see `session::flagrum`); the VFS
    /// shows it over the game's `datas` folder.
    pub fn flagrum_build_dir(&self) -> PathBuf {
        self.dir.join(FLAGRUM_BUILD)
    }

    /// The program's folder of a Parless game, where Parless and its MLO are (the folder above
    /// its mods folder); `None` for other games.
    pub fn parless_dir(&self) -> Option<PathBuf> {
        let target = self.target_dir();
        self.game.parless.then(|| target.parent()?.parent().map(Path::to_path_buf)).flatten()
    }

    /// Directory names in the mods directory, sorted case-insensitively; archives being
    /// installed are left out.
    ///
    /// # Errors
    /// Fails when the mods directory cannot be listed.
    pub fn installed_mods(&self) -> Result<Vec<String>> {
        let mut names = list_dirs(&self.mods_dir())?;
        names.retain(|n| !n.starts_with(crate::install::TMP_PREFIX) && !n.starts_with(crate::mod_edit::WORK_PREFIX));
        Ok(names)
    }

    /// Copy the MO2 profiles (`<profiles dir>/<name>/modlist.txt`) into the store, replacing
    /// the profiles of the same names; returns their names.
    ///
    /// # Errors
    /// Fails when a profile cannot be stored.
    pub fn import_mo2_profiles(&self) -> Result<Vec<String>> {
        crate::mo2::import_profiles(self)
    }

    /// [`Self::import_mo2_profiles`] for a profiles directory just chosen (a new instance, or
    /// its paths changed): when the MO2 profiles found do not include the selected one, the
    /// first of them is selected, so the instance opens on MO2's data and not on an empty
    /// profile. The configuration is not saved.
    ///
    /// # Errors
    /// See [`Self::import_mo2_profiles`].
    pub fn adopt_mo2_profiles(&mut self) -> Result<Vec<String>> {
        let found = self.import_mo2_profiles()?;
        if !found.contains(&self.config.selected_profile)
            && let Some(first) = found.iter().min_by_key(|n| n.to_lowercase())
        {
            first.clone_into(&mut self.config.selected_profile);
        }
        Ok(found)
    }

    /// Profile names, sorted case-insensitively.
    ///
    /// # Errors
    /// Fails on a store error.
    pub fn profile_names(&self) -> Result<Vec<String>> {
        let mut names = self.store.keys(&self.profiles_ns)?;
        names.sort_by_cached_key(|n| n.to_lowercase());
        Ok(names)
    }

    /// Load a profile and reconcile it with the installed mods.
    ///
    /// # Errors
    /// Fails when the profile does not exist or cannot be read.
    pub fn load_profile(&self, name: &str) -> Result<Profile> {
        let mods = Profile::read(&self.store, &self.profiles_ns, name)?
            .ok_or_else(|| Error::UnknownProfile(name.to_owned()))?;
        let mut profile = self.profile(name, mods);
        let installed = self.installed_mods()?;
        profile.mods.reconcile(installed.iter().map(String::as_str));
        Ok(profile)
    }

    /// Create (or replace) a profile with `mods`, reconciled with the installed mods.
    /// An empty list gives every installed mod, disabled.
    ///
    /// # Errors
    /// Fails when the mods directory cannot be listed or the store written.
    pub fn create_profile(&self, name: &str, mods: ModList) -> Result<Profile> {
        let mut profile = self.profile(name, mods);
        profile.mods.reconcile(self.installed_mods()?.iter().map(String::as_str));
        profile.save()?;
        Ok(profile)
    }

    /// Copy a profile under a new name.
    ///
    /// # Errors
    /// Fails when the source does not exist, the name is invalid or taken, or on a store error.
    pub fn copy_profile(&self, from: &str, to: &str) -> Result<Profile> {
        let to = crate::session::validate_name(to)?;
        self.ensure_free(to)?;
        let mods = Profile::read(&self.store, &self.profiles_ns, from)?
            .ok_or_else(|| Error::UnknownProfile(from.to_owned()))?;
        let profile = self.create_profile(to, mods)?;
        // MO2 copies the profile folder, `settings.ini` included.
        self.copy_profile_settings(from, to)?;
        Ok(profile)
    }

    /// Rename a profile (keeps `selected_profile` pointing at it).
    ///
    /// # Errors
    /// See [`Self::copy_profile`].
    pub fn rename_profile(&mut self, from: &str, to: &str) -> Result<()> {
        self.copy_profile(from, to)?;
        self.store.remove(&self.profiles_ns, from)?;
        self.remove_profile_settings(from)?;
        self.retarget_order_from(from, Some(to.trim()))?;
        if self.config.selected_profile == from {
            to.trim().clone_into(&mut self.config.selected_profile);
            self.save()?;
        }
        Ok(())
    }

    /// Delete a profile. The last one cannot be deleted: an instance always has a profile.
    ///
    /// # Errors
    /// Fails for the last profile or on a store error.
    pub fn remove_profile(&self, name: &str) -> Result<()> {
        if self.profile_names()?.len() <= 1 {
            return Err(Error::Invalid("the last profile cannot be deleted".into()));
        }
        self.store.remove(&self.profiles_ns, name)?;
        self.remove_profile_settings(name)?;
        self.retarget_order_from(name, None)?;
        Ok(())
    }

    fn ensure_free(&self, name: &str) -> Result<()> {
        if self.store.contains(&self.profiles_ns, name)? {
            return Err(Error::Invalid(format!("profile `{name}` already exists")));
        }
        Ok(())
    }

    pub(crate) fn profile(&self, name: &str, mods: ModList) -> Profile {
        Profile::new(
            name.to_owned(),
            self.profiles_dir().join(name),
            mods,
            self.store.clone(),
            self.profiles_ns.clone(),
        )
    }
}

/// `path` with `.` and `..` resolved by name, without touching the disk (the folder may not
/// exist yet). A `..` above the root is dropped, as Windows does.
fn clean(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !out.has_root() {
                    out.push(part); // a relative path that starts above itself
                }
            }
            _ => out.push(part),
        }
    }
    out
}

/// Subdirectory names of `dir`; a missing directory has none.
fn list_dirs(dir: &Path) -> Result<Vec<String>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).at(dir),
    };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    // Cached key: one lowercase copy per name, not one per comparison.
    names.sort_by_cached_key(|n| n.to_lowercase());
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::config::Executable;

    #[test]
    fn a_data_path_above_the_game_path_is_resolved() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
        let games = GameRegistry::default();
        // Kingdom Hearts III in MO2: the game path is the executable's folder.
        let root = tmp.path().join("KINGDOM HEARTS III");
        let mut config = InstanceConfig::new("skyrimse", root.join("KINGDOM HEARTS III/Binaries/Win64"));
        config.data_dir = Some("../../..".into());
        let instance = Instance::create(&home, &games, "KH3", config).unwrap();
        assert_eq!(instance.target_dir(), root);
        assert!(!instance.target_dir().components().any(|c| c == std::path::Component::ParentDir));
    }

    #[test]
    fn clean_keeps_what_it_cannot_resolve() {
        assert_eq!(clean(Path::new("a/./b/../c")), Path::new("a/c"));
        assert_eq!(clean(Path::new("../a")), Path::new("../a"));
        assert_eq!(clean(Path::new("/a/../../b")), Path::new("/b"));
    }

    #[test]
    fn the_instance_icon_comes_from_a_program_on_disk_the_game_first() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
        let games = GameRegistry::default();
        let game_dir = tmp.path().join("game");
        let mut config = InstanceConfig::new("skyrimse", &game_dir);
        // A loader first in the Run list, as MO2 imports have it; and a stale path.
        let loader = game_dir.join("loader.exe");
        config.executables = vec![
            Executable { title: "Loader".into(), binary: loader.display().to_string(), ..Executable::default() },
            Executable { title: "Old".into(), binary: "Z:/gone/game.exe".into(), ..Executable::default() },
        ];
        Instance::create(&home, &games, "A", config).unwrap();
        std::fs::create_dir_all(&game_dir).unwrap();
        assert_eq!(Instance::program_of(&home, &games, "A"), None, "nothing on disk");

        std::fs::write(&loader, b"").unwrap();
        assert_eq!(Instance::program_of(&home, &games, "A"), Some(loader));
        let own = games.get("skyrimse").unwrap().program(&game_dir).unwrap();
        std::fs::write(&own, b"").unwrap();
        assert_eq!(Instance::program_of(&home, &games, "A"), Some(own));
    }
}
