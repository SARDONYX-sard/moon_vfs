//! Backups of the open profile's mod list and plugin load order: MO2's save / restore
//! buttons above the mod list and the plugins tab.
//!
//! A backup is a row of the store keyed by its creation time (zero-padded Unix seconds, so
//! keys sort by age), in a namespace per instance, profile and kind. Nothing on disk changes:
//! restoring replaces the list and saves it like any edit.

use std::time::{SystemTime, UNIX_EPOCH};

use jiff::Timestamp;

use super::Session;
use crate::{
    error::{Error, Result},
    instance::Profile,
    plugins::Stored,
};

/// What a backup holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupKind {
    /// The mod list: order and enabled state.
    Mods,
    /// The plugin load order.
    Plugins,
}

impl BackupKind {
    const fn suffix(self) -> &'static str {
        match self {
            Self::Mods => "mods",
            Self::Plugins => "plugins",
        }
    }
}

/// The store namespace of a profile's backups of one kind.
pub(crate) fn backup_ns(instance: &str, profile: &str, kind: BackupKind) -> String {
    format!("{}/{instance}/{profile}/{}", crate::home::ns::BACKUP, kind.suffix())
}

impl Session {
    fn backup_ns(&self, kind: BackupKind) -> String {
        backup_ns(self.instance.name(), &self.profile.name, kind)
    }

    /// Store a backup; returns its key.
    ///
    /// # Errors
    /// Fails on a store error.
    pub fn create_backup(&self, kind: BackupKind) -> Result<String> {
        let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let ns = self.backup_ns(kind);
        // Two backups in the same second: the later one gets the next free key.
        let mut key = format!("{secs:012}");
        let store = self.instance.store();
        let mut n = 0u32;
        while store.contains(&ns, &key)? {
            n = n.saturating_add(1);
            key = format!("{secs:012}.{n}");
        }
        match kind {
            BackupKind::Mods => self.profile.save_as(&ns, &key)?,
            BackupKind::Plugins => store.put(&ns, &key, &self.plugins().stored())?,
        }
        Ok(key)
    }

    /// Backup keys, newest first.
    ///
    /// # Errors
    /// Fails on a store error.
    pub fn backups(&self, kind: BackupKind) -> Result<Vec<String>> {
        let mut keys = self.instance.store().keys(&self.backup_ns(kind))?;
        keys.sort_unstable_by(|a, b| b.cmp(a));
        Ok(keys)
    }

    /// Replace the list with a backup and save it.
    ///
    /// # Errors
    /// Fails when the backup does not exist or cannot be stored.
    pub fn restore_backup(&mut self, kind: BackupKind, key: &str) -> Result<()> {
        let ns = self.backup_ns(kind);
        let missing = || Error::Invalid(format!("no backup `{key}`"));
        match kind {
            BackupKind::Mods => {
                let mods = Profile::read(self.instance.store(), &ns, key)?.ok_or_else(missing)?;
                self.edit(|list| *list = mods);
                self.save()
            }
            BackupKind::Plugins => {
                let stored: Stored = self.instance.store().get(&ns, key)?.ok_or_else(missing)?;
                self.plugin_state.order = stored;
                self.reconcile_plugins();
                self.save_plugins()
            }
        }
    }

    /// Delete a backup.
    ///
    /// # Errors
    /// Fails on a store error.
    pub fn remove_backup(&self, kind: BackupKind, key: &str) -> Result<()> {
        self.instance.store().remove(&self.backup_ns(kind), key)?;
        Ok(())
    }
}

/// A backup key as a readable UTC time: `2026-12-11 09:30:05`.
pub fn backup_label(key: &str) -> String {
    let Some(secs) = key.split('.').next().and_then(|s| s.parse::<u64>().ok()) else { return key.to_owned() };
    utc_label(secs)
}

/// Seconds since the Unix epoch as a readable UTC time: `2026-12-11 09:30:05 UTC`.
pub fn utc_label(secs: u64) -> String {
    // Past the year 9999 (a broken time): the number itself.
    let at = i64::try_from(secs).ok().and_then(|secs| Timestamp::from_second(secs).ok());
    at.map_or_else(|| secs.to_string(), |at| at.strftime("%Y-%m-%d %H:%M:%S UTC").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppHome, GameRegistry, Instance, InstanceConfig, ModKind, ModList};

    #[test]
    fn labels_are_utc_dates() {
        assert_eq!(backup_label("000000000000"), "1970-01-01 00:00:00 UTC");
        assert_eq!(backup_label("001765445405.1"), "2025-12-11 09:30:05 UTC");
        assert_eq!(utc_label(u64::MAX), u64::MAX.to_string());
    }

    #[test]
    fn mod_list_backup_restores() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join("h")).unwrap();
        let config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
        let instance = Instance::create(&home, &GameRegistry::default(), "I", config).unwrap();
        let mut list = ModList::new();
        list.push("A", true, ModKind::Regular);
        // Mods missing on disk are dropped from profiles.
        std::fs::create_dir_all(instance.mods_dir().join("A")).unwrap();
        instance.create_profile("P", list).unwrap();
        let mut session = Session::open(instance, "P").unwrap();
        let key = session.create_backup(BackupKind::Mods).unwrap();
        session.edit(|l| {
            let ids: Vec<_> = l.entries().iter().map(|e| e.id).collect();
            l.set_enabled(&ids, false);
        });
        session.restore_backup(BackupKind::Mods, &key).unwrap();
        let a = session.mods().entries().iter().find(|e| &*e.name == "A").map(|e| e.enabled);
        assert_eq!(a, Some(true), "{:?}", session.mods().entries());
        assert_eq!(session.backups(BackupKind::Mods).unwrap(), vec![key.clone()]);
        session.remove_backup(BackupKind::Mods, &key).unwrap();
        assert!(session.backups(BackupKind::Mods).unwrap().is_empty());
    }
}
