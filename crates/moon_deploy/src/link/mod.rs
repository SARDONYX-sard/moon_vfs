//! Deployment by links: the portable backend.
//!
//! ```text
//! mount:    for each winning file  ->  back up an existing game file, link the mod file in
//! unmount:  remove linked files    ->  restore backups  ->  remove directories we created
//! ```
//!
//! The backend owns a state directory (the instance directory in practice) holding the
//! [`Manifest`] and the backups. Files are processed in parallel: linking is metadata-only and
//! on SSDs many small operations in flight finish much faster than one after another.

mod manifest;
mod place;

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    process::Command,
};

use moon_overlay::{MountPlan, Overlay, path::join};
use rayon::prelude::*;

pub use self::{manifest::Manifest, place::LinkMode};
use crate::{
    Backend, LaunchSpec, Running,
    error::{Error, IoAt as _, Result},
};

const MANIFEST: &str = "deploy.msgpack";
const REMOVING: &str = "deploy.removing.msgpack";
const BACKUP_DIR: &str = "deploy_backup";

#[derive(Debug)]
pub struct LinkBackend {
    state_dir: PathBuf,
    mode: LinkMode,
}

impl LinkBackend {
    pub fn new(state_dir: impl Into<PathBuf>, mode: LinkMode) -> Self {
        Self { state_dir: state_dir.into(), mode }
    }

    fn manifest_path(&self) -> PathBuf {
        self.state_dir.join(MANIFEST)
    }

    fn backup_dir(&self) -> PathBuf {
        self.state_dir.join(BACKUP_DIR)
    }

    /// Whether a deployment is currently in place.
    pub fn is_deployed(&self) -> bool {
        self.manifest_path().is_file() || self.state_dir.join(REMOVING).is_file()
    }

    /// Resume only an interrupted removal. Opening a profile must leave active games alone.
    ///
    /// # Errors
    /// Returns the filesystem error if cleanup still cannot finish.
    pub fn resume_cleanup(state_dir: &Path) -> Result<()> {
        let path = state_dir.join(REMOVING);
        let Some(manifest) = Manifest::load(&path)? else { return Ok(()) };
        let backup_dir = state_dir.join(BACKUP_DIR);
        let target = &manifest.target;
        let originals: BTreeSet<_> = manifest.backups.iter().collect();
        let remove = |path: &Path| match std::fs::remove_file(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            result => result.at(path),
        };
        // A missing backup on retry can mean the original is already back in place.
        // Never include those destinations in the unconditional removal pass.
        let deleted = manifest
            .files
            .par_iter()
            .filter(|rel| !originals.contains(*rel))
            .try_for_each(|rel| remove(&join(target, rel)));
        for rel in &manifest.backups {
            let backup = join(&backup_dir, rel);
            let dest = join(target, rel);
            match backup.symlink_metadata() {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    dest.symlink_metadata().at(&dest)?;
                    continue;
                }
                result => {
                    result.at(&backup)?;
                }
            }
            remove(&dest)?;
            place::move_file(&backup, &dest).at(backup)?;
        }
        deleted?;
        for rel in manifest.dirs.iter().rev() {
            let _ = std::fs::remove_dir(join(target, rel));
        }
        let _ = std::fs::remove_dir_all(&backup_dir);
        std::fs::remove_file(&path).at(path)
    }

    /// Create the missing parent directories of `files`, parents first, and return them.
    fn create_dirs(target: &Path, files: &[moon_overlay::PlannedFile]) -> Result<Vec<String>> {
        let parents: BTreeSet<&str> =
            files.iter().flat_map(|f| f.rel.match_indices('/').map(|(i, _)| &f.rel[..i])).collect();
        let mut created = Vec::new();
        // BTreeSet order puts "a" before "a/b": parents are created first.
        for rel in parents {
            let dir = join(target, rel);
            if !dir.exists() {
                std::fs::create_dir(&dir).at(&dir)?;
                created.push(rel.to_owned());
            }
        }
        Ok(created)
    }
}

impl LinkBackend {
    /// Place `files` in `target` (game files in the way are backed up), recorded so that
    /// [`Backend::unmount`] undoes it: a whole plan, or a few files beside a hooked backend
    /// (see [`crate::early`]).
    ///
    /// # Errors
    /// As [`Backend::mount`].
    pub fn mount_files(&mut self, target: &Path, files: &[moon_overlay::PlannedFile]) -> Result<()> {
        self.unmount()?; // a previous deployment would otherwise be backed up as "game files"
        std::fs::create_dir_all(target).at(target)?;

        let mut manifest = Manifest { target: target.to_path_buf(), ..Default::default() };
        manifest.dirs = Self::create_dirs(target, files)?;
        manifest.save(&self.manifest_path())?;

        let backup_dir = self.backup_dir();
        let results: Vec<Result<(String, bool)>> = files
            .par_iter()
            .map(|file| {
                let dest = join(target, &file.rel);
                // `symlink_metadata`: a dangling link left in the game dir still counts as a file.
                let existed = dest.symlink_metadata().is_ok();
                if existed {
                    place::move_file(&dest, &join(&backup_dir, &file.rel)).at(&dest)?;
                }
                if let Err(e) = place::place(&file.source, &dest, self.mode) {
                    // Put the game file back now: a failed file is not in the manifest, so
                    // unmount would never restore its backup.
                    if existed {
                        let _ = place::move_file(&join(&backup_dir, &file.rel), &dest);
                    }
                    return Err(e).at(&dest);
                }
                Ok((file.rel.clone(), existed))
            })
            .collect();

        let total = results.len();
        let mut first_error = None;
        let mut failed = 0usize;
        for result in results {
            match result {
                Ok((rel, backed_up)) => {
                    if backed_up {
                        manifest.backups.push(rel.clone());
                    }
                    manifest.files.push(rel);
                }
                Err(e) => {
                    failed = failed.saturating_add(1);
                    first_error.get_or_insert(e);
                }
            }
        }
        manifest.save(&self.manifest_path())?;
        match first_error {
            Some(e) => Err(Error::Partial(failed, total, Box::new(e))),
            None => Ok(()),
        }
    }
}

