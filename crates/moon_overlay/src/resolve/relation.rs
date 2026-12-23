//! What every other layer is to one picked layer, counted in files: the data behind the
//! grid's "select a mod, see who it fights with" view (row tints and the lines between rows).
//!
//! Computed on demand for one layer instead of stored for every pair: the pairs grow with the
//! square of the layers, while the user looks at one mod at a time.

use rustc_hash::FxHashMap;

use super::Overlay;

/// How one layer relates to the picked layer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Relation {
    /// The other layer.
    pub layer: u32,
    /// Files of this layer that the picked layer replaces.
    pub overridden_by_picked: u32,
    /// Files of the picked layer that this layer replaces.
    pub overrides_picked: u32,
}

impl Relation {
    /// Files the two layers share.
    pub const fn count(self) -> u32 {
        self.overridden_by_picked.saturating_add(self.overrides_picked)
    }
}

impl Overlay {
    /// Every layer sharing a file with `picked`, in ascending layer order.
    ///
    /// Only the winner of a file is counted against the picked layer, as in MO2: when three
    /// layers share a file, the lowest one loses to the top one, not to the middle one.
    pub fn relations(&self, picked: u32) -> Vec<Relation> {
        let mut by_layer: FxHashMap<u32, Relation> = FxHashMap::default();
        let new = |layer| Relation { layer, ..Relation::default() };
        for slot in self.slots() {
            if slot.winner == picked {
                for &hidden in &slot.hidden {
                    let relation = by_layer.entry(hidden).or_insert_with(|| new(hidden));
                    relation.overridden_by_picked = relation.overridden_by_picked.saturating_add(1);
                }
            } else if slot.hidden.contains(&picked) {
                let relation = by_layer.entry(slot.winner).or_insert_with(|| new(slot.winner));
                relation.overrides_picked = relation.overrides_picked.saturating_add(1);
            }
        }
        let mut out: Vec<Relation> = by_layer.into_values().collect();
        out.sort_unstable_by_key(|r| r.layer);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::{FileEntry, ModFiles};

    fn layer(files: &[&str]) -> ModFiles {
        ModFiles::from_entries(files.iter().map(|f| FileEntry { key: (*f).into(), rel: (*f).into() }).collect())
    }

    #[test]
    fn counts_files_against_the_picked_layer() {
        let layers = [layer(&["a", "b"]), layer(&["a", "c"]), layer(&["b", "c", "d"])];
        let overlay = Overlay::resolve(&layers);
        assert_eq!(
            overlay.relations(1),
            [
                Relation { layer: 0, overridden_by_picked: 1, overrides_picked: 0 },
                Relation { layer: 2, overridden_by_picked: 0, overrides_picked: 1 },
            ]
        );
    }
}
