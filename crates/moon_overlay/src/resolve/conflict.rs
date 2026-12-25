// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Mod Organizer 2 (https://github.com/ModOrganizer2/modorganizer):
// - src/modinfo.h (EConflictFlag: overwrite / overwritten / mixed / redundant)

//! Per-layer conflict summaries: what the conflict column of the mod grid shows.
//!
//! The states follow MO2 so that users moving from MO2 read the flags the same way.

use smallvec::SmallVec;

use super::Slot;

/// Layer indexes. Inline storage for six: most mods share files with a handful of others, and
/// every layer has two of these after each edit of the list.
pub type Layers = SmallVec<u32, 6>;

/// How a layer takes part in file conflicts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ConflictState {
    /// Shares no file with another layer.
    #[default]
    None,
    /// Wins every file it shares (it overwrites others, nothing overwrites it).
    Overwrite,
    /// Loses some shared files and wins none.
    Overwritten,
    /// Wins some shared files and loses others.
    Mixed,
    /// Every file is provided by a higher layer: disabling it changes nothing.
    Redundant,
}

/// Conflict summary of one layer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LayerConflicts {
    pub state: ConflictState,
    /// Files in the layer.
    pub files: u32,
    /// Files this layer wins over at least one lower layer.
    pub overwrites: u32,
    /// Files this layer provides but a higher layer wins.
    pub overwritten: u32,
    /// Layers this one hides files of, ascending, without duplicates.
    pub wins_over: Layers,
    /// Layers that hide files of this one, ascending, without duplicates.
    pub loses_to: Layers,
}

/// Build the summaries from the resolved slots.
///
/// Only the winner of a slot counts as overwriting: a middle layer whose file is hidden by a
/// higher one does not "overwrite" the lower one in the result, the winner does. This matches
/// what the user sees in the game.
pub(super) fn compute<'a>(file_counts: &[u32], slots: impl Iterator<Item = &'a Slot>) -> Vec<LayerConflicts> {
    let mut out: Vec<LayerConflicts> =
        file_counts.iter().map(|&files| LayerConflicts { files, ..Default::default() }).collect();

    for slot in slots.filter(|s| !s.hidden.is_empty()) {
        let winner = &mut out[slot.winner as usize];
        winner.overwrites = winner.overwrites.saturating_add(1);
        for &loser in &slot.hidden {
            collect(&mut winner.wins_over, loser);
        }
        for &loser in &slot.hidden {
            let loser = &mut out[loser as usize];
            loser.overwritten = loser.overwritten.saturating_add(1);
            collect(&mut loser.loses_to, slot.winner);
        }
    }

    for layer in &mut out {
        // A long list may still hold duplicates (see `collect`); sorting once at the end is
        // cheaper than keeping a set per layer while iterating.
        layer.wins_over.sort_unstable();
        layer.wins_over.dedup();
        layer.loses_to.sort_unstable();
        layer.loses_to.dedup();
        layer.state = state_of(layer);
    }
    out
}

/// Add `layer` to `list`. Mods share many files with the same few others: a short list is
/// searched first and so stays inline, a long one takes duplicates until it is sorted.
fn collect(list: &mut Layers, layer: u32) {
    if list.len() > 8 || !list.contains(&layer) {
        list.push(layer);
    }
}

const fn state_of(layer: &LayerConflicts) -> ConflictState {
    match (layer.overwrites > 0, layer.overwritten > 0) {
        (_, true) if layer.overwritten == layer.files => ConflictState::Redundant,
        (true, true) => ConflictState::Mixed,
        (true, false) => ConflictState::Overwrite,
        (false, true) => ConflictState::Overwritten,
        (false, false) => ConflictState::None,
    }
}
