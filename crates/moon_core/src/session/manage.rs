//! Editing mods on disk: create, add separators, rename, remove, edit `meta.ini`.
//!
//! Every operation changes the directory first and the list second, then saves the list: if
//! the disk part fails, the list still matches the disk.

use crate::{
    Disposal, ModId, ModKind, ModMeta, Session, Side,
    error::{Error, IoAt as _, Result},
    mod_list::SEPARATOR_SUFFIX,
};

/// Characters Windows refuses in file names; refused everywhere so instances stay portable.
const FORBIDDEN: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

/// Check a mod name typed by the user.
///
/// # Errors
/// Empty names, names Windows cannot store, and `.`/`..`.
pub fn validate_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() || name == "." || name == ".." || name.ends_with('.') {
        return Err(Error::Invalid(format!("`{name}` is not a valid name")));
    }
    if let Some(c) = name.chars().find(|c| FORBIDDEN.contains(c) || c.is_control()) {
        return Err(Error::Invalid(format!("a name cannot contain `{c}`")));
    }
    Ok(name)
}

impl Session {
    /// Create an empty mod (disabled) next to `near`, or with the highest priority.
    ///
    /// # Errors
    /// Fails on an invalid or taken name, or when the directory cannot be created.
    pub fn create_mod(&mut self, name: &str, near: Option<(ModId, Side)>) -> Result<ModId> {
        self.add_dir(name, ModKind::Regular, near)
    }

    /// Create a separator next to `near`, or with the highest priority.
    ///
    /// # Errors
    /// See [`Self::create_mod`].
    pub fn create_separator(&mut self, name: &str, near: Option<(ModId, Side)>) -> Result<ModId> {
        self.add_dir(name, ModKind::Separator, near)
    }

    fn add_dir(&mut self, name: &str, kind: ModKind, near: Option<(ModId, Side)>) -> Result<ModId> {
        let name = validate_name(name)?;
        let dir_name = if kind == ModKind::Separator { format!("{name}{SEPARATOR_SUFFIX}") } else { name.to_owned() };
        let dir = self.mod_dir(&dir_name);
        if dir.exists() || self.mods().find(&dir_name).is_some() {
            return Err(Error::Invalid(format!("`{name}` already exists")));
        }
        std::fs::create_dir_all(&dir).at(&dir)?;
        let id = self.edit(|list| {
            let id = list.push(name, false, kind);
            if let Some((target, side)) = near {
                list.move_relative(&[id], target, side);
            }
            id
        });
        self.rescan(id);
        self.save()?;
        Ok(id)
    }

    /// Rename a mod or separator (its directory, and the list entry).
    ///
    /// # Errors
    /// Fails on an invalid or taken name, or when the directory cannot be renamed.
    pub fn rename_mod(&mut self, id: ModId, new_name: &str) -> Result<()> {
        let new_name = validate_name(new_name)?;
        let Some(entry) = self.mods().get(id) else { return Ok(()) };
        if entry.kind == ModKind::Foreign {
            return Err(Error::Invalid("this entry is not a mod directory".into()));
        }
        let suffix = if entry.kind == ModKind::Separator { SEPARATOR_SUFFIX } else { "" };
        let from = self.mod_dir(&entry.dir_name());
        let to = self.mod_dir(&format!("{new_name}{suffix}"));
        // A case-only rename is the same directory on Windows: allowed, `rename` handles it.
        if to.exists() && !from.to_string_lossy().eq_ignore_ascii_case(&to.to_string_lossy()) {
            return Err(Error::Invalid(format!("`{new_name}` already exists")));
        }
        let (old_name, kind) = (entry.name.clone(), entry.kind);
        std::fs::rename(&from, &to).at(&from)?;
        self.edit(|list| {
            if let Some(entry) = list.get_mut(id) {
                new_name.clone_into(&mut entry.name);
            }
        });
        self.save()?;
        self.instance.rename_in_profiles(&old_name, new_name, kind, &self.profile.name)
    }

