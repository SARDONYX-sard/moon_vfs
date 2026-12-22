//! Which rows the grid shows, in which order.

use std::cmp::Ordering;

use moon_core::{ModEntry, ModId, ModKind, ModList};
use rustc_hash::FxHashSet;
use serde::{Deserialize, Serialize};

/// How dragging rows behaves. See the crate docs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GridMode {
    #[default]
    Relative,
    Absolute,
}

/// The column the grid is sorted by.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortBy {
    /// The list order itself.
    #[default]
    Priority,
    /// A column by its id; values come from the column (see [`visible_rows`]).
    Column(String),
}

/// A sortable value of a cell. Numbers sort numerically, so "10" comes after "9".
#[derive(Debug, Clone, PartialEq, PartialOrd)]
pub enum SortValue {
    Int(i64),
    Text(String),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EnabledFilter {
    #[default]
    All,
    Active,
    Inactive,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VersionFilter {
    #[default]
    All,
    Older,
    Latest,
    Unknown,
    Newer,
}

/// What the user chose to see. Persisted with the GUI settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewState {
    pub mode: GridMode,
    /// Case-insensitive substring of the mod name; empty = no filter.
    pub filter: String,
    #[serde(default)]
    pub enabled_filter: EnabledFilter,
    #[serde(default)]
    pub version_filter: VersionFilter,
    pub sort: SortBy,
    pub ascending: bool,
    /// Column order, widths and hidden columns.
    #[serde(default)]
    pub columns: crate::ColumnLayout,
    /// Separators whose group is folded away (only in priority order, as in MO2).
    #[serde(skip)]
    pub collapsed: FxHashSet<ModId>,
}

impl ViewState {
    pub fn new() -> Self {
        Self { ascending: true, ..Default::default() }
    }

    /// Whether both views show the same rows in the same order (the column layout aside):
    /// resizing a column must not rebuild the rows.
    pub fn same_rows(&self, other: &Self) -> bool {
        self.mode == other.mode
            && self.filter == other.filter
            && self.enabled_filter == other.enabled_filter
            && self.version_filter == other.version_filter
            && self.sort == other.sort
            && self.ascending == other.ascending
            && self.collapsed == other.collapsed
    }

    pub fn is_filtered(&self) -> bool {
        !self.filter.trim().is_empty() || self.has_details()
    }

    pub fn has_details(&self) -> bool {
        self.enabled_filter != EnabledFilter::All || self.version_filter != VersionFilter::All
    }

    pub fn clear_details(&mut self) {
        self.enabled_filter = EnabledFilter::All;
        self.version_filter = VersionFilter::All;
    }

    /// A header click: the same column flips direction, another column starts ascending.
    pub fn click_header(&mut self, sort: SortBy) {
        if self.sort == sort {
            self.ascending = !self.ascending;
        } else {
            self.sort = sort;
            self.ascending = true;
        }
    }

    /// Back to the draggable view (d-merge's "unlock").
    pub fn reset_order(&mut self) {
        self.sort = SortBy::Priority;
        self.ascending = true;
        self.filter.clear();
        self.clear_details();
    }

    pub(crate) fn drags_group(&self, ids: &[ModId]) -> bool {
        ids.iter().any(|id| self.collapsed.contains(id))
    }

    pub fn toggle_collapsed(&mut self, separator: ModId) {
        if !self.collapsed.remove(&separator) {
            self.collapsed.insert(separator);
        }
    }

