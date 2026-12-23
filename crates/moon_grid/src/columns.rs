//! The user's column layout: order, widths and hidden columns, by column id.
//!
//! Stored by id (not by index) so that columns added by a newer version or a plugin appear,
//! and columns that went away are skipped, without resetting the user's choices.

use serde::{Deserialize, Serialize};

/// One column the user changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnState {
    pub id: String,
    /// Width in points; `None` = the column's default.
    pub width: Option<u16>,
    pub hidden: bool,
}

/// The layout: columns in the user's order. A column not listed sits right after the column
/// that precedes it by default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ColumnLayout(pub Vec<ColumnState>);

fn hidden_by_default(id: &str) -> bool {
    matches!(id, "latest_version" | "nexus_id" | "notes" | "installed_at" | "mod_flags" | "content")
}

impl ColumnLayout {
    fn get(&self, id: &str) -> Option<&ColumnState> {
        self.0.iter().find(|c| c.id == id)
    }

    /// The column's state. When it is not listed yet, every column in `ids` (all of them, in
    /// default order) is listed first, in the order drawn: listing one alone would move it.
    fn entry(&mut self, ids: &[&str], id: &str) -> &mut ColumnState {
        if self.get(id).is_none() {
            let drawn: Vec<&str> = self.order(ids).into_iter().map(|i| ids[i]).collect();
            if let Some(&first) = drawn.first() {
                // Moving the first column to the front changes nothing but lists them all.
                self.move_to(&drawn, first, 0);
            }
        }
        let at = match self.0.iter().position(|c| c.id == id) {
            Some(at) => at,
            None => {
                self.0.push(ColumnState { id: id.to_owned(), width: None, hidden: hidden_by_default(id) });
                self.0.len().saturating_sub(1)
            }
        };
        &mut self.0[at]
    }

    /// The indices into `ids` (the available columns, in default order) to draw, in order.
    pub fn order(&self, ids: &[&str]) -> Vec<usize> {
        let mut out: Vec<usize> =
            self.0.iter().filter(|c| !c.hidden).filter_map(|c| ids.iter().position(|id| *id == c.id)).collect();
        // Not after all listed ones: resizing or hiding lists just that column, and the others
        // must not jump ahead of it.
        for i in (0..ids.len()).filter(|&i| self.get(ids[i]).is_none() && !self.is_hidden(ids[i])) {
            let at = (0..i).rev().find_map(|p| out.iter().position(|&o| o == p)).map_or(0, |pos| pos.saturating_add(1));
            out.insert(at, i);
        }
        out
    }

    pub fn width(&self, id: &str) -> Option<f32> {
        self.get(id).and_then(|c| c.width).map(f32::from)
    }

    /// `ids`: every column, in default order.
    pub fn set_width(&mut self, ids: &[&str], id: &str, width: f32) {
        // Whole points: the layout is compared and stored; sub-point widths are noise.
        self.entry(ids, id).width = Some(width.round().clamp(24.0, f32::from(u16::MAX)) as u16);
    }

    /// Back to the column's default width.
    pub fn reset_width(&mut self, id: &str) {
        if let Some(c) = self.0.iter_mut().find(|c| c.id == id) {
            c.width = None;
        }
    }

    pub fn is_hidden(&self, id: &str) -> bool {
        self.get(id).map_or_else(|| hidden_by_default(id), |c| c.hidden)
    }

    /// `ids`: every column, in default order.
    pub fn set_hidden(&mut self, ids: &[&str], id: &str, hidden: bool) {
        self.entry(ids, id).hidden = hidden;
    }

    /// Move column `id` to position `to` of the shown order `shown` (column ids as drawn).
    /// Every shown column gets listed, so the order is fully the user's afterwards.
    pub fn move_to(&mut self, shown: &[&str], id: &str, to: usize) {
        let mut order: Vec<&str> = shown.iter().copied().filter(|c| *c != id).collect();
        order.insert(to.min(order.len()), id);
        let mut next: Vec<ColumnState> = order
            .iter()
            .map(|c| {
                self.get(c).cloned().unwrap_or_else(|| ColumnState {
                    id: (*c).to_owned(),
                    width: None,
                    hidden: self.is_hidden(c),
                })
            })
            .collect();
        // Hidden (and unknown) columns keep their state, after the shown ones.
        next.extend(self.0.iter().filter(|c| !order.contains(&c.id.as_str())).cloned());
        self.0 = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDS: [&str; 4] = ["enabled", "name", "files", "priority"];

    #[test]
    fn default_order_is_the_registry_order() {
        assert_eq!(ColumnLayout::default().order(&IDS), [0, 1, 2, 3]);
    }

    #[test]
    fn moved_hidden_and_unknown_columns() {
        let mut layout = ColumnLayout::default();
        layout.move_to(&IDS, "priority", 1);
        assert_eq!(layout.order(&IDS), [0, 3, 1, 2]);
        layout.set_hidden(&IDS, "files", true);
        assert_eq!(layout.order(&IDS), [0, 3, 1]);
        // A column that no longer exists is skipped; a new one follows its default neighbour.
        let newer = ["enabled", "name", "priority", "version"];
        assert_eq!(layout.order(&newer), [0, 2, 3, 1]);
    }

    #[test]
    fn metadata_is_opt_in_even_for_existing_layouts() {
        let ids = ["name", "version", "latest_version", "nexus_id", "notes", "installed_at", "mod_flags", "content"];
        let mut layout = ColumnLayout::default();
        assert_eq!(layout.order(&ids), [0, 1]);
        layout.set_width(&ids, "version", 100.0);
        for (i, id) in ids.iter().enumerate().skip(2) {
            assert!(layout.is_hidden(id));
            layout.set_hidden(&ids, id, false);
            assert_eq!(layout.order(&ids), [0, 1, i]);
            layout.set_hidden(&ids, id, true);
            assert_eq!(layout.order(&ids), [0, 1]);
        }
    }

    #[test]
    fn widths_are_whole_points() {
        let mut layout = ColumnLayout::default();
        layout.set_width(&IDS, "files", 70.6);
        assert_eq!(layout.width("files"), Some(71.0));
        assert_eq!(layout.width("name"), None);
    }

    #[test]
    fn resizing_keeps_the_order() {
        let mut layout = ColumnLayout::default();
        layout.set_width(&IDS, "priority", 80.0);
        layout.set_width(&IDS, "files", 60.0);
        assert_eq!(layout.order(&IDS), [0, 1, 2, 3]);
        layout.set_hidden(&IDS, "name", true);
        assert_eq!(layout.order(&IDS), [0, 2, 3]);
    }
}