    /// Remove mod directories from the disk and drop the mods from the list. Returns how many
    /// were removed. Foreign entries (the game's own content) are skipped.
    ///
    /// # Errors
    /// Fails when a directory cannot be removed; the mods before it are removed, the rest stay.
    pub fn remove_mods(&mut self, ids: &[ModId], how: Disposal) -> Result<usize> {
        let mut removed = Vec::with_capacity(ids.len());
        let mut result = Ok(());
        for &id in ids {
            let Some(entry) = self.mods().get(id) else { continue };
            if entry.kind == ModKind::Foreign {
                continue;
            }
            let dir = self.mod_dir(&entry.dir_name());
            if dir.exists()
                && let Err(e) = how.remove(&dir)
            {
                result = Err(e);
                break;
            }
            removed.push(id);
        }
        let count = self.edit(|list| list.remove(&removed));
        let plugins: Vec<String> = removed.iter().flat_map(|&id| self.plugins_of(id)).cloned().collect();
        for id in &removed {
            self.forget(*id);
        }
        self.save()?;
        self.forget_plugins_gone(plugins)?;
        result.map(|()| count)
    }

    /// What "remove with its mods" takes: every separator in `ids`, each followed by the regular
    /// mods of its group. Foreign entries stay, as nothing can remove them.
    pub fn with_groups(&self, ids: &[ModId]) -> Vec<ModId> {
        let entries = self.mods().entries();
        let mut all = Vec::with_capacity(ids.len());
        for &id in ids {
            let Some(group) = self.mods().separator_group(id) else { continue };
            all.push(id);
            all.extend(entries[group].iter().filter(|e| e.kind == ModKind::Regular).map(|e| e.id));
        }
        all
    }

    /// Add a mod that was just installed into the mods directory (see `install`), disabled
    /// and with the highest priority; a reinstalled mod keeps its place and state.
    ///
    /// # Errors
    /// Fails when the list cannot be saved.
    pub fn add_installed(&mut self, name: &str) -> Result<ModId> {
        let id = match self.mods().find(name) {
            Some(entry) => entry.id,
            None => self.edit(|list| list.push(name, false, ModKind::Regular)),
        };
        // Of the version it replaces: the new one may do without some.
        let before = self.plugins_of(id).to_vec();
        self.rescan(id);
        self.save()?;
        self.forget_plugins_gone(before)?;
        Ok(id)
    }

    /// Write a mod's `meta.ini` and keep the new values.
    ///
    /// # Errors
    /// Fails when the file cannot be written.
    pub fn set_meta(&mut self, id: ModId, meta: ModMeta) -> Result<()> {
        let Some(entry) = self.mods().get(id) else { return Ok(()) };
        meta.write(&self.mod_dir(&entry.dir_name()))?;
        self.metas.insert(id, meta);
        Ok(())
    }

    /// Record what an update check found, by Nexus mod id (MO2's `newestVersion`). Returns
    /// the mods with an update.
    ///
    /// # Errors
    /// Fails when a `meta.ini` cannot be written.
    pub fn set_newest_versions(&mut self, found: &[(u64, String)]) -> Result<Vec<ModId>> {
        let found: rustc_hash::FxHashMap<u64, &str> = found.iter().map(|(id, v)| (*id, v.as_str())).collect();
        let changes: Vec<(ModId, ModMeta)> = self
            .metas
            .iter()
            .filter_map(|(&id, meta)| {
                let newest = *found.get(&meta.nexus_id?)?;
                (meta.newest_version != newest)
                    .then(|| (id, ModMeta { newest_version: newest.to_owned(), ..meta.clone() }))
            })
            .collect();
        for (id, meta) in changes {
            self.set_meta(id, meta)?;
        }
        Ok(self.metas.iter().filter(|(_, m)| m.update_available()).map(|(&id, _)| id).collect())
    }

    pub(super) fn forget(&mut self, id: ModId) {
        self.scans.remove(&id);
        self.contents.remove(&id);
        self.roots.remove(&id);
        self.metas.remove(&id);
        self.plugin_state.by_mod.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use crate::{AppHome, Disposal, GameRegistry, Instance, InstanceConfig, ModKind, Session, Side};

    #[test]
    fn create_rename_and_place() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join("h")).unwrap();
        let mut config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
        config.base_dir = Some(tmp.path().join("data"));
        let instance = Instance::create(&home, &GameRegistry::default(), "I", config).unwrap();
        let mut s = Session::open(instance, "Default").unwrap();

        let a = s.create_mod("A", None).unwrap();
        let sep = s.create_separator("Group", Some((a, Side::Before))).unwrap();
        assert!(s.mod_dir("Group_separator").is_dir());
        assert_eq!(s.mods().entries()[0].kind, ModKind::Separator);
        assert!(s.create_mod("A", None).is_err());
        assert!(s.create_mod("bad/name", None).is_err());