impl Backend for LinkBackend {
    fn name(&self) -> &'static str {
        "link"
    }

    /// `plan.extra` (profile-local INIs and saves) is not applied: placing files in the
    /// user's documents would need its own undo record; the front end warns instead.
    fn mount(&mut self, plan: &MountPlan, overlay: &Overlay) -> Result<()> {
        if plan.keep_mods {
            return Err(Error::KeepMods);
        }
        self.mount_files(&plan.target, &plan.files(overlay))
    }

    fn launch(&mut self, spec: &LaunchSpec) -> Result<Running> {
        let mut command = Command::new(&spec.program);
        command.args(&spec.args);
        command.envs(spec.env.iter().map(|(k, v)| (k, v)));
        if let Some(dir) = spec.working_dir() {
            command.current_dir(dir);
        }
        command.spawn().map(Running::child).at(&spec.program)
    }

    fn unmount(&mut self) -> Result<()> {
        Self::resume_cleanup(&self.state_dir)?;
        let path = self.manifest_path();
        if !path.try_exists().at(&path)? {
            return Ok(());
        }
        // Mark the transition before touching any game files.
        std::fs::rename(&path, self.state_dir.join(REMOVING)).at(path)?;
        Self::resume_cleanup(&self.state_dir)
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use moon_overlay::{MountPlan, Overlay, scan_dir};

    use super::*;

    fn write(root: &Path, rel: &str, text: &str) {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(root: &Path, rel: &str) -> Option<String> {
        fs::read_to_string(root.join(rel)).ok()
    }

    #[test]
    fn deploy_and_undeploy_restore_game_files() {
        for mode in [LinkMode::Hardlink, LinkMode::Symlink, LinkMode::Copy] {
            let tmp = tempfile::tempdir().unwrap();
            let (game, low, high, state) =
                (tmp.path().join("game"), tmp.path().join("low"), tmp.path().join("high"), tmp.path().join("state"));
            write(&game, "Skyrim.esm", "original");
            write(&low, "Skyrim.esm", "low");
            write(&low, "textures/a/b.dds", "low");
            write(&high, "textures/a/b.dds", "high");

            let plan = MountPlan { target: game.clone(), layers: vec![low, high], ..MountPlan::default() };
            let scans: Vec<_> = plan.all_layers().map(|p| scan_dir(p).unwrap()).collect();
            let overlay = Overlay::resolve(&scans);

            let mut backend = LinkBackend::new(&state, mode);
            backend.mount(&plan, &overlay).unwrap();
            assert!(backend.is_deployed());
            assert_eq!(read(&game, "Skyrim.esm").as_deref(), Some("low"), "{mode:?}");
            assert_eq!(read(&game, "textures/a/b.dds").as_deref(), Some("high"));

            // Mounting again first undoes the previous deployment (no double backup).
            backend.mount(&plan, &overlay).unwrap();
            backend.unmount().unwrap();
            assert!(!backend.is_deployed());
            assert_eq!(read(&game, "Skyrim.esm").as_deref(), Some("original"));
            assert!(!game.join("textures").exists());
        }
    }

    #[test]
    fn interrupted_removal_preserves_restored_files_and_retries_failures() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        let state = tmp.path().join("state");
        let backend = LinkBackend::new(&state, LinkMode::Copy);
        write(&game, "a", "original");
        write(&game, "b", "mod");
        write(&backend.backup_dir(), "b", "original");
        fs::create_dir(game.join("locked")).unwrap();
        Manifest {
            target: game.clone(),
            files: vec!["a".into(), "b".into(), "locked".into()],
            backups: vec!["a".into(), "b".into()],
            ..Manifest::default()
        }
        .save(&backend.manifest_path())
        .unwrap();
        LinkBackend::resume_cleanup(&state).unwrap();
        assert_eq!(read(&game, "b").as_deref(), Some("mod"));
        fs::rename(backend.manifest_path(), state.join(REMOVING)).unwrap();
        assert!(LinkBackend::resume_cleanup(&state).is_err());
        assert!(backend.is_deployed());
        fs::remove_dir(game.join("locked")).unwrap();
        LinkBackend::resume_cleanup(&state).unwrap();
        assert!(!backend.is_deployed());
        for name in ["a", "b"] {
            assert_eq!(read(&game, name).as_deref(), Some("original"));
        }
    }

    #[test]
    fn a_plan_that_keeps_the_mods_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let mut backend = LinkBackend::new(tmp.path(), LinkMode::Hardlink);
        let plan = MountPlan { target: tmp.path().join("game"), keep_mods: true, ..MountPlan::default() };
        assert!(matches!(backend.mount(&plan, &Overlay::default()), Err(Error::KeepMods)));
        assert!(!backend.is_deployed() && !plan.target.exists());
    }

    #[test]
    fn unmount_without_deployment_is_a_no_op() {
        let tmp = tempfile::tempdir().unwrap();
        LinkBackend::new(tmp.path(), LinkMode::Hardlink).unmount().unwrap();
    }
}
