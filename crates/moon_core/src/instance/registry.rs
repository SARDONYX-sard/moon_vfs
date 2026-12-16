//! Removing and renaming instances: the instance manager's commands.
//!
//! An instance's rows are its config plus three namespace trees (profiles, load orders,
//! backups), changed in one transaction. Its data folders (mods, downloads, overwrite) are
//! never deleted here: they may be an MO2 instance's, used in place. The instance manager
//! may move the mods folder to the recycle bin on request, only when [`AppHome::own_mods_dir`]
//! says no other instance uses it.

use std::path::{Path, PathBuf};

use crate::{
    AppHome, InstanceConfig,
    error::{Error, IoAt as _, Result},
    home::ns,
    session::validate_name,
};

/// The namespace trees holding an instance's rows besides its config.
fn trees(name: &str) -> [String; 3] {
    [ns::profiles(name), format!("{}/{name}", ns::PLUGINS), format!("{}/{name}", ns::BACKUP)]
}

impl AppHome {
    /// The mods folder of instance `name` when it may be thrown away with the instance:
    /// `None` when it does not exist, another instance uses it (or a folder inside it, or
    /// holds it), or it holds the home or the game.
    ///
    /// # Errors
    /// Fails on a store error.
    pub fn own_mods_dir(&self, name: &str) -> Result<Option<PathBuf>> {
        let Some(mods) = self.mods_dir_of(name)? else { return Ok(None) };
        let Ok(mods) = mods.canonicalize() else { return Ok(None) };
        // A drive root or a folder holding the home or the game is never "the mods".
        let holds = |other: &Path| other.canonicalize().is_ok_and(|o| o.starts_with(&mods));
        let config: Option<InstanceConfig> = self.store().get(ns::INSTANCE, name)?;
        if mods.parent().is_none() || holds(self.root()) || config.is_some_and(|c| holds(&c.game_dir)) {
            return Ok(None);
        }
        for other in self.instance_names()?.iter().filter(|o| o.as_str() != name) {
            let Some(dir) = self.mods_dir_of(other)? else { continue };
            if dir.canonicalize().is_ok_and(|d| d.starts_with(&mods) || mods.starts_with(&d)) {
                return Ok(None);
            }
        }
        Ok(Some(mods))
    }

    fn mods_dir_of(&self, name: &str) -> Result<Option<PathBuf>> {
        let config: Option<InstanceConfig> = self.store().get(ns::INSTANCE, name)?;
        Ok(config.map(|c| c.expand(&c.mods_dir, &self.instance_dir(name))))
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

    #[test]
    fn a_mods_folder_another_instance_uses_is_not_its_own() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
        let games = GameRegistry::default();
        let shared = tmp.path().join("mo2");
        std::fs::create_dir_all(shared.join("mods")).unwrap();
        for name in ["A", "B"] {
            let mut config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
            config.base_dir = Some(shared.clone());
            Instance::create(&home, &games, name, config).unwrap();
        }
        let config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
        Instance::create(&home, &games, "C", config).unwrap();

        assert_eq!(home.own_mods_dir("A").unwrap(), None, "shared with B");
        assert_eq!(home.own_mods_dir("C").unwrap(), None, "no folder yet");
        std::fs::create_dir_all(home.instance_dir("C").join("mods")).unwrap();
        let own = home.own_mods_dir("C").unwrap().unwrap();
        assert!(own.ends_with("mods"));
    }
}
