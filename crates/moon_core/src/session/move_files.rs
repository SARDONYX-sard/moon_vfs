//! Moving a file or folder to another folder of the same mod (or of the overwrite directory):
//! what a drop in the Files tab does.

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{
    ModId, Session,
    error::{Error, IoAt as _, Result},
    file_path::{check, linked},
    mod_edit::{self, FileEdit},
};

impl Session {
    /// Move `from` (a file or folder, `/` separated) into the folder `to` (empty: the root) of
    /// mod `id`, or of the overwrite directory for `None`. A folder of the same name there
    /// takes the content in; a file never replaces another one. Folders left empty are removed.
    ///
    /// # Errors
    /// An invalid path, a file of the same name in the target folder, or a file system error.
    /// Nothing is moved then.
    pub fn move_file(&mut self, id: Option<ModId>, from: &str, to: &str) -> Result<()> {
        let root = match id {
            Some(id) => self.mod_root(id)?,
            None => self.instance.overwrite_dir(),
        };
        let result = move_into(&root, from, to);
        match id {
            Some(id) => self.rescan(id),
            None => {
                self.rescan_overwrite();
                self.resolve();
            }
        }
        result
    }
}

fn move_into(root: &Path, from: &str, to: &str) -> Result<()> {
    let invalid = |path: &str| Error::Invalid(format!("Cannot move {from} to {path}"));
    let name = from.rsplit('/').next().unwrap_or_default();
    let target = if to.is_empty() { name.to_owned() } else { format!("{to}/{name}") };
    let (source_rel, target_rel) = (mod_edit::relative(from)?, mod_edit::relative(&target)?);
    let (from_key, target_key) = (from.to_lowercase(), target.to_lowercase());
    if target_key == from_key || target_key.starts_with(&format!("{from_key}/")) {
        return Err(invalid(&target));
    }

    // Canonical, as `check` compares each step with where it really leads.
    let root = &root.canonicalize().at(root)?;
    let Some(source) = check(root, &source_rel)? else { return Err(invalid(&target)) };
    let source_path = root.join(&source_rel);
    match check(root, &target_rel)? {
        None => {
            // The folder dropped on is listed, so it exists: one rename, whatever is inside.
            let target_path = root.join(&target_rel);
            if let Some(taken) = same_name(&target_path, source.is_dir())? {
                return Err(Error::Invalid(format!("{} exists already", taken.display())));
            }
            fs::rename(&source_path, &target_path).at(&source_path)?;
        }
        Some(existing) if existing.is_dir() && source.is_dir() => {
            let mut files = Vec::new();
            files_below(&source_path, from, &mut files)?;
            let edits: Vec<FileEdit> = files
                .iter()
                .map(|file| FileEdit {
                    from: file.clone(),
                    to: format!("{target}{}", &file[from.len()..]),
                    replace: Vec::new(),
                })
                .collect();
            if !edits.is_empty() {
                mod_edit::apply(root, &files, &edits)?;
            }
            remove_empty(&source_path);
        }
        Some(_) => return Err(Error::Invalid(format!("{target} exists already"))),
    }
    // The tab lists folders by their files: nobody would see an empty one to delete it.
    for parent in source_rel.ancestors().skip(1).take_while(|p| !p.as_os_str().is_empty()) {
        if fs::remove_dir(root.join(parent)).is_err() {
            break;
        }
    }
    Ok(())
}

