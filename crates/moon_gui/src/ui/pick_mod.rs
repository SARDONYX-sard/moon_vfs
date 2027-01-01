//! Pick a mod: a filter and a list, as an instance has hundreds of mods, far too many for a menu.
//!
//! The list has the order and the separators of the mod list, where the user knows the way.
//!
//! [`list`] is the list alone; [`ui`] the dialog that moves the overwrite's content, or a part of it, into a mod.

use egui::{
    Key, RichText, ScrollArea, Sense, TextStyle, Ui,
    text::{LayoutJob, TextWrapping},
    vec2,
};
use egui_glass::{Button, Palette};
use moon_core::{ModEntry, ModId, ModKind, ModList, Session};
use moon_i18n::{k, t};

use super::{
    list_style::row_fill,
    row_scroll::{self, Jump},
    search, stripes,
};
use crate::app::Manage;

const ROW: f32 = 24.0;
/// Height of the filter with the gap below it.
const FILTER: f32 = 36.0;
/// Room under the list for the buttons.
const BUTTONS: f32 = 44.0;

pub(crate) enum Picked {
    None,
    Close,
    Run(Manage),
}

/// The mods that `filter` lets through, each group below its separator. A separator without a mod is left out.
fn rows<'a>(mods: &'a ModList, filter: &moon_filter::Filter) -> Vec<&'a ModEntry> {
    let mut rows = Vec::with_capacity(mods.len());
    let mut separator = None;
    for entry in mods.entries() {
        match entry.kind {
            ModKind::Separator => separator = Some(entry),
            ModKind::Regular if filter.matches(&entry.name) => {
                rows.extend(separator.take());
                rows.push(entry);
            }
            ModKind::Regular | ModKind::Foreign => {}
        }
    }
    rows
}

/// The row picked: the one chosen while it is listed, else the first mod, so typing a name and
/// pressing Enter is enough. `step` moves it by the arrow keys, past separators.
fn current(rows: &[&ModEntry], selected: Option<ModId>, step: isize) -> Option<usize> {
    let is_mod = |i: &usize| rows[*i].kind == ModKind::Regular;
    let chosen = selected.and_then(|id| rows.iter().position(|e| e.id == id));
    let at = chosen.or_else(|| (0..rows.len()).find(is_mod))?;

    let next = match step {
        0 => None,
        1.. => (at.saturating_add(1)..rows.len()).find(is_mod),
        _ => (0..at).rev().find(is_mod),
    };
    Some(next.unwrap_or(at))
}

/// What happened in a [`list`] this frame.
pub(super) struct Listed {
    /// The mod that Enter takes; `None` if the filter matches no mod.
    pub(super) current: Option<ModId>,
    pub(super) clicked: Option<ModId>,
    pub(super) double_clicked: bool,
}

/// The filter, and below it the mods in `height`. It scrolls to `selected` when it opens.
pub(super) fn list(
    ui: &mut Ui,
    mods: &ModList,
    text: &mut String,
    selected: &mut Option<ModId>,
    height: f32,
) -> Listed {
    let p = Palette::get(ui.ctx());
    search::field(ui, text, t(k::common::FILTER), ui.available_width()).request_focus();
    ui.add_space(4.0);

    let rows = rows(mods, &search::filter(ui.ctx(), text));
    let step = ui.input(|i| match (i.key_pressed(Key::ArrowDown), i.key_pressed(Key::ArrowUp)) {
        (true, false) => 1,
        (false, true) => -1,
        _ => 0,
    });
    let row = current(&rows, *selected, step);
    if step != 0 {
        *selected = row.map(|i| rows[i].id);
    }

    let mut out = Listed { current: row.map(|i| rows[i].id), clicked: None, double_clicked: false };
    let area = ScrollArea::vertical().auto_shrink(false);
    let center = row.filter(|_| just_opened(ui));

    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.set_max_height(height);
        row_scroll::show_rows(ui, area, ROW, rows.len(), center.map(Jump::Center), |ui, range| {
            stripes::paint(ui, &p, stripes::List::Mods, range.clone(), ROW);
            if rows.is_empty() {
                ui.label(RichText::new(t(k::mods::NO_MOD_MATCHES)).color(p.text3));
            }
            if step != 0
                && let Some(i) = row
            {
                let top = ui.cursor().min - vec2(0.0, range.start as f32 * ROW);
                let at = top + vec2(0.0, i as f32 * ROW);
                ui.scroll_to_rect(egui::Rect::from_min_size(at, vec2(1.0, ROW)), None);
            }
            for i in range {
                let response = show_row(ui, &p, rows[i], row == Some(i));
                if response.clicked() {
                    *selected = Some(rows[i].id);
                    out.clicked = *selected;
                }
                out.double_clicked |= response.double_clicked();
            }
        });
    });
    out
}

