//! Keyboard input for the virtualized mod list.
use egui::{Event, Key, Modifiers, Rect, Ui};
use moon_core::{ModKind, Session};
use moon_grid::{Selection, ViewState};

use super::{ROW_H, RowsCache};
use crate::{
    app::Action,
    ui::mod_menu::{self, Command},
};

#[derive(Debug, Default)]
pub(super) struct Keyboard {
    pub(super) area: Option<Rect>,
    active: bool,
    pending_g: bool,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle(
    ui: &mut Ui,
    session: &Session,
    view: &ViewState,
    selection: &mut Selection,
    cache: &mut RowsCache,
    actions: &mut Vec<Action>,
    blocked: bool,
    vim: bool,
) {
    let state = &mut cache.keyboard;
    // A side list or text field may still own focus on press. Recheck on click
    // after egui has released the previous widget's focus.
    if ui.input(|i| i.pointer.any_pressed() || i.pointer.primary_clicked()) {
        state.active =
            ui.input(|i| i.pointer.interact_pos()).is_some_and(|pos| state.area.is_some_and(|area| area.contains(pos)));
        state.pending_g = false;
    }
    if blocked || ui.ctx().egui_wants_keyboard_input() || !ui.input(|i| i.focused) || egui::Popup::is_any_open(ui.ctx())
    {
        state.active = false;
        state.pending_g = false;
        return;
    }
    if !state.active {
        return;
    }
    let events = ui.input(|i| i.events.clone());
    let mut scroll = None;
    for event in events {
        let Event::Key { key, pressed: true, repeat, modifiers, .. } = event else { continue };
        let plain = modifiers.is_none();
        let shift = modifiers.matches_exact(Modifiers::SHIFT);
        let ctrl = modifiers.matches_exact(Modifiers::CTRL);
        let gg = vim && plain && key == Key::G;
        let first = gg && !repeat && state.pending_g;
        if gg {
            if !repeat {
                state.pending_g = !first;
            }
        } else {
            state.pending_g = false;
        }
        let ids = &cache.ids;
        let current = selection
            .cursor()
            .or_else(|| selection.ids().last().copied())
            .and_then(|id| ids.iter().position(|v| *v == id));
        let page = (cache.shown.1 / ROW_H).floor().max(1.0) as usize;
        let last = ids.len().saturating_sub(1);
        let at = current.unwrap_or(0);
        let target = match key {
            Key::ArrowDown if plain || shift => Some(current.map_or(0, |i| i.saturating_add(1).min(last))),
            Key::J if vim && (plain || shift) => Some(current.map_or(0, |i| i.saturating_add(1).min(last))),
            Key::ArrowUp if plain || shift => Some(at.saturating_sub(1)),
            Key::K if vim && (plain || shift) => Some(at.saturating_sub(1)),
            Key::Home if plain => Some(0),
            Key::End if plain => Some(last),
            Key::G if first => Some(0),
            Key::G if vim && shift => Some(last),
            Key::PageDown if plain => Some(at.saturating_add(page).min(last)),
            Key::F if vim && ctrl => Some(at.saturating_add(page).min(last)),
            Key::PageUp if plain => Some(at.saturating_sub(page)),
            Key::B if vim && ctrl => Some(at.saturating_sub(page)),
            _ => None,
        };
        if let Some(target) = target {
            if let Some(&id) = ids.get(target) {
                selection.click(
                    id,
                    false,
                    shift && matches!(key, Key::ArrowUp | Key::ArrowDown | Key::J | Key::K),
                    ids,
                );
                scroll = Some(id);
            }
        } else if plain && (matches!(key, Key::ArrowLeft | Key::ArrowRight) || vim && matches!(key, Key::H | Key::L)) {
            if !repeat
                && let Some(id) = current.and_then(|i| ids.get(i)).copied()
                && session.mods().get(id).is_some_and(|e| e.kind == ModKind::Separator)
                && view.collapsed.contains(&id) == matches!(key, Key::ArrowRight | Key::L)
            {
                actions.push(Action::ToggleCollapsed(id));
            }
        } else if ctrl && key == Key::A {
            selection.select_all(ids);
        } else if let Some(&(command, _, _, _)) =
            Command::SHORTCUTS.iter().find(|(_, m, k, _)| *k == key && modifiers.matches_exact(*m))
        {
            if !repeat {
                mod_menu::shortcut_action(session, selection, command, actions);
            }
        } else if !gg {
            continue;
        }
        ui.input_mut(|i| {
            i.consume_key(modifiers, key);
        });
    }
    if let Some(id) = scroll {
        cache.scroll_to(id);
    }
}
