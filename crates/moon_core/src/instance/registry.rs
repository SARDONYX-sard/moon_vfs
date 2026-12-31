//! Removing and renaming instances: the instance manager's commands.
//!
//! An instance's rows are its config plus three namespace trees (profiles, load orders,
//! backups), changed in one transaction. Its data folders ([`DataFolder`]) are never deleted
//! here: they may be an MO2 instance's, used in place. The instance manager deletes the ones
//! the user picks, out of those [`AppHome::own_folders`] says nothing else uses.

use std::path::PathBuf;

use crate::{
    AppHome, InstanceConfig,
    error::{Error, IoAt as _, Result},
    home::ns,
    instance::clean,
    session::validate_name,
};

/// A folder with an instance's data on the disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataFolder {
    Mods,
    /// The profiles' own INIs and saves.
    Profiles,
    Overwrite,
    Downloads,
}

impl DataFolder {
    pub const ALL: [Self; 4] = [Self::Mods, Self::Profiles, Self::Overwrite, Self::Downloads];

    /// Its path in `config`, before the variables are expanded.
    fn template(self, config: &InstanceConfig) -> &str {
        match self {
            Self::Mods => &config.mods_dir,
            Self::Profiles => &config.profiles_dir,
            Self::Overwrite => &config.overwrite_dir,
            Self::Downloads => &config.downloads_dir,
        }
    }
}

/// A data folder and where it is, e.g. `Mods` at `D:\MO2\mods`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnFolder {
    pub folder: DataFolder,
    pub path: PathBuf,
}

/// The paths that exist, with links resolved, so that they can be compared.
fn real_paths(paths: &[PathBuf]) -> Vec<PathBuf> {
    paths.iter().filter_map(|p| p.canonicalize().ok()).collect()
}

/// The namespace trees holding an instance's rows besides its config.
fn trees(name: &str) -> [String; 4] {
    [
        ns::profiles(name),
        format!("{}/{name}", ns::PLUGINS),
        format!("{}/{name}", ns::BACKUP),
        super::profile_settings::ns(name),
    ]
}

impl AppHome {
    /// The data folders of instance `name` that may be deleted with it, in the order of
    /// [`DataFolder::ALL`]. Left out is one that
    ///
    /// - does not exist;
    /// - another instance uses, or that is inside or around a folder of another instance;
    /// - holds something that is no part of it: moon_vfs's home, a game, a mod loader, one of
    ///   the user's own folders (Documents, Downloads...), or another folder of this instance,
    ///   which would go with it although it is a choice of its own.
    ///
    /// # Errors
    /// Fails on a store error.
    pub fn own_folders(&self, name: &str) -> Result<Vec<OwnFolder>> {
        let Some(config) = self.config_of(name)? else { return Ok(Vec::new()) };
        let folders = self.data_folders(name, &config);

        let mut keep: Vec<PathBuf> =
            [dirs::home_dir(), dirs::desktop_dir(), dirs::document_dir(), dirs::download_dir()]
                .into_iter()
                .flatten()
                .collect();
        keep.push(self.root().to_path_buf());
        keep.extend([config.game_dir.clone()].into_iter().chain(config.loader_dir.clone()));
        let mut others = Vec::new();
        for other in self.instance_names()?.iter().filter(|o| o.as_str() != name) {
            let Some(config) = self.config_of(other)? else { continue };
            others.extend(self.data_folders(other, &config).map(|f| f.path));
            keep.extend([config.game_dir].into_iter().chain(config.loader_dir));
        }
        let (keep, others) = (real_paths(&keep), real_paths(&others));

        let real = folders.each_ref().map(|f| f.path.canonicalize().ok());
        let is_own = |at: usize| {
            let Some(dir) = &real[at] else { return false };
            let holds_own =
                real.iter().enumerate().any(|(i, o)| i != at && o.as_ref().is_some_and(|o| o.starts_with(dir)));
            // Without a parent it is the root of a drive.
            dir.is_dir()
                && dir.parent().is_some()
                && !holds_own
                && !keep.iter().any(|k| k.starts_with(dir))
                && !others.iter().any(|o| o.starts_with(dir) || dir.starts_with(o))
        };
        let own = std::array::from_fn::<bool, 4, _>(is_own);
        Ok(folders.into_iter().zip(own).filter_map(|(folder, own)| own.then_some(folder)).collect())
    }

    fn config_of(&self, name: &str) -> Result<Option<InstanceConfig>> {
        Ok(self.store().get(ns::INSTANCE, name)?)
    }

