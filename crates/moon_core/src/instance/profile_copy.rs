//! Copying and renaming a profile. As in MO2, where a profile is a folder, everything of it goes
//! along: the files of its folder (game INIs, saves, any other file) and what the store keeps
//! instead of MO2's files (mod list, load order, options, backups).

use std::path::Path;

use moon_store::Batch;

use super::{Instance, Profile, profile_settings};
use crate::{
    error::{Error, IoAt as _, Result},
    home::ns,
    session::validate_name,
};

impl Instance {
    /// Copy a profile under a new name, with every file of its folder.
    ///
    /// # Errors
    /// Fails when the source does not exist, the name is invalid or taken, the new folder
    /// already has files, a file cannot be copied, or on a store error. Nothing is left behind.
    pub fn copy_profile(&self, from: &str, to: &str) -> Result<Profile> {
        let to = self.new_profile_name(from, to)?;
        let (old_dir, new_dir) = (self.profiles_dir().join(from), self.profiles_dir().join(to));
        clear_the_way(&new_dir)?;
        let has_folder = old_dir.is_dir();
        if has_folder && let Err(e) = crate::copy_dir(&old_dir, &new_dir) {
            // Only what was copied just now: there was no such folder before.
            let _ = std::fs::remove_dir_all(&new_dir);
            return Err(e);
        }
        if let Err(e) = self.store().batch(|b| self.copy_profile_rows(b, from, to)) {
            if has_folder {
                let _ = std::fs::remove_dir_all(&new_dir);
            }
            return Err(e.into());
        }
        self.load_profile(to)
    }

    /// Rename a profile and its folder (keeps `selected_profile` pointing at it).
    ///
    /// # Errors
    /// See [`Self::copy_profile`]; also when a file of the folder is in use.
    pub fn rename_profile(&mut self, from: &str, to: &str) -> Result<()> {
        let to = self.new_profile_name(from, to)?;
        let (old_dir, new_dir) = (self.profiles_dir().join(from), self.profiles_dir().join(to));
        // A rename of the case only: the same folder on Windows.
        if !from.eq_ignore_ascii_case(to) {
            clear_the_way(&new_dir)?;
        }
        let moved = old_dir.is_dir();
        if moved {
            std::fs::rename(&old_dir, &new_dir).at(&old_dir)?;
        }
        let renamed = self.store().batch(|b| {
            self.copy_profile_rows(b, from, to)?;
            for ns in self.profile_row_namespaces() {
                b.remove(&ns, from)?;
            }
            b.clear_tree(&self.profile_backups(from)).map(drop)
        });
        if let Err(e) = renamed {
            // Put the folder back: the rows still name the old profile.
            if moved {
                let _ = std::fs::rename(&new_dir, &old_dir);
            }
            return Err(e.into());
        }
        self.retarget_order_from(from, Some(to))?;
        if self.config.selected_profile == from {
            to.clone_into(&mut self.config.selected_profile);
            self.save()?;
        }
        Ok(())
    }

    /// `to` checked as the name of a new profile made from `from`.
    fn new_profile_name<'a>(&self, from: &str, to: &'a str) -> Result<&'a str> {
        let to = validate_name(to)?;
        if self.store().contains(&self.profiles_ns, to)? {
            return Err(Error::Invalid(format!("profile `{to}` already exists")));
        }
        if !self.store().contains(&self.profiles_ns, from)? {
            return Err(Error::UnknownProfile(from.to_owned()));
        }
        Ok(to)
    }

    /// The namespaces with one row per profile.
    fn profile_row_namespaces(&self) -> [String; 3] {
        [self.profiles_ns.clone(), format!("{}/{}", ns::PLUGINS, self.name()), profile_settings::ns(self.name())]
    }

    fn profile_backups(&self, profile: &str) -> String {
        format!("{}/{}/{profile}", ns::BACKUP, self.name())
    }

    /// Rows a deleted profile of the name `to` left are replaced.
    fn copy_profile_rows(&self, b: &Batch<'_>, from: &str, to: &str) -> moon_store::Result<()> {
        for ns in self.profile_row_namespaces() {
            b.copy(&ns, from, to)?;
        }
        b.copy_tree(&self.profile_backups(from), &self.profile_backups(to))
    }
}

/// Make sure a profile folder can be made at `dir`. A deleted profile leaves its folder, which
/// may hold saves: that is never overwritten or mixed with another profile's files.
fn clear_the_way(dir: &Path) -> Result<()> {
    // Removes an empty folder only.
    if dir.exists() && std::fs::remove_dir(dir).is_err() {
        return Err(Error::Invalid(format!("the folder {} already exists and has files", dir.display())));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use crate::{AppHome, GameRegistry, Instance, ModList, instance::InstanceConfig, instance::ProfileSettings};

    fn setup() -> (tempfile::TempDir, Instance) {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
        let config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
        let instance = Instance::create(&home, &GameRegistry::default(), "I", config).unwrap();
        instance.create_profile("P", ModList::new()).unwrap();
        let settings = ProfileSettings { local_inis: true, ..Default::default() };
        instance.save_profile_settings("P", &settings).unwrap();
        for file in FILES {
            let path = instance.profiles_dir().join("P").join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, file).unwrap();
        }
        instance.store().put("plugins/I", "P", "order").unwrap();
        instance.store().put("backup/I/P/mods", "1", "backup").unwrap();
        (tmp, instance)
    }

    const FILES: [&str; 4] = ["SkyrimPrefs.ini", "settings.ini", "saves/a.ess", "notes/my.txt"];

    fn is_whole(instance: &Instance, profile: &str) -> bool {
        let dir = instance.profiles_dir().join(profile);
        let has = |ns: &str, key: &str| instance.store().contains(ns, key).unwrap();
        FILES.iter().all(|f| fs::read_to_string(dir.join(f)).is_ok_and(|text| text == *f))
            && has("profile/I", profile)
            && has("plugins/I", profile)
            && has(&format!("backup/I/{profile}/mods"), "1")
            && instance.profile_settings(profile).unwrap().local_inis
    }

    #[test]
    fn a_copy_has_everything_of_the_profile() {
        let (_tmp, instance) = setup();
        instance.copy_profile("P", "Q").unwrap();
        assert!(is_whole(&instance, "P") && is_whole(&instance, "Q"));
    }

    #[test]
    fn a_rename_takes_everything_along() {
        let (_tmp, mut instance) = setup();
        instance.rename_profile("P", "Q").unwrap();
        assert!(is_whole(&instance, "Q"));
        assert!(!instance.profiles_dir().join("P").exists());
        assert!(!instance.store().contains("plugins/I", "P").unwrap());
        assert!(!instance.store().contains("backup/I/P/mods", "1").unwrap());

        instance.rename_profile("Q", "q").unwrap();
        assert!(is_whole(&instance, "q"));
    }

    #[test]
    fn files_of_a_deleted_profile_are_not_touched() {
        let (_tmp, mut instance) = setup();
        let left = instance.profiles_dir().join("Q/saves/old.ess");
        fs::create_dir_all(left.parent().unwrap()).unwrap();
        fs::write(&left, "old").unwrap();
        assert!(instance.copy_profile("P", "Q").is_err());
        assert!(instance.rename_profile("P", "Q").is_err());
        assert!(is_whole(&instance, "P"));
        assert_eq!(fs::read_to_string(&left).unwrap(), "old");
        assert!(!instance.store().contains("profile/I", "Q").unwrap());
    }
}