    /// Unfold the group `id` is in, so its row can be shown. Returns whether it was folded.
    pub fn unfold_to(&mut self, id: ModId, list: &ModList) -> bool {
        let entries = list.entries();
        let Some(at) = entries.iter().position(|e| e.id == id) else { return false };
        // A separator's own row is never hidden: only what is above the entry can hide it.
        entries[at].kind != ModKind::Separator
            && entries[..at]
                .iter()
                .rfind(|e| e.kind == ModKind::Separator)
                .is_some_and(|separator| self.collapsed.remove(&separator.id))
    }
}

/// Indexes into `list.entries()` of the rows to show, in display order.
///
/// `sort_value(column, entry)` supplies cell values for [`SortBy::Column`]; it is only called
/// when sorting by a column, so priority views cost nothing extra.
///
/// Rows are recomputed per frame by the GUI. For a few thousand mods this is well below a
/// millisecond; caching it would add invalidation bugs for no visible gain.
pub fn visible_rows(
    list: &ModList,
    view: &ViewState,
    mut sort_value: impl FnMut(&str, &ModEntry) -> SortValue,
) -> Vec<usize> {
    let needle = view.filter.trim();
    let entries = list.entries();
    let mut rows: Vec<usize> = if !view.is_filtered() {
        unfolded(entries, view)
    } else {
        // A filter shows matches even inside collapsed groups: the user is looking for them.
        (0..entries.len())
            .filter(|&i| {
                contains_ignore_case(&entries[i].name, needle)
                    && (!view.has_details() || entries[i].kind == ModKind::Regular)
                    && match view.enabled_filter {
                        EnabledFilter::All => true,
                        EnabledFilter::Active => entries[i].is_active_layer(),
                        EnabledFilter::Inactive => !entries[i].enabled,
                    }
            })
            .collect()
    };

    match &view.sort {
        SortBy::Priority => {}
        SortBy::Column(column) => {
            let mut keyed: Vec<(SortValue, usize)> =
                rows.iter().map(|&i| (sort_value(column, &entries[i]), i)).collect();
            // Stable on ties: equal values keep priority order, which reads naturally.
            keyed.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(Ordering::Equal));
            rows = keyed.into_iter().map(|(_, i)| i).collect();
        }
    }
    if !view.ascending {
        rows.reverse();
    }
    rows
}

/// Case-insensitive `haystack.contains(needle)`.
///
/// Runs for every row on every frame while a filter is typed, so the ASCII case (mod names are
/// almost always ASCII) compares bytes in place instead of lowercasing a copy of each name.
fn contains_ignore_case(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle.is_ascii() {
        let (h, n) = (haystack.as_bytes(), needle.as_bytes());
        return h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n));
    }
    haystack.to_lowercase().contains(&needle.to_lowercase())
}

/// All rows except those inside collapsed separator groups.
fn unfolded(entries: &[ModEntry], view: &ViewState) -> Vec<usize> {
    let mut rows = Vec::with_capacity(entries.len());
    let mut folded = false;
    for (i, entry) in entries.iter().enumerate() {
        if entry.kind == ModKind::Separator {
            folded = view.collapsed.contains(&entry.id);
            rows.push(i);
        } else if !folded {
            rows.push(i);
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list() -> ModList {
        let mut list = ModList::new();
        for name in ["b", "Group_separator", "a10", "a9"] {
            list.push(name, true, ModKind::Regular);
        }
        list
    }

    fn no_values(_: &str, _: &ModEntry) -> SortValue {
        SortValue::Int(0)
    }

    #[test]
    fn collapsed_groups_hide_unless_filtered() {
        let list = list();
        let mut view = ViewState::new();
        view.toggle_collapsed(list.entries()[1].id);
        assert_eq!(visible_rows(&list, &view, no_values), [0, 1]);

        view.filter = "A".into();
        assert_eq!(visible_rows(&list, &view, no_values), [2, 3]);
    }

    #[test]
    fn unfolds_only_the_group_that_hides_the_mod() {
        let mut list = ModList::new();
        let top = list.push("top", true, ModKind::Regular);
        let first = list.push("First", true, ModKind::Separator);
        list.push("a", true, ModKind::Regular);
        let last = list.push("Last", true, ModKind::Separator);
        let new = list.push("new", false, ModKind::Regular);
        let mut view = ViewState::new();
        view.collapsed.extend([first, last]);
        assert!(!view.unfold_to(top, &list));
        assert!(!view.unfold_to(last, &list));
        assert!(view.unfold_to(new, &list));
        assert!(!view.unfold_to(new, &list));
        assert_eq!(visible_rows(&list, &view, no_values), [0, 1, 3, 4]);
    }

    #[test]
    fn column_sort_is_numeric_and_header_click_flips() {
        let list = list();
        let mut view = ViewState::new();
        view.click_header(SortBy::Column("num".into()));
        let digits = |_: &str, e: &ModEntry| {
            SortValue::Int(e.name.trim_start_matches(|c: char| !c.is_ascii_digit()).parse().unwrap_or(0))
        };
        assert_eq!(visible_rows(&list, &view, digits), [0, 1, 3, 2]);

        view.click_header(SortBy::Column("num".into()));
        assert!(!view.ascending);
        assert_eq!(visible_rows(&list, &view, digits), [2, 3, 1, 0]);
    }
}