    fn data_folders(&self, name: &str, config: &InstanceConfig) -> [OwnFolder; 4] {
        let dir = self.instance_dir(name);
        DataFolder::ALL.map(|folder| OwnFolder { folder, path: clean(&config.expand(folder.template(config), &dir)) })
    }

    /// Forget an instance: its config, profiles, load orders and backups. Its folders stay.
    ///
    /// # Errors
    /// Fails on a store error.
    pub fn remove_instance(&self, name: &str) -> Result<()> {
        self.store().batch(|b| {
            b.remove(ns::INSTANCE, name)?;
            for tree in trees(name) {
                b.clear_tree(&tree)?;
            }
            Ok(())
        })?;
        Ok(())
    }

    /// Rename an instance. Its default folder in the home moves too (mods stored there keep
    /// their place in it); folders elsewhere are not touched.
    ///
    /// # Errors
    /// Fails on an invalid or taken name, a folder that cannot be renamed, or a store error.
    pub fn rename_instance(&self, from: &str, to: &str) -> Result<()> {
        let to = validate_name(to)?;
        if to == from {
            return Ok(());
        }
        let config: crate::InstanceConfig =
            self.store().get(ns::INSTANCE, from)?.ok_or_else(|| Error::Invalid(format!("no instance `{from}`")))?;
        let (old_dir, new_dir) = (self.instance_dir(from), self.instance_dir(to));
        // A case-only rename is the same folder on Windows.
        let same = from.eq_ignore_ascii_case(to);
        if (self.store().contains(ns::INSTANCE, to)? || new_dir.exists()) && !same {
            return Err(Error::InstanceExists(to.to_owned()));
        }
        let moved = old_dir.exists();
        if moved {
            std::fs::rename(&old_dir, &new_dir).at(&old_dir)?;
        }
        let renamed = self.store().batch(|b| {
            b.remove(ns::INSTANCE, from)?;
            b.put(ns::INSTANCE, to, &config)?;
            for (old, new) in trees(from).iter().zip(trees(to)) {
                b.rename_tree(old, &new)?;
            }
            Ok(())
        });
        if let Err(e) = renamed {
            // Put the folder back: the rows still name the old instance.
            if moved {
                let _ = std::fs::rename(&new_dir, &old_dir);
            }
            return Err(e.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::DataFolder;
    use crate::{AppHome, GameDef, GameRegistry, Instance, InstanceConfig, ModList, ModMenuItem};

    #[test]
    fn instance_mode_is_migrated_and_survives_definition_changes_and_rename() {
        use crate::{InstanceMode, home::ns};
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
        let mut games = GameRegistry::default();
        let mut config = InstanceConfig::new("persona5royal", tmp.path());
        home.store().put(ns::INSTANCE, "Legacy", &config).unwrap();
        let legacy = Instance::open(&home, &games, "Legacy").unwrap();
        assert_eq!(legacy.mode(), InstanceMode::ReloadedII);
        config.mode = Some(InstanceMode::Mo2);
        let plain = Instance::create(&home, &games, "Plain", config).unwrap();
        assert!(!plain.game.reloaded);
        home.rename_instance("Legacy", "Renamed").unwrap();
        let mut def = legacy.game;
        def.reloaded = false;
        games.insert(def);
        assert!(Instance::open(&home, &games, "Renamed").unwrap().game.reloaded);
        assert_eq!(Instance::open(&home, &games, "Plain").unwrap().mode(), InstanceMode::Mo2);
        for (id, mode) in [
            ("finalfantasyxv", InstanceMode::Flagrum),
            ("judgment", InstanceMode::Parless),
            ("skyrimse", InstanceMode::Mo2),
        ] {
            Instance::create(&home, &games, id, InstanceConfig::new(id, tmp.path())).unwrap();
            assert_eq!(Instance::open(&home, &games, id).unwrap().config.mode, Some(mode));
        }
    }

    #[test]
    fn mod_menu_layouts_are_saved_per_instance() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
        let mut games = GameRegistry::default();
        games.insert(GameDef { id: "example".into(), name: "Example".into(), ..GameDef::default() });

        let config = InstanceConfig::new("example", tmp.path().join("game"));
        let mut first = Instance::create(&home, &games, "First", config.clone()).unwrap();
        Instance::create(&home, &games, "Second", config).unwrap();
        let items = vec![
            ModMenuItem::command("open_folder"),
            ModMenuItem::Submenu {
                title: "Utilities".to_owned(),
                items: vec![ModMenuItem::command("divider"), ModMenuItem::command("website")],
            },
            ModMenuItem::command("information"),
        ];
        first.set_mod_menu_layout("mod", Some(items.clone())).unwrap();
        first.set_mod_menu_layout("actions", Some(Vec::new())).unwrap();
        home.rename_instance("First", "Renamed").unwrap();

        let mut renamed = Instance::open(&home, &games, "Renamed").unwrap();
        let second = Instance::open(&home, &games, "Second").unwrap();
        assert_eq!(renamed.config.mod_menu_layout("mod"), Some(items.as_slice()));
        assert!(renamed.config.mod_menu_layout("actions").is_some_and(<[ModMenuItem]>::is_empty));
        assert_eq!(second.config.mod_menu_layout("mod"), None);

        renamed.set_mod_menu_layout("mod", None).unwrap();
        let reloaded = Instance::open(&home, &games, "Renamed").unwrap();
        assert_eq!(reloaded.config.mod_menu_layout("mod"), None);
    }

    #[test]
    fn rename_moves_every_row_and_remove_forgets_them() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
        let games = GameRegistry::default();
        let config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
        let instance = Instance::create(&home, &games, "A", config).unwrap();
        instance.create_profile("P", ModList::new()).unwrap();
        std::fs::create_dir_all(home.instance_dir("A").join("mods")).unwrap();

        home.rename_instance("A", "B").unwrap();
        assert_eq!(home.instance_names().unwrap(), ["B"]);
        let b = Instance::open(&home, &games, "B").unwrap();
        assert_eq!(b.profile_names().unwrap(), ["Default", "P"]);
        assert!(home.instance_dir("B").join("mods").is_dir());

        home.remove_instance("B").unwrap();
        assert!(home.instance_names().unwrap().is_empty());
        assert!(home.store().keys(&crate::home::ns::profiles("B")).unwrap().is_empty());
        assert!(home.instance_dir("B").is_dir(), "folders stay");
    }

    /// Which folders of `name` may go with it.
    fn own(home: &AppHome, name: &str) -> Vec<DataFolder> {
        home.own_folders(name).unwrap().iter().map(|f| f.folder).collect()
    }

    fn make_folders(base: &std::path::Path) {
        for dir in ["mods", "profiles", "overwrite", "downloads"] {
            std::fs::create_dir_all(base.join(dir)).unwrap();
        }
    }

    #[test]
    fn folders_another_instance_uses_are_not_its_own() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
        let games = GameRegistry::default();
        let shared = tmp.path().join("mo2");
        make_folders(&shared);
        for name in ["A", "B"] {
            let mut config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
            config.base_dir = Some(shared.clone());
            Instance::create(&home, &games, name, config).unwrap();
        }
        // Its own base, but the downloads of A and B.
        let mut config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
        config.downloads_dir = shared.join("downloads").display().to_string();
        Instance::create(&home, &games, "C", config).unwrap();

        assert_eq!(own(&home, "A"), [], "shared with B");
        make_folders(&home.instance_dir("C"));
        assert_eq!(own(&home, "C"), [DataFolder::Mods, DataFolder::Profiles, DataFolder::Overwrite]);

        home.remove_instance("B").unwrap();
        assert_eq!(own(&home, "A"), [DataFolder::Mods, DataFolder::Profiles, DataFolder::Overwrite]);
        home.remove_instance("C").unwrap();
        assert_eq!(own(&home, "A"), DataFolder::ALL);
    }

    #[test]
    fn a_folder_that_holds_something_else_is_not_its_own() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
        let games = GameRegistry::default();
        let base = tmp.path().join("base");
        make_folders(&base);
        std::fs::create_dir_all(base.join("downloads/game")).unwrap();
        std::fs::create_dir_all(base.join("mods/overwrite")).unwrap();

        // The mods hold the overwrite, the downloads the game; the profiles are missing.
        let mut config = InstanceConfig::new("skyrimse", base.join("downloads/game"));
        config.base_dir = Some(base);
        config.overwrite_dir = "%BASE_DIR%/mods/overwrite".into();
        config.profiles_dir = "%BASE_DIR%/none".into();
        let mut instance = Instance::create(&home, &games, "A", config).unwrap();
        assert_eq!(own(&home, "A"), [DataFolder::Overwrite]);

        // The mods folder is the one with moon_vfs's home in it.
        instance.config.mods_dir = tmp.path().display().to_string();
        instance.save().unwrap();
        assert!(!own(&home, "A").contains(&DataFolder::Mods));
    }
}
