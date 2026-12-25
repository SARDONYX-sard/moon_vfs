//! Pick the mod that takes the overwrite's content: a filter and a list, as an instance has
//! hundreds of mods, far too many for a menu.

use egui::{Key, RichText, ScrollArea, Sense, TextStyle, Ui, vec2};
use egui_glass::{Button, Palette};
use moon_core::{ModEntry, ModId, ModKind, Session};
use moon_i18n::{k, t};

use super::{list_style::row_fill, search, stripes};
use crate::app::Manage;

const ROW: f32 = 24.0;
/// Room under the list for the buttons.
const BUTTONS: f32 = 44.0;

pub(crate) enum Picked {
    None,
    Close,
    Run(Manage),
}

/// The row picked: the one chosen while it is listed, else the first, so typing a name and
/// pressing Enter is enough. `step` moves it by the arrow keys.
fn current(mods: &[&ModEntry], selected: Option<ModId>, step: isize) -> Option<usize> {
    let last = mods.len().checked_sub(1)?;
    let at = selected.and_then(|id| mods.iter().position(|e| e.id == id)).unwrap_or(0);
    Some(at.saturating_add_signed(step).min(last))
}

pub(crate) fn ui(ui: &mut Ui, session: &Session, text: &mut String, selected: &mut Option<ModId>) -> Picked {
    let p = Palette::get(ui.ctx());
    search::field(ui, text, t(k::common::FILTER), ui.available_width()).request_focus();
    ui.add_space(4.0);
    let filter = search::filter(ui.ctx(), text);
    let entries = session.mods().entries().iter();
    let mods: Vec<&ModEntry> = entries.filter(|e| e.kind == ModKind::Regular && filter.matches(&e.name)).collect();
    let step = ui.input(|i| match (i.key_pressed(Key::ArrowDown), i.key_pressed(Key::ArrowUp)) {
        (true, false) => 1,
        (false, true) => -1,
        _ => 0,
    });
    let row = current(&mods, *selected, step);
    if step != 0 {
        *selected = row.map(|i| mods[i].id);
    }

    let mut run = false;
    let height = (ui.available_height() - BUTTONS).max(ROW);
    ui.spacing_mut().item_spacing.y = 0.0;
    let list = ScrollArea::vertical().auto_shrink(false).max_height(height);
    list.show_rows(ui, ROW, mods.len(), |ui, range| {
        stripes::paint(ui, &p, stripes::List::Mods, range.clone(), ROW);
        if mods.is_empty() {
            ui.label(RichText::new(t(k::mods::NO_MOD_MATCHES)).color(p.text3));
        }
        let top = ui.cursor().min - vec2(0.0, range.start as f32 * ROW);
        if step != 0
            && let Some(i) = row
        {
            let at = top + vec2(0.0, i as f32 * ROW);
            ui.scroll_to_rect(egui::Rect::from_min_size(at, vec2(1.0, ROW)), None);
        }
        for i in range {
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
            let picked = if row == Some(i) { 1.0 } else { 0.0 };
            let hover = if response.hovered() { 1.0 } else { 0.0 };
            ui.painter().rect_filled(rect, 4.0, row_fill(&p, egui::Color32::TRANSPARENT, hover, picked));
            let clip = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
            let font = TextStyle::Body.resolve(ui.style());
            let at = rect.left_center() + vec2(8.0, 0.0);
            clip.text(at, egui::Align2::LEFT_CENTER, &mods[i].name, font, p.text);
            if response.clicked() {
                *selected = Some(mods[i].id);
            }
            run |= response.double_clicked();
        }
    });

    ui.add_space(8.0);
    let mut close = false;
    ui.horizontal(|ui| {
        run |= ui.add_enabled(row.is_some(), Button::new(t(k::mods::MOVE)).primary()).clicked();
        run |= super::submitted(ui);
        close = ui.add(Button::new(t(k::common::CANCEL)).ghost()).clicked() || ui.input(|i| i.key_pressed(Key::Escape));
    });
    // A double click is on a row that its first click made the selected one.
    match selected.filter(|id| mods.iter().any(|e| e.id == *id)).or_else(|| row.map(|i| mods[i].id)) {
        Some(id) if run => Picked::Run(Manage::MoveOverwrite(id)),
        _ if close => Picked::Close,
        _ => Picked::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use moon_core::ModList;

    #[test]
    fn the_first_match_stands_in_for_a_filtered_out_choice() {
        let mut list = ModList::new();
        let ids = ["A", "B", "C"].map(|name| list.push(name, true, ModKind::Regular));
        let all: Vec<&ModEntry> = list.entries().iter().collect();
        assert_eq!(current(&all, None, 0), Some(0));
        assert_eq!(current(&all, Some(ids[1]), 1), Some(2));
        assert_eq!(current(&all, Some(ids[2]), 1), Some(2), "stops at the end");
        assert_eq!(current(&all[1..], Some(ids[0]), 0), Some(0));
        assert_eq!(current(&[], Some(ids[0]), 0), None);
    }
}
