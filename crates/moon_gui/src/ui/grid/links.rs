//! What the rows tell of one picked mod's conflicts, as MO2 colors rows when a mod is selected,
//! plus lines in the gutter joining the picked row to every mod it shares files with.
//!
//! ```text
//!  ╭──● [☑] Paraglider      <- the picked mod (the only selected row)
//!  │    [☑] Flinching       <- green: the picked mod replaces its files
//!  ╰──● [☑] Precision       <- red: it replaces the picked mod's; orange: both
//!  ^ the gutter: thicker lines for more shared files
//!  ╰──●  Overwrite         <- under the list, and always last: it replaces whatever it shares
//! ```
//!
//! The overwrite row can be the pick too: its lines then start under the list.
//!
//! The relations are computed once per pick (and again after an edit), not per frame; a frame
//! only looks them up.

use egui::{Color32, Painter, Rect, Stroke, epaint::CubicBezierShape, pos2};
use egui_glass::Palette;
use moon_core::{ModId, Session};
use moon_overlay::Relation;

use super::ROW_H;

/// Width of the gutter left of the rows where the lines run.
pub(super) const GUTTER: f32 = 18.0;

// `(weakest, strongest)`: what a relation of strength 0.0 and 1.0 gets.
const ROW_TINT: (f32, f32) = (0.12, 0.45);
const LINE_ALPHA: (f32, f32) = (0.4, 1.0);
const LINE_WIDTH: (f32, f32) = (1.0, 3.5);
const LINE_DOT: (f32, f32) = (1.5, 3.0);
/// Rows this far apart bend out to the gutter's left edge; nearer ones bend less, so the lines
/// do not lie on one another.
const BEND_DISTANCE: f32 = 400.0;
const BEND_MIN: f32 = 0.3;

/// What the links start from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pick {
    Mod(ModId),
    /// The overwrite row under the list.
    Overwrite,
}

#[derive(Debug, Default)]
pub(crate) struct Links {
    /// What the links were computed from: rows version and the pick.
    key: Option<(u64, Pick)>,
    /// Display index of the picked row (`None` for the overwrite row or a hidden mod).
    picked_row: Option<usize>,
    /// The pick is the overwrite row.
    from_overwrite: bool,
    /// The picked mod's relation with the overwrite folder.
    overwrite: Option<Relation>,
    /// Related mods, sorted by id (looked up per drawn row).
    by_id: Vec<(ModId, Relation)>,
    /// Related rows by display index (for the lines; also rows scrolled out of view).
    rows: Vec<(usize, Relation)>,
    max: u32,
    /// Index into `rows` of the row the jump buttons last went to.
    cursor: Option<usize>,
}

impl Links {
    /// Recompute when the rows or the pick changed. `picked`: the only selected mod, or the
    /// overwrite row.
    pub(super) fn refresh(&mut self, rows_version: u64, ids: &[ModId], session: &Session, picked: Option<Pick>) {
        let key = picked.map(|pick| (rows_version, pick));
        if key == self.key {
            return;
        }
        self.key = key;
        self.by_id.clear();
        self.rows.clear();
        self.max = 0;
        self.picked_row = None;
        self.from_overwrite = false;
        self.overwrite = None;
        self.cursor = None;
        let layer = match picked {
            None => return,
            Some(Pick::Overwrite) => {
                self.from_overwrite = true;
                session.overwrite_layer()
            }
            Some(Pick::Mod(picked)) => {
                self.picked_row = ids.iter().position(|&id| id == picked);
                let Some(layer) = session.layer_of(picked) else { return };
                layer
            }
        };
        for relation in session.overlay().relations(layer) {
            match session.mod_of_layer(relation.layer) {
                Some(id) => self.by_id.push((id, relation)),
                None => self.overwrite = Some(relation),
            }
            self.max = self.max.max(relation.count());
        }
        self.by_id.sort_unstable_by_key(|(id, _)| *id);
        // One pass over the rows; the related mods are found by binary search.
        for (row, id) in ids.iter().enumerate() {
            if let Some(relation) = self.get(*id) {
                self.rows.push((row, relation));
            }
        }
    }

    /// `(1-based position, count)` of the row last jumped to, for the jump buttons' label.
    pub(super) fn position(&self) -> Option<(usize, usize)> {
        (!self.rows.is_empty()).then(|| (self.cursor.map_or(0, |c| c.saturating_add(1)), self.rows.len()))
    }

    /// The display row of the next (or previous) related mod, after the one last jumped to, or
    /// the picked row on the first jump; wraps around at the ends.
    pub(super) fn step(&mut self, forward: bool) -> Option<usize> {
        let last = self.rows.len().checked_sub(1)?;
        let wrapped = |at: usize| if at > last { 0 } else { at };
        let before = |at: usize| at.checked_sub(1).map_or(last, |at| at.min(last));
        let next = match (self.cursor, forward) {
            (Some(c), true) => wrapped(c.saturating_add(1)),
            (Some(c), false) => before(c),
            (None, _) => {
                let picked = self.picked_row.unwrap_or(0);
                let after = self.rows.partition_point(|&(row, _)| row <= picked);
                if forward { wrapped(after) } else { before(after) }
            }
        };
        self.cursor = Some(next);
        Some(self.rows[next].0)
    }

