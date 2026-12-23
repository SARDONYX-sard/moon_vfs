//! Edits the mod grid makes to a list: moving, enabling, separator groups.
//!
//! Two kinds of move exist because the grid has two modes (see `moon_grid`):
//!
//! * [`ModList::move_relative`]: "drop before/after that row" (MO2, freya_extra). Works while the
//!   grid is filtered: hidden rows keep their place and only the dragged ones move.
//! * [`ModList::move_to`]: "put them at priority N" (d-merge's absolute grid, typing a priority).
//!
//! Both move a block: dragged mods keep their relative order, which is what users expect when
//! they drag a multi-selection.

use std::ops::Range;

use rustc_hash::{FxHashMap, FxHashSet};

use super::{ModEntry, ModId, ModKind, ModList};

/// Which side of the target row a drop lands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Before,
    After,
}

impl ModList {
    /// Move `ids` next to `target`, keeping their order.
    ///
    /// Returns `false` and changes nothing when `target` is unknown or one of the moved
    /// entries (dropping a selection onto itself), or when nothing would move.
    pub fn move_relative(&mut self, ids: &[ModId], target: ModId, side: Side) -> bool {
        if ids.contains(&target) || self.position(target).is_none() {
            return false;
        }
        let before = self.ids();
        let Some(moved) = self.take(ids) else { return false };
        // Position of the target *after* the moved entries were removed.
        let Some(at) = self.position(target) else { return false };
        let at = if side == Side::After { at.saturating_add(1) } else { at };
        self.splice_in(at, moved, &before)
    }

    /// Move `ids` so that the first of them gets priority `priority` (clamped to the list).
    ///
    /// Returns `false` when nothing would move.
    pub fn move_to(&mut self, ids: &[ModId], priority: usize) -> bool {
        let before = self.ids();
        let Some(moved) = self.take(ids) else { return false };
        let at = priority.min(self.entries.len());
        self.splice_in(at, moved, &before)
    }

    /// Reorder the whole list to `order` (ids, lowest priority first). Ids missing from
    /// `order` keep their relative order after the given ones; unknown ids are ignored. Used by
    /// widgets that report a full new order after a drag.
    pub fn apply_order(&mut self, order: &[ModId]) {
        let rank = |id: ModId| order.iter().position(|o| *o == id).unwrap_or(usize::MAX);
        // Stable sort: entries missing from `order` keep their relative order.
        self.entries.sort_by_key(|e| rank(e.id));
    }

    /// Reorder like `other` (another profile's list of the same mods), keeping every entry's
    /// enabled state. Entries are matched by kind and name, case ignored; one `other` lacks
    /// stays right after the entry it follows now (or first, when nothing precedes it).
    ///
    /// Returns whether anything moved.
    pub fn order_like(&mut self, other: &Self) -> bool {
        let key = |e: &ModEntry| (e.kind, e.name.to_lowercase());
        let rank: FxHashMap<_, usize> = other.entries.iter().enumerate().map(|(i, e)| (key(e), i)).collect();
        let before = self.ids();
        // (rank of the entry or of the last ranked one before it, unranked after ranked)
        let mut anchor: Option<usize> = None;
        let mut keys: FxHashMap<ModId, (Option<usize>, bool)> = FxHashMap::default();
        for e in &self.entries {
            match rank.get(&key(e)) {
                Some(&r) => {
                    anchor = Some(r);
                    keys.insert(e.id, (Some(r), false));
                }
                None => {
                    keys.insert(e.id, (anchor, true));
                }
            }
        }
        // Stable: unranked entries after one anchor keep their order.
        self.entries.sort_by_key(|e| keys[&e.id]);
        self.ids() != before
    }

    /// Enable or disable entries. Separators cannot be enabled: they are not layers.
    pub fn set_enabled(&mut self, ids: &[ModId], enabled: bool) {
        let ids: FxHashSet<ModId> = ids.iter().copied().collect();
        for entry in self.entries.iter_mut().filter(|e| ids.contains(&e.id)) {
            entry.enabled = enabled && entry.kind != ModKind::Separator;
        }
    }

    /// The entries grouped under a separator: from after it up to the next separator.
    ///
    /// MO2 shows a separator above its group in ascending priority order, so the group is the
    /// run of higher-priority entries that follows it.
    pub fn separator_group(&self, separator: ModId) -> Option<Range<usize>> {
        let start = self.position(separator)?;
        if self.entries[start].kind != ModKind::Separator {
            return None;
        }
        let rest = &self.entries[start.saturating_add(1)..];
        let len = rest.iter().position(|e| e.kind == ModKind::Separator).unwrap_or(rest.len());
        Some(start.saturating_add(1)..start.saturating_add(1).saturating_add(len))
    }

    /// The separator an entry is grouped under, if any.
    pub fn separator_of(&self, id: ModId) -> Option<ModId> {
        let at = self.position(id)?;
        self.entries[..at].iter().rev().find(|e| e.kind == ModKind::Separator).map(|e| e.id)
    }

    /// Remove `ids` from the list; returns how many were removed.
    pub fn remove(&mut self, ids: &[ModId]) -> usize {
        self.take(ids).map_or(0, |taken| taken.len())
    }

