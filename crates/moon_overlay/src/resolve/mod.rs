//! Combining scanned mods into one virtual directory.
//!
//! Input: layers in ascending priority (index 0 is the lowest). Output: for every virtual file,
//! the layer that wins it and the layers it hides. This is the same rule as MO2 and usvfs: a
//! later (higher priority) layer replaces a file of an earlier one.

mod conflict;
mod relation;

use std::{borrow::Cow, sync::Arc};

use rustc_hash::FxHashMap;
use smallvec::SmallVec;

pub use self::{
    conflict::{ConflictState, LayerConflicts, Layers},
    relation::Relation,
};
use crate::{path::fold_into, scan::ModFiles};

/// The folder of the virtual directory one layer is shown in (see [`Overlay::resolve_in`]).
#[derive(Debug, PartialEq, Eq)]
pub struct LayerDir {
    /// As given (the mod's folder name).
    pub name: Arc<str>,
    /// Folded (see [`crate::path`]).
    pub key: Arc<str>,
}

/// Who provides one virtual file.
#[derive(Debug, Clone)]
pub struct Slot {
    /// Display path of the winning layer's file, below [`Self::dir`] when it has one.
    pub rel: Arc<str>,
    /// Index of the winning layer.
    pub winner: u32,
    /// Lower priority layers that also provide the file, lowest first. Inline storage for two:
    /// most conflicting files are shared by two or three mods, so this rarely allocates.
    pub hidden: SmallVec<u32, 2>,
    /// The layer folder the file is in, shared by all its files; `None`: the target's root.
    pub dir: Option<Arc<LayerDir>>,
}

impl Slot {
    /// The display path in the virtual directory: [`Self::rel`] below [`Self::dir`]. Borrowed
    /// unless the file is in a layer folder.
    pub fn path(&self) -> Cow<'_, str> {
        match &self.dir {
            Some(dir) => Cow::Owned(format!("{}/{}", dir.name, self.rel)),
            None => Cow::Borrowed(&self.rel),
        }
    }

    /// [`Self::path`] as a shared string: the same allocation as [`Self::rel`] when the file
    /// is not in a layer folder.
    pub fn path_arc(&self) -> Arc<str> {
        match &self.dir {
            Some(_) => Arc::from(&*self.path()),
            None => Arc::clone(&self.rel),
        }
    }
}

/// Files of one layer folder, keyed below it.
type DirFiles = (Arc<LayerDir>, FxHashMap<Arc<str>, Slot>);

/// The resolved virtual directory.
///
/// Holds only `Arc<str>` clones of the scanned keys, so it is cheap to rebuild after every
/// reorder and does not borrow the scans (the GUI can keep both without lifetimes).
///
/// Layers shown in a folder of their own (Reloaded-II's mods) keep their files keyed below
/// that folder, in a map per folder: their scans are shared as they are, without a copy of
/// every path with the folder in front.
#[derive(Debug, Clone, Default)]
pub struct Overlay {
    /// Files at the target's root and below folders no layer is shown in.
    root: FxHashMap<Arc<str>, Slot>,
    /// Files of each layer folder.
    dirs: Vec<DirFiles>,
    /// Index into `dirs` by the folder's folded name.
    dir_index: FxHashMap<Arc<str>, u32>,
    /// Index into `dirs` of each layer's folder, by layer; [`NO_DIR`]: the root.
    layer_dirs: Vec<u32>,
    conflicts: Vec<LayerConflicts>,
}

/// A layer shown at the target's root.
const NO_DIR: u32 = u32::MAX;

