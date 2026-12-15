//! The conflicting files of one mod, file by file: MO2's mod information › Conflicts tab
//! ("winning file conflicts", "losing file conflicts", files without conflicts).

use std::sync::Arc;

use moon_overlay::{LayerConflicts, ModFiles};

use super::Session;
use crate::ModId;

#[derive(Debug, Clone, Default)]
/// The other side of each conflict is a mod, or `None` for the overwrite directory.
pub struct FileConflicts {
    /// Files this mod provides that also exist in lower mods: (path, the mods it beats).
    pub winning: Vec<(Arc<str>, Vec<Option<ModId>>)>,
    /// Files of this mod that a higher mod provides: (path, the winner).
    pub losing: Vec<(Arc<str>, Option<ModId>)>,
    /// Files no other active mod has.
    pub unique: Vec<Arc<str>>,
}

impl Session {
    /// The conflicts of a mod, by file. Empty for a mod that is not active: inactive mods
    /// take no part in the overlay. Computed on demand (one lookup per file of the mod).
    pub fn file_conflicts(&self, id: ModId) -> FileConflicts {
        match (self.layer_of(id), self.files(id)) {
            (Some(layer), Some(files)) => self.conflicts_in(layer, files),
            _ => FileConflicts::default(),
        }
    }

    /// The conflicts of the overwrite directory, by file. It is the top layer, so it only
    /// wins or is unique.
    pub fn overwrite_conflicts(&self) -> FileConflicts {
        self.conflicts_in(self.overwrite_layer(), self.overwrite_files())
    }

    /// Conflict summary of the overwrite directory.
    pub fn overwrite_summary(&self) -> Option<&LayerConflicts> {
        self.overlay().conflicts(self.overwrite_layer())
    }

    /// The overlay layer of the overwrite directory: after every active mod.
    pub fn overwrite_layer(&self) -> u32 {
        self.layers.len() as u32
    }

    fn conflicts_in(&self, layer: u32, files: &ModFiles) -> FileConflicts {
        let mut out = FileConflicts::default();
        let other = |l: u32| self.mod_of_layer(l);
        for file in files.iter() {
            let Some(slot) = self.overlay().get_in(layer, &file.key) else { continue };
            if slot.winner == layer {
                if slot.hidden.is_empty() {
                    out.unique.push(file.rel.clone());
                } else {
                    out.winning.push((file.rel.clone(), slot.hidden.iter().map(|&l| other(l)).collect()));
                }
            } else {
                out.losing.push((file.rel.clone(), other(slot.winner)));
            }
        }
        out
    }
}

impl Session {
    /// The lowest and the highest priority mods that `ids` conflict with (either way), the
    /// selection itself left out: where MO2's "Send to › first / last conflict" go. `None`
    /// when nothing conflicts (the overwrite directory does not count: it cannot be moved
    /// around).
    pub fn conflict_bounds(&self, ids: &[ModId]) -> Option<(ModId, ModId)> {
        // Every mod with one of the files, not only the winners and losers next to each
        // mod: a mod hidden by a third one still shares the file.
        let (mut low, mut high) = (u32::MAX, None);
        for (id, at) in ids.iter().filter_map(|&id| Some((id, self.layer_of(id)?))) {
            for file in self.files(id).into_iter().flat_map(|f| f.iter()) {
                let Some(slot) = self.overlay().get_in(at, &file.key) else { continue };
                for layer in slot.hidden.iter().copied().chain([slot.winner]) {
                    if self.mod_of_layer(layer).is_some_and(|m| !ids.contains(&m)) {
                        low = low.min(layer);
                        high = high.max(Some(layer));
                    }
                }
            }
        }
        // Layers ascend with priority, so the lowest and highest layer are the bounds.
        Some((self.mod_of_layer(low)?, self.mod_of_layer(high?)?))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use crate::{AppHome, GameRegistry, Instance, InstanceConfig, Session};

    #[test]
    fn bounds_are_the_lowest_and_highest_conflicting_mods() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
        let config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
        let instance = Instance::create(&home, &GameRegistry::default(), "I", config).unwrap();
        for (name, file) in [("A", "x.txt"), ("B", "y.txt"), ("C", "x.txt"), ("D", "x.txt"), ("E", "z.txt")] {
            let path = instance.mods_dir().join(name).join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, name).unwrap();
        }
        let mut s = Session::open(instance, "Default").unwrap();
        let ids: Vec<_> = s.mods().entries().iter().map(|e| e.id).collect();
        s.edit(|l| l.set_enabled(&ids, true));
        let id = |n: &str| s.mods().find(n).unwrap().id;
        assert_eq!(s.conflict_bounds(&[id("C")]), Some((id("A"), id("D"))));
        assert_eq!(s.conflict_bounds(&[id("A"), id("D")]), Some((id("C"), id("C"))));
        assert_eq!(s.conflict_bounds(&[id("E")]), None);
    }
}
