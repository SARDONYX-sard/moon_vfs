//! Whether a drag is allowed, and where a drop lands.

use moon_core::{ModId, ModList, Side};

use crate::view::{GridMode, SortBy, ViewState};

/// A drop on a row, as the user sees it on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DropTarget {
    pub row: ModId,
    /// Above or below the row on screen.
    pub side: Side,
}

/// Can rows be dragged in this view?
///
/// * Relative: whenever rows are in priority order (either direction); a filter is fine
///   because a drop is relative to a visible row.
/// * Absolute: only the plain list (no filter, ascending priority), where position = priority.
pub fn can_drag(view: &ViewState) -> bool {
    let priority_order = view.sort == SortBy::Priority;
    match view.mode {
        GridMode::Relative => priority_order,
        GridMode::Absolute => priority_order && view.ascending && !view.is_filtered(),
    }
}

/// Which half of a row the pointer is over: the upper half drops above it.
pub fn drop_side(pointer_y: f32, row_top: f32, row_bottom: f32) -> Side {
    if pointer_y < (row_top + row_bottom) / 2.0 { Side::Before } else { Side::After }
}

impl DropTarget {
    /// Only individual rows can enter a folded group by hovering over its separator.
    pub fn can_expand(self, view: &ViewState, dragged: &[ModId]) -> bool {
        view.collapsed.contains(&self.row) && !view.drags_group(dragged)
    }

    /// The side in priority order: the screen side, flipped in a descending view.
    pub const fn list_side(self, view: &ViewState) -> Side {
        match (view.ascending, self.side) {
            (true, side) => side,
            (false, Side::Before) => Side::After,
            (false, Side::After) => Side::Before,
        }
    }

    /// Apply a drop of `dragged` to `list`. Returns whether the order changed.
    ///
    /// "Above on screen" means lower priority in an ascending view but higher in a descending
    /// one, so the side is flipped for descending views. In absolute mode the drop is turned
    /// into a target priority, which is the same move expressed the way that mode thinks.
    pub fn apply(self, list: &mut ModList, view: &ViewState, dragged: &[ModId]) -> bool {
        if !can_drag(view) || dragged.contains(&self.row) {
            return false;
        }
        let side = self.list_side(view);
        // A group dropped after another folded group belongs after its hidden rows.
        let target = if side == Side::After
            && view.collapsed.contains(&self.row)
            && view.drags_group(dragged)
            && let Some(last) = list.separator_group(self.row).and_then(|group| group.last())
        {
            list.entries()[last].id
        } else {
            self.row
        };
        match view.mode {
            GridMode::Relative => list.move_relative(dragged, target, side),
            GridMode::Absolute => {
                let Some(at) = list.position(target) else { return false };
                // Rows above the target that move away shift the target up by one each.
                let moved_above = dragged.iter().filter_map(|id| list.position(*id)).filter(|&p| p < at).count();
                let at = at.saturating_sub(moved_above).saturating_add(usize::from(side == Side::After));
                list.move_to(dragged, at)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use moon_core::ModKind;

    use super::*;

    fn list() -> (ModList, Vec<ModId>) {
        let mut list = ModList::new();
        let ids = ["a", "b", "c", "d"].iter().map(|n| list.push(n, true, ModKind::Regular)).collect();
        (list, ids)
    }

    fn names(list: &ModList) -> String {
        list.entries().iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn absolute_mode_locks_filtered_or_sorted_views() {
        let mut view = ViewState { mode: GridMode::Absolute, ..ViewState::new() };
        assert!(can_drag(&view));
        view.filter = "x".into();
        assert!(!can_drag(&view));
        view.mode = GridMode::Relative;
        assert!(can_drag(&view));
        view.sort = SortBy::Column("name".into());
        assert!(!can_drag(&view));
    }

    #[test]
    fn both_modes_agree_on_the_plain_list() {
        for mode in [GridMode::Relative, GridMode::Absolute] {
            let (mut l, id) = list();
            let view = ViewState { mode, ..ViewState::new() };
            assert!(DropTarget { row: id[2], side: Side::After }.apply(&mut l, &view, &[id[0], id[1]]));
            assert_eq!(names(&l), "cabd", "{mode:?}");
            assert!(DropTarget { row: id[2], side: Side::Before }.apply(&mut l, &view, &[id[3]]));
            assert_eq!(names(&l), "dcab", "{mode:?}");
        }
    }

    #[test]
    fn hovering_opens_groups_only_for_row_moves() {
        let (_, ids) = list();
        let mut view = ViewState::new();
        view.toggle_collapsed(ids[0]);
        view.toggle_collapsed(ids[2]);
        let target = DropTarget { row: ids[2], side: Side::After };
        assert!(target.can_expand(&view, &[ids[1]]));
        assert!(!target.can_expand(&view, &[ids[0], ids[1]]));
        assert!(!target.can_expand(&view, &[ids[1], ids[2]]));
    }

    #[test]
    fn folded_groups_move_intact_in_priority_order() {
        for (mode, ascending) in [(GridMode::Relative, true), (GridMode::Relative, false), (GridMode::Absolute, true)] {
            let mut list = ModList::new();
            let a = list.push("A", false, ModKind::Separator);
            let x = list.push("x", true, ModKind::Regular);
            let y = list.push("y", false, ModKind::Regular);
            let b = list.push("B", false, ModKind::Separator);
            list.push("z", true, ModKind::Regular);
            let mut view = ViewState { mode, ascending, ..ViewState::new() };
            let mut selection = crate::Selection::default();
            selection.select_all(&[a, y]);
            assert_eq!(selection.drag_rows(a, &list, &view), [a, y]);
            view.toggle_collapsed(a);
            view.toggle_collapsed(b);
            let rows = selection.drag_rows(a, &list, &view);
            assert_eq!(rows, [a, x, y]);
            let side = if ascending { Side::After } else { Side::Before };
            assert!(!DropTarget { row: a, side }.apply(&mut list, &view, &rows));
            assert!(DropTarget { row: b, side }.apply(&mut list, &view, &rows));
            assert_eq!(names(&list), "BzAxy");
            assert_eq!(selection.drag_rows(a, &list, &view), [a, x, y]);
        }
    }

    #[test]
    fn descending_view_flips_the_side() {
        let (mut l, id) = list();
        let view = ViewState { ascending: false, ..ViewState::new() };
        // On screen (descending): d c b a. Drop a above c = higher priority than c.
        assert!(DropTarget { row: id[2], side: Side::Before }.apply(&mut l, &view, &[id[0]]));
        assert_eq!(names(&l), "bcad");
    }

    #[test]
    fn upper_half_drops_before() {
        assert_eq!(drop_side(10.0, 0.0, 30.0), Side::Before);
        assert_eq!(drop_side(20.0, 0.0, 30.0), Side::After);
    }
}
