//! What a VFS backend needs to show the overlay to a game.
//!
//! Backends work differently, so the plan carries both views of the same data:
//!
//! * hooking backends (usvfs) take whole directories in priority order and resolve files
//!   themselves at run time: [`MountPlan::layers`];
//! * deploying backends (hard links, copies) need the final winner of each file:
//!   [`MountPlan::files`].

use std::path::PathBuf;

use crate::{Overlay, path::join};

/// A file a deploying backend places into the target directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedFile {
    /// Relative display path inside the target, `/` separated.
    pub rel: String,
    /// Real file that provides it.
    pub source: PathBuf,
}

/// Everything a backend needs to mount one profile.
#[derive(Debug, Clone, Default)]
pub struct MountPlan {
    /// The directory the game reads (e.g. `<game>/Data`).
    pub target: PathBuf,
    /// Enabled mod directories, ascending priority.
    pub layers: Vec<PathBuf>,
    /// Directory that receives files the game creates at run time. It is also the highest
    /// priority layer: what a previous run wrote must win over the mods.
    pub overwrite: Option<PathBuf>,
    /// The files of [`Self::layers`] stay as they are: a program that writes to one, renames
    /// or deletes it does so to a copy in `overwrite`. Otherwise it changes the mod itself, as
    /// in MO2. A backend that cannot do this must refuse the plan.
    pub keep_mods: bool,
    /// Mappings outside the target: MO2's profile-local game INIs and saves.
    pub extra: Vec<ExtraLink>,
    /// Each layer is shown in a folder of its own below `target`, named as the layer's folder
    /// (Reloaded-II reads one mod per folder of its `Mods` folder). The overlay must be
    /// resolved with [`Self::layer_dirs`]; the overwrite layer covers the whole target.
    pub nested: bool,
}

/// One file or folder shown at another place (`source` appears at `target`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtraLink {
    pub source: PathBuf,
    pub target: PathBuf,
    pub kind: ExtraKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtraKind {
    /// One file replaces the file at the target (a game INI).
    File,
    /// A folder over the target folder; files the game creates there go to the source
    /// (saves).
    Folder,
}

impl MountPlan {
    /// Layers as resolved: `layers` followed by `overwrite`. Layer indexes of an [`Overlay`]
    /// built from this plan refer to this order.
    pub fn all_layers(&self) -> impl Iterator<Item = &PathBuf> {
        self.layers.iter().chain(self.overwrite.as_ref())
    }

    /// The folder of each layer for [`Overlay::resolve_in`]: the layer folder's name when
    /// [`Self::nested`], else none (the overwrite layer never has one).
    pub fn layer_dirs(&self) -> Vec<Option<&str>> {
        if !self.nested {
            return Vec::new();
        }
        self.layers.iter().map(|l| l.file_name().and_then(|n| n.to_str())).collect()
    }

    /// The winning source of every virtual file, for deploying backends.
    ///
    /// `overlay` must have been resolved from [`Self::all_layers`] in that order. Sorted by
    /// path so that directories are created before their files and runs are reproducible.
    pub fn files(&self, overlay: &Overlay) -> Vec<PlannedFile> {
        let roots: Vec<&PathBuf> = self.all_layers().collect();
        let mut files: Vec<PlannedFile> = overlay
            .iter()
            .filter_map(|(_, slot)| {
                let winner = slot.winner as usize;
                let root = roots.get(winner)?;
                let path = slot.path();
                // A layer in a folder of its own has the file below its root; the overwrite
                // directory has the folder too.
                let in_root = if winner < self.layers.len() { &*slot.rel } else { &*path };
                Some(PlannedFile { source: join(root, in_root), rel: path.into_owned() })
            })
            .collect();
        files.sort_unstable_by(|a, b| a.rel.cmp(&b.rel));
        files
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use super::*;
    use crate::scan_dir;

    fn write(root: &Path, rel: &str) {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, rel).unwrap();
    }

    #[test]
    fn plan_lists_winning_sources_with_overwrite_on_top() {
        let (mod_dir, overwrite) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        write(mod_dir.path(), "x/y.esp");
        write(overwrite.path(), "x/Y.esp");

        let plan = MountPlan {
            target: "target".into(),
            layers: vec![mod_dir.path().to_path_buf()],
            overwrite: Some(overwrite.path().to_path_buf()),
            keep_mods: false,
            extra: Vec::new(),
            nested: false,
        };
        let scans: Vec<_> = plan.all_layers().map(|p| scan_dir(p).unwrap()).collect();
        let files = plan.files(&Overlay::resolve(&scans));

        assert_eq!(files.len(), 1);
        assert_eq!(files[0].rel, "x/Y.esp");
        assert_eq!(files[0].source, overwrite.path().join("x").join("Y.esp"));
    }

    #[test]
    fn nested_layers_get_folders_of_their_own() {
        let (mods, overwrite) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (a, b) = (mods.path().join("A"), mods.path().join("B"));
        write(&a, "ModConfig.json");
        write(&b, "ModConfig.json");
        write(overwrite.path(), "A/new.json");

        let plan = MountPlan {
            layers: vec![a.clone(), b.clone()],
            overwrite: Some(overwrite.path().into()),
            nested: true,
            ..MountPlan::default()
        };
        let scans = [scan_dir(&a).unwrap(), scan_dir(&b).unwrap(), scan_dir(overwrite.path()).unwrap()];
        assert_eq!(plan.layer_dirs(), [Some("A"), Some("B")]);
        let files = plan.files(&Overlay::resolve_in(&scans, &plan.layer_dirs()));

        let got: Vec<(&str, &Path)> = files.iter().map(|f| (f.rel.as_str(), f.source.as_path())).collect();
        let (a_json, b_json, new) =
            (a.join("ModConfig.json"), b.join("ModConfig.json"), overwrite.path().join("A").join("new.json"));
        assert_eq!(
            got,
            [
                ("A/ModConfig.json", a_json.as_path()),
                ("A/new.json", new.as_path()),
                ("B/ModConfig.json", b_json.as_path())
            ]
        );
    }
}