/// Whether this list was not shown in the last frame. A popup measures itself in a frame that is
/// not seen: that one does not count.
fn just_opened(ui: &Ui) -> bool {
    let id = ui.scope_id().with("shown_in_frame");
    let frame = ui.ctx().cumulative_frame_nr();
    let last: Option<u64> = ui.data(|d| d.get_temp(id));
    if !ui.is_sizing_pass() {
        ui.data_mut(|d| d.insert_temp(id, frame));
    }
    last.is_none_or(|last| last.saturating_add(1) < frame)
}

/// A mod, dimmed while it is disabled; or a separator, which cannot be picked.
fn show_row(ui: &mut Ui, p: &Palette, entry: &ModEntry, picked: bool) -> egui::Response {
    let is_mod = entry.kind == ModKind::Regular;
    let sense = if is_mod { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), sense);

    let (fill, color, align) = if is_mod {
        let on = |yes| if yes { 1.0 } else { 0.0 };
        let fill = row_fill(p, egui::Color32::TRANSPARENT, on(response.hovered()), on(picked));
        (fill, if entry.enabled { p.text } else { p.text3 }, egui::Align2::LEFT_CENTER)
    } else {
        // As in the mod list: a band with the name in its middle.
        (p.accent.gamma_multiply(0.22), p.text, egui::Align2::CENTER_CENTER)
    };
    ui.painter().rect_filled(rect, 4.0, fill);

    let inner = rect.shrink2(vec2(8.0, 0.0));
    let mut job = LayoutJob::simple_singleline(entry.name.clone(), TextStyle::Body.resolve(ui.style()), color);
    job.wrap = TextWrapping::truncate_at_width(inner.width());
    let name = ui.painter().layout_job(job);
    ui.painter().galley(align.align_size_within_rect(name.size(), inner).min, name, color);
    response
}

/// `rel`: the file or folder to move; `None`: the whole content.
pub(crate) fn ui(
    ui: &mut Ui,
    session: &Session,
    rel: Option<&str>,
    text: &mut String,
    selected: &mut Option<ModId>,
) -> Picked {
    if let Some(rel) = rel {
        ui.add(egui::Label::new(rel).truncate());
    }
    let height = (ui.available_height() - FILTER - BUTTONS).max(ROW);
    let list = list(ui, session.mods(), text, selected, height);

    ui.add_space(8.0);
    let mut run = list.double_clicked;
    let mut close = false;
    ui.horizontal(|ui| {
        run |= ui.add_enabled(list.current.is_some(), Button::new(t(k::mods::MOVE)).primary()).clicked();
        run |= super::submitted(ui);
        close = ui.add(Button::new(t(k::common::CANCEL)).ghost()).clicked() || ui.input(|i| i.key_pressed(Key::Escape));
    });
    // A double click is on a row that its first click made the current one.
    match list.current {
        Some(id) if run => Picked::Run(Manage::MoveOverwrite(id, rel.map(str::to_owned))),
        _ if close => Picked::Close,
        _ => Picked::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use moon_filter::Filter;

    fn mods() -> ModList {
        let mut mods = ModList::new();
        for name in ["A", "Empty_separator", "Group_separator", "B", "C", "Last_separator", "D"] {
            mods.push(name, true, ModKind::Regular);
        }
        mods.push("DLC: Dawnguard", true, ModKind::Foreign);
        mods
    }

    fn names<'a>(rows: &[&'a ModEntry]) -> Vec<&'a str> {
        rows.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn mods_keep_their_order_below_their_separators() {
        let mods = mods();
        assert_eq!(names(&rows(&mods, &Filter::new(""))), ["A", "Group", "B", "C", "Last", "D"]);
        assert_eq!(names(&rows(&mods, &Filter::new("c"))), ["Group", "C"], "no DLC: files cannot go there");
        assert!(rows(&mods, &Filter::new("x")).is_empty());
    }

    #[test]
    fn the_first_match_stands_in_for_a_filtered_out_choice() {
        let mods = mods();
        let all = rows(&mods, &Filter::new(""));
        let (a, c, d) = (Some(all[0].id), Some(all[3].id), Some(all[5].id));
        assert_eq!(current(&all, None, 0), Some(0));
        assert_eq!(current(&all, a, 1), Some(2), "past the separator");
        assert_eq!(current(&all, c, 1), Some(5));
        assert_eq!(current(&all, all.get(2).map(|e| e.id), -1), Some(0));
        assert_eq!(current(&all, d, 1), Some(5), "stops at the end");
        assert_eq!(current(&all[1..], a, 0), Some(1), "not the separator");
        assert_eq!(current(&[], a, 0), None);
    }
}