        s.rename_mod(a, "B").unwrap();
        assert!(s.mod_dir("B").is_dir() && !s.mod_dir("A").exists());
        s.rename_mod(sep, "G2").unwrap();
        assert!(s.mod_dir("G2_separator").is_dir());

        // Reopening finds the same list.
        let names: Vec<_> = s.mods().entries().iter().map(|e| e.name.clone()).collect();
        let reopened = Session::open(s.instance.clone(), "Default").unwrap();
        assert_eq!(reopened.mods().entries().iter().map(|e| e.name.clone()).collect::<Vec<_>>(), names);
    }

    #[test]
    fn plugins_that_went_with_their_mod_are_not_reported_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join("h")).unwrap();
        std::fs::create_dir_all(tmp.path().join("game/Data")).unwrap();
        let mut config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
        config.base_dir = Some(tmp.path().join("data"));
        let instance = Instance::create(&home, &GameRegistry::default(), "I", config).unwrap();
        for (dir, files) in
            [("M", &["Old.esl", "Kept.esp"][..]), ("Gone", &["Gone.esp", "Shared.esp"]), ("Off", &["shared.esp"])]
        {
            std::fs::create_dir_all(instance.mods_dir().join(dir)).unwrap();
            for file in files {
                std::fs::write(instance.mods_dir().join(dir).join(file), "").unwrap();
            }
        }
        // Two profiles with the same mods on; `Off` stays off.
        instance.create_profile("Other", Default::default()).unwrap();
        for profile in ["Other", "Default"] {
            let mut s = Session::open(instance.clone(), profile).unwrap();
            let ids = ["M", "Gone"].map(|name| s.mods().find(name).unwrap().id);
            s.edit(|list| list.set_enabled(&ids, true));
            s.save().unwrap();
        }

        let mut s = Session::open(instance.clone(), "Default").unwrap();
        // A new version without the plugin, then a mod removed.
        std::fs::remove_file(s.mod_dir("M").join("Old.esl")).unwrap();
        s.add_installed("M").unwrap();
        let gone = s.mods().find("Gone").unwrap().id;
        s.remove_mods(&[gone], Disposal::Permanent).unwrap();

        for profile in ["Default", "Other"] {
            let s = Session::open(instance.clone(), profile).unwrap();
            assert_eq!(s.problems(), [], "{profile}");
            let ns = crate::session::plugins::namespace("I");
            let order: crate::plugins::Stored = s.instance.store().get(&ns, profile).unwrap().unwrap();
            let names: Vec<_> = order.0.iter().map(|(name, _)| name.to_lowercase()).collect();
            assert!(names.contains(&"kept.esp".into()) && names.contains(&"shared.esp".into()), "{profile}: {names:?}");
            assert!(!names.contains(&"old.esl".into()) && !names.contains(&"gone.esp".into()), "{profile}: {names:?}");
        }
    }

    #[test]
    fn a_separator_is_removed_with_its_group_only() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join("h")).unwrap();
        let mut config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
        config.base_dir = Some(tmp.path().join("data"));
        let instance = Instance::create(&home, &GameRegistry::default(), "I", config).unwrap();
        let mut s = Session::open(instance, "Default").unwrap();

        // Each below the one before it: Above, Group (In 1, a foreign entry, In 2), Next (Other).
        let mut last = s.create_mod("Above", None).unwrap();
        let group = s.create_separator("Group", Some((last, Side::After))).unwrap();
        last = s.create_mod("In 1", Some((group, Side::After))).unwrap();
        last = s.create_mod("In 2", Some((last, Side::After))).unwrap();
        let next = s.create_separator("Next", Some((last, Side::After))).unwrap();
        s.create_mod("Other", Some((next, Side::After))).unwrap();
        let foreign = s.edit(|list| {
            let id = list.push("DLC: X", true, ModKind::Foreign);
            list.move_relative(&[id], last, Side::Before);
            id
        });

        let ids = s.with_groups(&[group]);
        assert_eq!(ids.len(), 3);
        assert!(!ids.contains(&foreign));
        assert_eq!(s.remove_mods(&ids, Disposal::Permanent).unwrap(), 3);

        let names: Vec<_> = s.mods().entries().iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Above", "DLC: X", "Next", "Other"]);
        for gone in ["Group_separator", "In 1", "In 2"] {
            assert!(!s.mod_dir(gone).exists());
        }
        assert!(s.mod_dir("Above").is_dir() && s.mod_dir("Next_separator").is_dir() && s.mod_dir("Other").is_dir());
    }
}