/// What stands beside `target` under its name in another case, unless both are folders. The game
/// sees one file there; a file system that tells the two apart (Linux) would take both.
fn same_name(target: &Path, is_dir: bool) -> Result<Option<PathBuf>> {
    let (Some(dir), Some(name)) = (target.parent(), target.file_name()) else { return Ok(None) };
    let name = name.to_string_lossy().to_lowercase();
    for entry in fs::read_dir(dir).at(dir)? {
        let entry = entry.at(dir)?;
        let path = entry.path();
        if entry.file_name().to_string_lossy().to_lowercase() == name
            && !(is_dir && entry.file_type().at(&path)?.is_dir())
        {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

/// Every file below `dir`, hidden ones too, as paths starting with `rel`.
fn files_below(dir: &Path, rel: &str, out: &mut Vec<String>) -> Result<()> {
    for entry in fs::read_dir(dir).at(dir)? {
        let entry = entry.at(dir)?;
        let path: PathBuf = entry.path();
        let name = entry.file_name();
        let Some(name) = name.to_str() else { return Err(Error::Invalid(path.display().to_string())) };
        let rel = format!("{rel}/{name}");
        let meta = fs::symlink_metadata(&path).at(&path)?;
        if linked(&meta) {
            return Err(Error::Invalid(format!("Unexpected file or link: {}", path.display())));
        }
        if meta.is_dir() {
            files_below(&path, &rel, out)?;
        } else {
            out.push(rel);
        }
    }
    Ok(())
}

/// Remove `dir` and the folders in it that hold no file.
fn remove_empty(dir: &Path) {
    let folders = fs::read_dir(dir).into_iter().flatten().filter_map(|e| e.ok());
    for entry in folders.filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
        remove_empty(&entry.path());
    }
    // Fails when something is left inside, which is the point.
    let _ = fs::remove_dir(dir);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppHome, GameRegistry, Instance, InstanceConfig};

    fn session(files: &[&str]) -> (tempfile::TempDir, Session, ModId) {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join("home")).unwrap();
        let config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
        let instance = Instance::create(&home, &GameRegistry::default(), "I", config).unwrap();
        for root in [instance.mods_dir().join("A"), instance.overwrite_dir()] {
            for file in files {
                let path = root.join(file);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, file).unwrap();
            }
        }
        let session = Session::open(instance, "Default").unwrap();
        let id = session.mods().find("A").unwrap().id;
        (tmp, session, id)
    }

    fn listed(files: &moon_overlay::ModFiles) -> Vec<&str> {
        files.iter().map(|f| &*f.rel).chain(files.hidden().iter().map(|h| &**h)).collect()
    }

    #[test]
    fn a_wrapped_folder_moves_out_and_merges() {
        let (_tmp, mut s, id) = session(&["Data/Textures/a.dds", "Data/Textures/b.dds.mohidden", "textures/c.dds"]);
        for target in [Some(id), None] {
            s.move_file(target, "Data/Textures", "").unwrap();
            let files = target.map_or_else(|| s.overwrite_files(), |id| s.files(id).unwrap());
            let keys: Vec<String> = listed(files).iter().map(|f| f.to_lowercase()).collect();
            assert_eq!(keys, ["textures/a.dds", "textures/c.dds", "textures/b.dds.mohidden"]);
        }
        assert!(!s.mod_dir("A").join("Data").exists(), "no empty folder stays");
    }

    #[test]
    fn a_file_moves_into_a_folder_but_never_over_another() {
        let (_tmp, mut s, id) = session(&["a.txt", "sub/b.txt", "other/B.txt", "other/deep/c.txt"]);
        s.move_file(Some(id), "a.txt", "sub").unwrap();
        s.move_file(Some(id), "other/deep", "sub").unwrap();
        let after = ["other/B.txt", "sub/a.txt", "sub/b.txt", "sub/deep/c.txt"];
        assert_eq!(listed(s.files(id).unwrap()), after);
        // A taken name, the folder it is in already, a folder into itself, outside the mod.
        for (from, to) in [("other/B.txt", "sub"), ("sub/a.txt", "sub"), ("sub", "sub/deep"), ("sub/a.txt", "..")] {
            assert!(s.move_file(Some(id), from, to).is_err(), "{from} -> {to}");
        }
        assert_eq!(listed(s.files(id).unwrap()), after);
        assert_eq!(fs::read_to_string(s.mod_dir("A").join("sub/b.txt")).unwrap(), "sub/b.txt");
    }

    #[test]
    fn a_merge_with_a_taken_name_moves_nothing() {
        let (_tmp, mut s, id) = session(&["Data/x/new.txt", "Data/x/same.txt", "x/same.txt"]);
        assert!(s.move_file(Some(id), "Data/x", "").is_err());
        assert_eq!(listed(s.files(id).unwrap()), ["Data/x/new.txt", "Data/x/same.txt", "x/same.txt"]);
    }
}