impl Overlay {
    /// Resolve `layers`, given in ascending priority.
    ///
    /// Cost: one hash insert per file of every layer; no I/O. A layer may be empty (a disabled
    /// slot is better left out by the caller, but an empty one is harmless).
    pub fn resolve<'a>(layers: impl IntoIterator<Item = &'a ModFiles>) -> Self {
        Self::resolve_in(layers, &[])
    }

    /// [`Self::resolve`] with layer `i` shown in the folder `dirs[i]` of the virtual directory
    /// (`None`, or no entry: at the root). A root layer's files below such a folder (the
    /// overwrite directory's) take part in it.
    pub fn resolve_in<'a>(layers: impl IntoIterator<Item = &'a ModFiles>, dirs: &[Option<&str>]) -> Self {
        let layers: Vec<&ModFiles> = layers.into_iter().collect();
        let mut overlay = Self::default();
        let layer_dirs: Vec<u32> = (0..layers.len()).map(|i| overlay.dir_of(dirs.get(i).copied().flatten())).collect();
        overlay.layer_dirs = layer_dirs;
        let root_layers = overlay.layer_dirs.iter().filter(|&&d| d == NO_DIR).count();
        let capacity =
            layers.iter().zip(&overlay.layer_dirs).filter(|(_, d)| **d == NO_DIR).map(|(l, _)| l.len()).sum();
        overlay.root.reserve(if root_layers == 0 { 0 } else { capacity });

        for (index, layer) in layers.iter().enumerate() {
            let at = index as u32;
            let dir = overlay.layer_dirs[index];
            if dir != NO_DIR {
                let (folder, files) = &mut overlay.dirs[dir as usize];
                files.reserve(layer.len());
                for file in layer.iter() {
                    insert(files, &file.key, &file.rel, at, Some(&*folder));
                }
                continue;
            }
            for file in layer.iter() {
                // A root file below a layer folder: keyed below that folder (a copy of the
                // shorter path: only the overwrite directory has such files, and few).
                let below =
                    file.key.split_once('/').and_then(|(first, rest)| Some((*overlay.dir_index.get(first)?, rest)));
                match below {
                    Some((d, key)) => {
                        let rel = file.rel.split_once('/').map_or(&*file.rel, |(_, rest)| rest);
                        let (folder, files) = &mut overlay.dirs[d as usize];
                        insert(files, &Arc::from(key), &Arc::from(rel), at, Some(&*folder));
                    }
                    None => insert(&mut overlay.root, &file.key, &file.rel, at, None),
                }
            }
        }

        let file_counts: Vec<u32> = layers.iter().map(|l| l.len() as u32).collect();
        overlay.conflicts = conflict::compute(&file_counts, overlay.slots());
        overlay
    }

    /// The index into `dirs` of the folder `name`, added when new; [`NO_DIR`] for `None`.
    fn dir_of(&mut self, name: Option<&str>) -> u32 {
        let Some(name) = name else { return NO_DIR };
        let mut key = String::with_capacity(name.len());
        fold_into(name, &mut key);
        if let Some(&d) = self.dir_index.get(key.as_str()) {
            return d;
        }
        let d = self.dirs.len() as u32;
        let dir = Arc::new(LayerDir { name: Arc::from(name), key: Arc::from(key) });
        self.dir_index.insert(Arc::clone(&dir.key), d);
        self.dirs.push((dir, FxHashMap::default()));
        d
    }

    /// The slot of a folded key (see [`crate::path::fold`]) of the virtual directory.
    pub fn get(&self, key: &str) -> Option<&Slot> {
        if let Some((first, rest)) = key.split_once('/')
            && let Some(&d) = self.dir_index.get(first)
        {
            return self.dirs[d as usize].1.get(rest);
        }
        self.root.get(key)
    }

    /// The slot of the folded key `key` of layer `layer`'s files (as scanned, without the
    /// layer's folder).
    pub fn get_in(&self, layer: u32, key: &str) -> Option<&Slot> {
        match self.layer_dirs.get(layer as usize) {
            Some(&d) if d != NO_DIR => self.dirs[d as usize].1.get(key),
            _ => self.get(key),
        }
    }

    /// The layer that provides a folded key.
    pub fn winner(&self, key: &str) -> Option<u32> {
        self.get(key).map(|slot| slot.winner)
    }

    /// Every virtual file, by its folded key, and its slot, in no particular order. The key
    /// is the scan's own (a refcount increment) unless the file is in a layer folder; use
    /// [`Self::slots`] when the keys are not needed.
    pub fn iter(&self) -> impl Iterator<Item = (Arc<str>, &Slot)> {
        let root = self.root.iter().map(|(key, slot)| (Arc::clone(key), slot));
        let dirs = self.dirs.iter().flat_map(|(dir, files)| {
            files.iter().map(move |(key, slot)| (Arc::from(format!("{}/{key}", dir.key)), slot))
        });
        root.chain(dirs)
    }

    /// Every slot, in no particular order: [`Self::iter`] without building keys.
    pub fn slots(&self) -> impl Iterator<Item = &Slot> {
        self.root.values().chain(self.dirs.iter().flat_map(|(_, files)| files.values()))
    }

    /// Number of virtual files.
    pub fn len(&self) -> usize {
        self.root.len().saturating_add(self.dirs.iter().map(|(_, files)| files.len()).sum::<usize>())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Conflict summary of a layer, `None` for an index that was not resolved.
    pub fn conflicts(&self, layer: u32) -> Option<&LayerConflicts> {
        self.conflicts.get(layer as usize)
    }

    /// Conflict summaries of all layers, by layer index.
    pub fn all_conflicts(&self) -> &[LayerConflicts] {
        &self.conflicts
    }
}

