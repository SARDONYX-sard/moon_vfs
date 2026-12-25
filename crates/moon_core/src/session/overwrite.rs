//! The overwrite directory: where files a game or tool creates land (MO2's "Overwrite" row).
//! Its content can become a mod, be moved into one, or be cleared to the recycle bin.

use std::path::Path;

use moon_overlay::ModFiles;

use crate::{
    ModId, Session, Side,
    error::{Error, IoAt as _, Result},
};

impl Session {
    /// The scanned files of the overwrite directory.
    pub fn overwrite_files(&self) -> &ModFiles {
        &self.overwrite
    }

    /// Read the directory again; the overlay needs a `resolve` after it.
    pub(super) fn rescan_overwrite(&mut self) {
        let dir = self.instance.overwrite_dir();
        self.overwrite = std::sync::Arc::new(moon_overlay::scan_dir(&dir).unwrap_or_default());
    }

    /// Move everything in the overwrite directory into mod `id`; a file the mod has already is
    /// replaced (the overwrite holds the newer one, as MO2 does). The overwrite directory
    /// itself stays, empty.
    ///
    /// # Errors
    /// A file system error; what was moved before it stays moved.
    pub fn move_overwrite_to(&mut self, id: ModId) -> Result<()> {
        let Some(entry) = self.mods().get(id) else { return Ok(()) };
        let target = self.mod_dir(&entry.dir_name());
        let source = self.instance.overwrite_dir();
        let result = merge_into(&source, &target);
        self.rescan_overwrite();
        self.rescan(id);
        result
    }

    /// Make a new mod (enabled, with the highest priority, where the files were in effect)
    /// from the overwrite directory's content.
    ///
    /// # Errors
    /// An invalid or taken name; a file system error.
    pub fn create_mod_from_overwrite(&mut self, name: &str) -> Result<ModId> {
        let near = self.mods().entries().last().map(|e| (e.id, Side::After));
        let id = self.create_mod(name, near)?;
        self.edit(|list| list.set_enabled(&[id], true));
        self.save()?;
        self.move_overwrite_to(id)?;
        Ok(id)
    }

    /// Move the overwrite directory's content to the recycle bin. Returns how many entries.
    ///
    /// # Errors
    /// The directory cannot be read, or an entry cannot be moved.
    pub fn clear_overwrite(&mut self) -> Result<usize> {
        let dir = self.instance.overwrite_dir();
        let entries: Vec<_> = match std::fs::read_dir(&dir) {
            Ok(entries) => entries.filter_map(|e| e.ok()).map(|e| e.path()).collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e).at(dir),
        };
        let count = entries.len();
        let result = if entries.is_empty() {
            Ok(())
        } else {
            trash::delete_all(&entries).map_err(|e| Error::Invalid(format!("{}: {e}", dir.display())))
        };
        self.rescan_overwrite();
        self.resolve();
        result.map(|()| count)
    }
}

/// Move the content of `from` into `to`, folder by folder. A rename is instant on one volume;
/// across volumes (an overwrite on another drive) the file is copied, then removed.
fn merge_into(from: &Path, to: &Path) -> Result<()> {
    let entries = match std::fs::read_dir(from) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e).at(from),
    };
    std::fs::create_dir_all(to).at(to)?;
    for entry in entries {
        let entry = entry.at(from)?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        if entry.file_type().at(&source)?.is_dir() {
            merge_into(&source, &target)?;
            std::fs::remove_dir(&source).at(&source)?;
            continue;
        }
        if target.is_file() {
            std::fs::remove_file(&target).at(&target)?;
        }
        if std::fs::rename(&source, &target).is_err() {
            std::fs::copy(&source, &target).at(&target)?;
            std::fs::remove_file(&source).at(&source)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::{AppHome, GameRegistry, Instance, InstanceConfig};

    fn session() -> (tempfile::TempDir, Session) {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
        let config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
        let instance = Instance::create(&home, &GameRegistry::default(), "I", config).unwrap();
        fs::create_dir_all(instance.mods_dir().join("A/textures")).unwrap();
        fs::write(instance.mods_dir().join("A/textures/a.dds"), "old").unwrap();
        let overwrite = instance.overwrite_dir();
        fs::create_dir_all(overwrite.join("textures")).unwrap();
        fs::write(overwrite.join("textures/a.dds"), "new").unwrap();
        fs::write(overwrite.join("SKSE.log"), "log").unwrap();
        let session = Session::open(instance, "Default").unwrap();
        (tmp, session)
    }

    #[test]
    fn moving_replaces_and_empties_the_overwrite() {
        let (_tmp, mut s) = session();
        assert_eq!(s.overwrite_files().len(), 2);
        let a = s.mods().find("A").unwrap().id;
        s.move_overwrite_to(a).unwrap();
        let dir = s.mod_dir("A");
        assert_eq!(fs::read_to_string(dir.join("textures/a.dds")).unwrap(), "new");
        assert!(dir.join("SKSE.log").is_file());
        assert_eq!(s.overwrite_files().len(), 0);
        assert!(s.instance.overwrite_dir().is_dir(), "the directory itself stays");
        assert_eq!(s.files(a).unwrap().len(), 2);
    }

    #[test]
    fn a_new_mod_from_the_overwrite_is_enabled_and_last() {
        let (_tmp, mut s) = session();
        let id = s.create_mod_from_overwrite("Output").unwrap();
        let last = s.mods().entries().last().unwrap();
        assert_eq!((last.id, last.enabled), (id, true));
        assert_eq!(s.files(id).unwrap().len(), 2);
        assert_eq!(s.overwrite_files().len(), 0);
    }
}
