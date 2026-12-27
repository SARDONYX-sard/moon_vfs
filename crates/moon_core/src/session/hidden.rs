// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Mod Organizer 2 (https://github.com/ModOrganizer2/modorganizer):
// - src/modinfodialogconflicts.cpp, src/modlistcontextmenu.cpp (hide, unhide, restore hidden)

//! Hiding files from the game the way MO2 does: the file is renamed to `<name>.mohidden` in
//! its mod, so the scan leaves it out and unhiding is a rename back. Works for folders too.

use std::path::Path;

use moon_overlay::HIDDEN_SUFFIX;

use super::Session;
use crate::{
    ModId,
    error::{Error, IoAt as _, Result},
};

impl Session {
    pub(super) fn mod_root(&self, id: ModId) -> Result<std::path::PathBuf> {
        let entry = self.mods().get(id).ok_or_else(|| Error::Invalid("no such mod".into()))?;
        Ok(self.mod_dir(&entry.dir_name()))
    }

    /// Hide files of a mod (relative paths as listed); the mod is scanned again.
    ///
    /// # Errors
    /// Fails when a file cannot be renamed; the files renamed before stay hidden.
    pub fn hide_files(&mut self, id: ModId, rels: &[&str]) -> Result<()> {
        let root = self.mod_root(id)?;
        let result = rels.iter().try_for_each(|rel| {
            let from = moon_overlay::path::join(&root, rel);
            let to = with_suffix(&from);
            std::fs::rename(&from, &to).at(&from)
        });
        self.rescan(id);
        result
    }

    /// Unhide files of a mod (relative paths with the `.mohidden` suffix, as
    /// [`moon_overlay::ModFiles::hidden`] lists them).
    ///
    /// # Errors
    /// Fails when a file cannot be renamed back (a file of the same name exists).
    pub fn unhide_files(&mut self, id: ModId, hidden: &[&str]) -> Result<()> {
        let root = self.mod_root(id)?;
        let result = hidden.iter().try_for_each(|rel| {
            let from = moon_overlay::path::join(&root, rel);
            let to = without_suffix(&from).ok_or_else(|| Error::Invalid(format!("{rel} is not hidden")))?;
            if to.exists() {
                return Err(Error::Invalid(format!("{} exists already", to.display())));
            }
            std::fs::rename(&from, &to).at(&from)
        });
        self.rescan(id);
        result
    }

    /// MO2's "Restore hidden files": unhide everything hidden in these mods. Returns how many.
    ///
    /// # Errors
    /// See [`Self::unhide_files`].
    pub fn restore_hidden(&mut self, ids: &[ModId]) -> Result<usize> {
        let mut count = 0usize;
        for &id in ids {
            let Some(files) = self.files(id).filter(|files| !files.hidden().is_empty()) else { continue };
            let hidden = files.hidden().to_vec();
            let rels: Vec<&str> = hidden.iter().map(AsRef::as_ref).collect();
            self.unhide_files(id, &rels)?;
            count = count.saturating_add(rels.len());
        }
        Ok(count)
    }
}

fn with_suffix(path: &Path) -> std::path::PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(HIDDEN_SUFFIX);
    name.into()
}

/// The path a hidden file has when it is shown; `None`: not hidden.
pub(crate) fn without_suffix(path: &Path) -> Option<std::path::PathBuf> {
    let text = path.to_str()?;
    let cut = text.len().checked_sub(HIDDEN_SUFFIX.len())?;
    (text.is_char_boundary(cut) && text[cut..].eq_ignore_ascii_case(HIDDEN_SUFFIX)).then(|| text[..cut].into())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use crate::{AppHome, GameRegistry, Instance, InstanceConfig, ModKind, ModList, Session};

    #[test]
    fn hide_unhide_and_restore() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join("h")).unwrap();
        let config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
        let instance = Instance::create(&home, &GameRegistry::default(), "I", config).unwrap();
        let file = instance.mods_dir().join("A/textures/a.dds");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "x").unwrap();
        let folder = instance.mods_dir().join("B/sounds.MOHIDDEN");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("sound.wav"), "sound").unwrap();
        let mut list = ModList::new();
        let id = list.push("A", true, ModKind::Regular);
        list.push("B", false, ModKind::Regular);
        instance.create_profile("Default", list).unwrap();
        let mut session = Session::open(instance, "Default").unwrap();
        let id = session.mods().find("A").map_or(id, |e| e.id);

        session.hide_files(id, &["textures/a.dds"]).unwrap();
        assert!(session.overlay().is_empty());
        assert_eq!(session.files(id).unwrap().hidden().len(), 1);

        let disabled = session.mods().find("B").unwrap().id;
        assert_eq!(session.files(disabled).unwrap().hidden().len(), 1);
        fs::write(&file, "new").unwrap();
        assert!(session.restore_hidden(&[id]).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"new");
        assert_eq!(session.files(id).unwrap().hidden().len(), 1);
        fs::remove_file(&file).unwrap();
        assert_eq!(session.restore_hidden(&[id, disabled]).unwrap(), 2);
        assert_eq!(session.restore_hidden(&[id, disabled]).unwrap(), 0);
        assert!(folder.with_file_name("sounds").join("sound.wav").exists());
        assert_eq!(fs::read(&file).unwrap(), b"x");
        assert_eq!(session.overlay().len(), 1);
        assert!(file.exists());
    }
}