/// Put the file `key` of layer `at` into `files`: it wins over what lower layers put there.
/// Cloning the strings is a refcount increment, not an allocation.
fn insert(files: &mut FxHashMap<Arc<str>, Slot>, key: &Arc<str>, rel: &Arc<str>, at: u32, dir: Option<&Arc<LayerDir>>) {
    files
        .entry(Arc::clone(key))
        .and_modify(|slot| {
            slot.hidden.push(slot.winner);
            slot.winner = at;
            slot.rel = Arc::clone(rel);
        })
        .or_insert_with(|| Slot { rel: Arc::clone(rel), winner: at, hidden: SmallVec::new(), dir: dir.cloned() });
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use super::*;
    use crate::{path::fold, scan_dir, scan_dirs};

    fn write(root: &Path, rel: &str) {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, rel).unwrap();
    }

    #[test]
    fn higher_layer_wins_and_states_follow_mo2() {
        let dirs: Vec<_> = (0..3).map(|_| tempfile::tempdir().unwrap()).collect();
        // low: a, b      mid: A (case differs), c      high: a, b
        write(dirs[0].path(), "a.txt");
        write(dirs[0].path(), "b.txt");
        write(dirs[1].path(), "A.TXT");
        write(dirs[1].path(), "c.txt");
        write(dirs[2].path(), "a.txt");
        write(dirs[2].path(), "b.txt");

        let roots: Vec<_> = dirs.iter().map(|d| d.path().to_path_buf()).collect();
        let scans: Vec<_> = scan_dirs(&roots).into_iter().map(Result::unwrap).collect();
        let overlay = Overlay::resolve(&scans);

        assert_eq!(overlay.len(), 3);
        assert_eq!(overlay.winner(&fold("A.txt")), Some(2));
        assert_eq!(&overlay.get("a.txt").unwrap().hidden[..], [0, 1]);

        let state = |i| overlay.conflicts(i).unwrap().state;
        assert_eq!(state(0), ConflictState::Redundant);
        assert_eq!(state(1), ConflictState::Overwritten);
        assert_eq!(state(2), ConflictState::Overwrite);
        assert_eq!(overlay.conflicts(2).unwrap().wins_over, [0, 1]);
    }

    #[test]
    fn layers_in_folders_share_their_scans_and_meet_the_root_layers_files() {
        let dirs: Vec<_> = (0..3).map(|_| tempfile::tempdir().unwrap()).collect();
        write(dirs[0].path(), "ModConfig.json");
        write(dirs[1].path(), "ModConfig.json");
        write(dirs[1].path(), "x.dll");
        // The overwrite directory: a file in B's folder and one at the root.
        write(dirs[2].path(), "B/x.dll");
        write(dirs[2].path(), "log.txt");
        let scans: Vec<_> = dirs.iter().map(|d| scan_dir(d.path()).unwrap()).collect();
        let overlay = Overlay::resolve_in(&scans, &[Some("A"), Some("B")]);

        assert_eq!(overlay.len(), 4);
        let mut keys: Vec<String> = overlay.iter().map(|(k, _)| k.to_string()).collect();
        keys.sort();
        assert_eq!(keys, ["a/modconfig.json", "b/modconfig.json", "b/x.dll", "log.txt"]);
        let x = overlay.get("b/x.dll").unwrap();
        assert_eq!((x.winner, &x.hidden[..], &*x.path()), (2, &[1][..], "B/x.dll"));
        // The scans' own keys, looked up in their layer.
        assert_eq!(overlay.get_in(0, "modconfig.json").unwrap().path(), "A/ModConfig.json");
        assert_eq!(overlay.get_in(1, "x.dll").unwrap().winner, 2);
        assert!(Arc::ptr_eq(&overlay.get("a/modconfig.json").unwrap().rel, &scans[0].iter().next().unwrap().rel));
        assert_eq!(overlay.conflicts(1).unwrap().state, ConflictState::Overwritten);
    }

    #[test]
    fn mixed_state() {
        let dirs: Vec<_> = (0..3).map(|_| tempfile::tempdir().unwrap()).collect();
        write(dirs[0].path(), "a");
        write(dirs[1].path(), "a");
        write(dirs[1].path(), "b");
        write(dirs[2].path(), "b");
        let scans: Vec<_> = dirs.iter().map(|d| scan_dir(d.path()).unwrap()).collect();
        let overlay = Overlay::resolve(&scans);
        assert_eq!(overlay.conflicts(1).unwrap().state, ConflictState::Mixed);
    }
}