    /// Display row of the mod last jumped to (ringed in the gutter).
    fn cursor_row(&self) -> Option<usize> {
        self.rows.get(self.cursor?).map(|&(row, _)| row)
    }

    fn get(&self, id: ModId) -> Option<Relation> {
        self.by_id.binary_search_by_key(&id, |(id, _)| *id).ok().map(|i| self.by_id[i].1)
    }

    /// Background of a row that is related to the picked mod.
    pub(super) fn tint(&self, p: &Palette, id: ModId) -> Option<Color32> {
        let relation = self.get(id)?;
        Some(color(p, relation).gamma_multiply(scaled(ROW_TINT, strength(relation.count(), self.max))))
    }

    /// Background of the overwrite row while it shares files with the picked mod.
    pub(crate) fn overwrite_tint(&self, p: &Palette) -> Option<Color32> {
        let relation = self.overwrite?;
        Some(color(p, relation).gamma_multiply(scaled(ROW_TINT, strength(relation.count(), self.max))))
    }

    /// The lines in the gutter. `top`: screen y of row 0 (may be above the view);
    /// `overwrite_y`: screen y of the overwrite row's middle; `fade`: 0..1 while the pick
    /// appears.
    pub(super) fn paint(&self, painter: &Painter, p: &Palette, gutter: Rect, top: f32, overwrite_y: f32, fade: f32) {
        let y = |row: usize| top + (row as f32 + 0.5) * ROW_H;
        let from = match self.picked_row {
            _ if self.from_overwrite => pos2(gutter.right(), overwrite_y),
            Some(picked) => pos2(gutter.right(), y(picked)),
            None => return,
        };
        let line = |to: egui::Pos2, relation: Relation| {
            let strength = strength(relation.count(), self.max);
            let c = color(p, relation).gamma_multiply(scaled(LINE_ALPHA, strength) * fade);
            let far = ((to.y - from.y).abs() / BEND_DISTANCE).clamp(BEND_MIN, 1.0);
            let bend = egui::lerp(gutter.right()..=gutter.left() + 2.0, far);
            let points = [from, pos2(bend, from.y), pos2(bend, to.y), to];
            let stroke = Stroke::new(scaled(LINE_WIDTH, strength), c);
            painter.add(CubicBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, stroke));
            painter.circle_filled(to, scaled(LINE_DOT, strength), c);
        };
        for &(row, relation) in &self.rows {
            line(pos2(gutter.right(), y(row)), relation);
        }
        if let Some(relation) = self.overwrite {
            line(pos2(gutter.right(), overwrite_y), relation);
        }
        if !self.rows.is_empty() || self.overwrite.is_some() {
            painter.circle_filled(from, 3.5, p.accent.gamma_multiply(fade));
        }
        if let Some(row) = self.cursor_row() {
            painter.circle_stroke(pos2(gutter.right(), y(row)), 5.5, Stroke::new(1.5, p.accent.gamma_multiply(fade)));
        }
    }
}

/// Green: the picked mod replaces its files; red: it replaces the picked mod's; orange: both.
fn color(p: &Palette, r: Relation) -> Color32 {
    match (r.overridden_by_picked > 0, r.overrides_picked > 0) {
        (true, true) => p.warn,
        (true, false) => p.ok,
        _ => p.danger,
    }
}

/// How strong `count` is among counts up to `max`, 0..1. Logarithmic: one shared file is
/// visible, and a thousand do not drown ten.
fn strength(count: u32, max: u32) -> f32 {
    if max == 0 {
        return 0.0;
    }
    #[expect(clippy::cast_precision_loss, reason = "file counts, far below 2^24")]
    let (count, max) = (count as f32, max as f32);
    (count.ln_1p() / max.ln_1p()).clamp(0.0, 1.0)
}

fn scaled((weakest, strongest): (f32, f32), strength: f32) -> f32 {
    (strongest - weakest).mul_add(strength, weakest)
}

/// `▲ 2/5 ▼` while the picked mod has conflicts: steps through the related rows, which may
/// lie far out of view. `Some(true)`: next was clicked.
pub(super) fn jump_buttons(ui: &mut egui::Ui, links: &Links) -> Option<bool> {
    use moon_i18n::{k, t};
    let (at, count) = links.position()?;
    let mut clicked = None;
    ui.spacing_mut().item_spacing.x = 2.0;
    if ui.small_button("▲").on_hover_text(t(k::mods::CONFLICT_PREV)).clicked() {
        clicked = Some(false);
    }
    let label = if at == 0 { format!("{count}") } else { format!("{at}/{count}") };
    ui.add(egui::Label::new(egui::RichText::new(label).small()).selectable(false));
    if ui.small_button("▼").on_hover_text(t(k::mods::CONFLICT_NEXT)).clicked() {
        clicked = Some(true);
    }
    clicked
}
