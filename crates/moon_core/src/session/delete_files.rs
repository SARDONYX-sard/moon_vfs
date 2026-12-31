//! Deleting one file or folder of a mod (or of the overwrite directory) from the Files tab.

use std::path::Path;

use crate::{
    Disposal, ModId, Session,
    error::{Error, IoAt as _, Result},
    file_path::check,
    mod_edit,
};

impl Session {
    /// The files a delete of `rel` (a file or folder, as the Files tab lists it) takes from mod
    /// `id`, or from the overwrite directory for `None`; hidden ones too.
    pub fn files_at(&self, id: Option<ModId>, rel: &str) -> Vec<&str> {
        let Some(files) = id.map_or_else(|| Some(self.overwrite_files()), |id| self.files(id)) else {
            return Vec::new();
        };
        let key = rel.to_lowercase();
        let at = |path: &str| {
            let path = path.to_lowercase();
            path.strip_prefix(&key).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        let shown = files.iter().map(|f| &*f.rel);
        shown.chain(files.hidden().iter().map(|h| &**h)).filter(|path| at(path)).collect()
    }

    /// Remove `rel` (a file, or a folder with all in it) of mod `id`, or of the overwrite
    /// directory for `None`. Folders left empty go too. Returns how many files were removed.
    ///
    /// # Errors
    /// An invalid path, one that leads through a link, or a file the system does not let go.
    pub fn delete_file(&mut self, id: Option<ModId>, rel: &str, how: Disposal) -> Result<usize> {
        let root = match id {
            Some(id) => self.mod_root(id)?,
            None => self.instance.overwrite_dir(),
        };
        let count = self.files_at(id, rel).len();
        let plugins = id.map(|id| self.plugins_of(id).to_vec()).unwrap_or_default();
        let result = delete(&root, rel, how);
        // Also after a failure: a part of a folder may be gone.
        match id {
            Some(id) => self.rescan(id),
            None => {
                self.rescan_overwrite();
                self.resolve();
            }
        }
        result?;
        // Taken away on purpose, as with their mod: not to be reported as missing.
        self.forget_plugins_gone(plugins)?;
        Ok(count)
    }
}

fn delete(root: &Path, rel: &str, how: Disposal) -> Result<()> {
    let path = mod_edit::relative(rel)?;
    // Canonical for the check only: the recycle bin wants a plain path (no `\\?\`).
    if check(&root.canonicalize().at(root)?, &path)?.is_none() {
        return Err(Error::Invalid(format!("{} does not exist", root.join(path).display())));
    }
    how.remove(&root.join(&path))?;
    remove_empty_parents(root, &path);
    Ok(())
}

/// Remove the folders above `rel` that are empty now. The Files tab lists folders by their files:
/// nobody would see an empty one to delete it.
pub(super) fn remove_empty_parents(root: &Path, rel: &Path) {
    for parent in rel.ancestors().skip(1).take_while(|p| !p.as_os_str().is_empty()) {
        if std::fs::remove_dir(root.join(parent)).is_err() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::{AppHome, GameRegistry, Instance, InstanceConfig};

    #[test]
    fn a_file_and_a_folder_go_and_nothing_else() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join("home")).unwrap();
        let config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
        let instance = Instance::create(&home, &GameRegistry::default(), "I", config).unwrap();
        let files = ["deep/er/a.dds", "tex/b.dds", "tex/sub/c.dds.mohidden", "tex2/d.dds", "e.esp"];
        let roots = [instance.mods_dir().join("A"), instance.overwrite_dir()];
        for path in roots.iter().flat_map(|root| files.map(|f| root.join(f))) {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        fs::write(roots[0].join("meta.ini"), "[General]\n").unwrap();
        let mut s = Session::open(instance, "Default").unwrap();
        let id = s.mods().find("A").unwrap().id;

        for (target, root) in [Some(id), None].into_iter().zip(&roots) {
            let mut delete = |rel| s.delete_file(target, rel, Disposal::Permanent);
            assert_eq!(delete("deep/er/a.dds").unwrap(), 1);
            assert!(!root.join("deep").exists(), "no empty folder stays");
            assert_eq!(delete("tex").unwrap(), 2);
            for bad in ["", "..", "../A", "tex2/../e.esp", "tex", "meta.ini"] {
                assert!(delete(bad).is_err(), "{bad}");
            }
            let left = target.map_or_else(|| s.overwrite_files(), |id| s.files(id).unwrap());
            assert_eq!(left.iter().map(|f| &*f.rel).collect::<Vec<_>>(), ["e.esp", "tex2/d.dds"]);
        }
        assert!(roots[0].join("meta.ini").exists());
    }
}