    /// Sort `ids` by name among themselves, in UTF-8 byte order (`descending`: reversed): the
    /// places they hold stay theirs, other entries do not move. Returns whether anything moved.
    pub fn sort_by_name(&mut self, ids: &[ModId], descending: bool) -> bool {
        let ids: FxHashSet<ModId> = ids.iter().copied().collect();
        let slots: Vec<usize> = (0..self.entries.len()).filter(|&i| ids.contains(&self.entries[i].id)).collect();
        let mut sorted: Vec<ModEntry> = slots.iter().map(|&i| self.entries[i].clone()).collect();
        // Stable: equal names keep their order, either way.
        sorted.sort_by(|a, b| if descending { b.name.cmp(&a.name) } else { a.name.cmp(&b.name) });
        let mut moved = false;
        for (&slot, entry) in slots.iter().zip(sorted) {
            moved |= self.entries[slot].id != entry.id;
            self.entries[slot] = entry;
        }
        moved
    }

    /// Remove `ids` from the list and return them in list order. `None` if none was found.
    fn take(&mut self, ids: &[ModId]) -> Option<Vec<ModEntry>> {
        // A set: "select all + drag" moves thousands of ids through a list of thousands.
        let ids: FxHashSet<ModId> = ids.iter().copied().collect();
        let mut moved = Vec::with_capacity(ids.len());
        let mut kept = Vec::with_capacity(self.entries.len());
        for entry in self.entries.drain(..) {
            if ids.contains(&entry.id) { moved.push(entry) } else { kept.push(entry) }
        }
        self.entries = kept;
        (!moved.is_empty()).then_some(moved)
    }

    /// Insert `moved` at `at` and report whether the order changed compared to `before`.
    ///
    /// Comparing the id order is O(n) on a list of a few thousand ids: simpler and less
    /// error-prone than reasoning about where the block came from.
    fn splice_in(&mut self, at: usize, moved: Vec<ModEntry>, before: &[ModId]) -> bool {
        self.entries.splice(at..at, moved);
        !self.entries.iter().map(|e| e.id).eq(before.iter().copied())
    }

    fn ids(&self) -> Vec<ModId> {
        self.entries.iter().map(|e| e.id).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list `a b c d e` (lowest first), all enabled, and its ids.
    fn list(names: &[&str]) -> (ModList, Vec<ModId>) {
        let mut list = ModList::new();
        let ids = names.iter().map(|n| list.push(n, true, ModKind::Regular)).collect();
        (list, ids)
    }

    fn names(list: &ModList) -> Vec<&str> {
        list.entries().iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn sorts_the_picked_by_name_in_their_own_places() {
        let (mut l, id) = list(&["d", "x", "b", "y", "あ", "a"]);
        let picked = [id[0], id[2], id[4], id[5]];
        assert!(l.sort_by_name(&picked, false));
        assert_eq!(names(&l), ["a", "x", "b", "y", "d", "あ"]);
        assert!(!l.sort_by_name(&picked, false), "already sorted");
        assert!(l.sort_by_name(&picked, true));
        assert_eq!(names(&l), ["あ", "x", "d", "y", "b", "a"]);
    }

    #[test]
    fn move_relative_keeps_block_order() {
        let (mut l, id) = list(&["a", "b", "c", "d", "e"]);
        assert!(l.move_relative(&[id[3], id[0]], id[1], Side::After));
        assert_eq!(names(&l), ["b", "a", "d", "c", "e"]);
    }

    #[test]
    fn move_relative_onto_itself_or_noop_is_rejected() {
        let (mut l, id) = list(&["a", "b", "c"]);
        assert!(!l.move_relative(&[id[1]], id[1], Side::Before));
        assert!(!l.move_relative(&[id[1]], id[2], Side::Before)); // already right before c
        assert_eq!(names(&l), ["a", "b", "c"]);
    }

    #[test]
    fn move_to_absolute_priority() {
        let (mut l, id) = list(&["a", "b", "c", "d"]);
        assert!(l.move_to(&[id[0]], 2));
        assert_eq!(names(&l), ["b", "c", "a", "d"]);
        assert!(l.move_to(&[id[1]], 99)); // clamped to the end
        assert_eq!(names(&l), ["c", "a", "d", "b"]);
    }

    #[test]
    fn apply_order_puts_unlisted_last() {
        let (mut l, id) = list(&["a", "b", "c"]);
        l.apply_order(&[id[2], id[0]]);
        assert_eq!(names(&l), ["c", "a", "b"]);
    }

    #[test]
    fn separators_group_following_entries_and_cannot_be_enabled() {
        let mut l = ModList::new();
        let sep = l.push("Graphics_separator", true, ModKind::Regular);
        let a = l.push("a", true, ModKind::Regular);
        l.push("Audio_separator", false, ModKind::Regular);
        l.push("b", true, ModKind::Regular);

        let s = l.get(sep).unwrap();
        assert_eq!((s.kind, s.name.as_str(), s.enabled), (ModKind::Separator, "Graphics", false));
        assert_eq!(l.separator_group(sep), Some(1..2));
        assert_eq!(l.separator_of(a), Some(sep));
        assert_eq!(l.active_layers().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    }
}
