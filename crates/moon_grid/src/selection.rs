//! Row selection with the usual desktop rules: click, Ctrl+click, Shift+click.
//!
//! Selection is by [`ModId`], so it survives reorders, filtering and sorting. Ranges use the
//! *visible* order: Shift+click selects what the user sees between the two rows, not a range
//! of priorities that may include hidden mods.

use moon_core::{ModId, ModList};
use rustc_hash::FxHashSet;

use crate::ViewState;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    ids: Vec<ModId>,
    anchor: Option<ModId>,
    cursor: Option<ModId>,
}

impl Selection {
    pub fn contains(&self, id: ModId) -> bool {
        self.ids.contains(&id)
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn ids(&self) -> &[ModId] {
        &self.ids
    }

    pub fn cursor(&mut self) -> Option<ModId> {
        self.cursor.filter(|id| self.contains(*id))
    }

    pub fn clear(&mut self) {
        self.ids.clear();
        self.anchor = None;
        self.cursor = None;
    }

    /// Select every id of `visible` (Ctrl+A), in display order.
    pub fn select_all(&mut self, visible: &[ModId]) {
        self.ids = visible.to_vec();
        self.anchor = visible.first().copied();
        self.cursor = self.anchor;
    }

    /// Handle a click on `id`. `visible` is the displayed order of ids.
    pub fn click(&mut self, id: ModId, ctrl: bool, shift: bool, visible: &[ModId]) {
        self.cursor = Some(id);
        match (shift, self.anchor) {
            (true, Some(anchor)) => {
                let range = range_between(visible, anchor, id);
                if !ctrl {
                    self.ids.clear();
                }
                for id in range {
                    if !self.ids.contains(&id) {
                        self.ids.push(id);
                    }
                }
                // The anchor stays, so the next Shift+click extends from the same row.
            }
            _ if ctrl => {
                match self.ids.iter().position(|s| *s == id) {
                    Some(at) => drop(self.ids.remove(at)),
                    None => self.ids.push(id),
                }
                self.anchor = Some(id);
            }
            _ => {
                self.ids = vec![id];
                self.anchor = Some(id);
            }
        }
    }

    /// The mods a drag starting on `id` moves: the selection if `id` is part of it (in list
    /// order), otherwise just `id`. Matches file managers: dragging an unselected row does
    /// not drag the selection.
    pub fn drag_set(&self, id: ModId, list: &ModList) -> Vec<ModId> {
        if !self.contains(id) {
            return vec![id];
        }
        list.entries().iter().map(|e| e.id).filter(|e| self.contains(*e)).collect()
    }

    /// Include the contents of each dragged folded separator without selecting hidden rows.
    pub fn drag_rows(&self, id: ModId, list: &ModList, view: &ViewState) -> Vec<ModId> {
        let ids = self.drag_set(id, list);
        if !view.drags_group(&ids) {
            return ids;
        }
        let mut moving: FxHashSet<_> = ids.iter().copied().collect();
        for separator in ids {
            if view.collapsed.contains(&separator)
                && let Some(group) = list.separator_group(separator)
            {
                moving.extend(list.entries()[group].iter().map(|entry| entry.id));
            }
        }
        list.entries().iter().map(|entry| entry.id).filter(|id| moving.contains(id)).collect()
    }

    /// Forget ids that are no longer in the list (after a refresh).
    pub fn retain_existing(&mut self, list: &ModList) {
        self.ids.retain(|id| list.get(*id).is_some());
        if self.anchor.is_some_and(|a| list.get(a).is_none()) {
            self.anchor = None;
        }
    }
}

/// Ids from `a` to `b` inclusive in `visible` order, whichever comes first.
fn range_between(visible: &[ModId], a: ModId, b: ModId) -> Vec<ModId> {
    let (Some(i), Some(j)) = (visible.iter().position(|v| *v == a), visible.iter().position(|v| *v == b)) else {
        return vec![b];
    };
    visible[i.min(j)..=i.max(j)].to_vec()
}

#[cfg(test)]
mod tests {
    use moon_core::ModKind;

    use super::*;

    #[test]
    fn click_ctrl_shift() {
        let mut list = ModList::new();
        let ids: Vec<_> = (0..5).map(|i| list.push(&i.to_string(), true, ModKind::Regular)).collect();
        let visible = [ids[4], ids[3], ids[2], ids[1], ids[0]]; // descending view
        let mut sel = Selection::default();

        sel.click(ids[3], false, false, &visible);
        sel.click(ids[1], false, true, &visible);
        assert_eq!(sel.ids(), [ids[3], ids[2], ids[1]]);

        sel.click(ids[2], true, false, &visible);
        assert!(!sel.contains(ids[2]));
        // Drag set comes back in list (priority) order.
        assert_eq!(sel.drag_set(ids[3], &list), [ids[1], ids[3]]);
        assert_eq!(sel.drag_set(ids[0], &list), [ids[0]]);
    }
}
