//! One row of the grid: background (stripe, hover, selection, drag), cells, input.
//!
//! Hover and selection fade instead of switching, and rows being dragged dim out: the motion
//! tells the user what is happening without extra labels.

use crate::plugin_api::{Registry, RowAction, RowCtx};
use egui::{Align, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use egui_glass::Palette;
use moon_core::{ModKind, Session};
use moon_grid::{DropTarget, Selection, ViewState, drop_side};

use super::ROW_H;
use crate::app::{Action, Drag, Manage};
use crate::settings::ModDoubleClick;
use crate::ui::list_style::fade;

pub(super) struct Row<'a> {
    pub configurable: bool,
    pub double_click: ModDoubleClick,
    pub alt_click: ModDoubleClick,
    pub session: &'a Session,
    pub registry: &'a Registry,
    pub mod_actions: &'a [(String, String)],
    pub view: &'a ViewState,
    /// Columns to draw, in order: (index in the registry, width).
    pub cols: &'a [(usize, f32)],
    /// Index in the mod list.
    pub index: usize,
    pub stripe: bool,
    pub links: &'a super::links::Links,
    /// The mods below this row, if it is a separator.
    pub group: super::EnabledCount,
    /// Space before the first column (the conflict-link gutter).
    pub left: f32,
}

/// Vertical move (points) before a press on a row becomes a drag: half a row.
const DRAG_START: f32 = super::ROW_H * 0.5;

/// Seconds a drag rests on a collapsed separator before the separator opens.
const EXPAND_AFTER: f64 = 0.5;

/// What a row reports back to the grid.
#[derive(Default)]
pub(super) struct RowOut {
    pub action: Option<Action>,
    /// Where the insertion line goes, if the drag is over this row.
    pub drop_line: Option<f32>,
}

impl Row<'_> {
    pub(super) fn show(
        self,
        ui: &mut Ui,
        selection: &mut Selection,
        drag: &mut Option<Drag>,
        visible: &[moon_core::ModId],
        draggable: bool,
    ) -> RowOut {
        let p = Palette::get(ui.ctx());
        let list = self.session.mods();
        let entry = &list.entries()[self.index];
        let id = entry.id;
        let (full, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
        let rect = Rect::from_min_max(pos2(full.left() + self.left, full.top()), full.max);
        let resp = ui.interact(rect, ui.scope_id().with(("row", id)), Sense::click_and_drag());
        let mut out = RowOut::default();

        // --- input ---------------------------------------------------------------------------
        let alt = crate::ui::explorer_click(&resp);
        let m = ui.input(|i| i.modifiers);
        if resp.clicked() && !alt {
            selection.click(id, m.command, m.shift, visible);
            if entry.kind == ModKind::Separator && m.is_none() && drag.is_none() {
                out.action = Some(Action::ToggleCollapsed(id));
            }
        }
        if alt || (resp.double_clicked() && m.is_none() && entry.kind == ModKind::Regular) {
            out.action = match if alt { self.alt_click } else { self.double_click } {
                ModDoubleClick::Information if entry.kind == ModKind::Regular => Some(Action::ModInfo(id)),
                ModDoubleClick::OpenFolder => {
                    let dir = if entry.kind == ModKind::Foreign {
                        self.session.instance.target_dir()
                    } else {
                        self.session.mod_dir(&entry.dir_name())
                    };
                    Some(Action::Manage(Manage::OpenPath(dir)))
                }
                ModDoubleClick::ToggleEnabled if entry.kind == ModKind::Regular => Some(Action::Toggle(vec![id], id)),
                _ => None,
            };
        }
        // A drag starts only after a real move: a press on a checkbox that wiggles a few
        // pixels (or is held a moment) must not move the row.
        let moved = ui.input(|i| match (i.pointer.press_origin(), i.pointer.latest_pos()) {
            (Some(a), Some(b)) => (b.y - a.y).abs() > DRAG_START,
            _ => false,
        });
        if draggable && drag.is_none() && resp.dragged() && moved {
            if !selection.contains(id) {
                selection.click(id, false, false, visible);
            }
            *drag = Some(Drag { ids: selection.drag_rows(id, list, self.view), target: None, hover: None });
        }
        if let Some(state) = drag.as_mut()
            && let Some(pos) = ui.ctx().pointer_latest_pos()
            && pos.y >= rect.top()
            && pos.y < rect.bottom()
        {
            let side = drop_side(pos.y, rect.top(), rect.bottom());
            let target = DropTarget { row: id, side };
            state.target = Some(target);
            out.drop_line = Some(if side == moon_core::Side::Before { rect.top() } else { rect.bottom() });
            if entry.kind == ModKind::Separator && target.can_expand(self.view, &state.ids) {
                let now = ui.input(|i| i.time);
                match state.hover {
                    Some((on, since)) if on == id => {
                        if now - since >= EXPAND_AFTER {
                            out.action = Some(Action::ToggleCollapsed(id));
                            state.hover = None;
                        }
                    }
                    _ => state.hover = Some((id, now)),
                }
                ui.ctx().request_repaint();
            } else {
                state.hover = None;
            }
        }
        let dragged = drag.as_ref().is_some_and(|d| d.ids.contains(&id));

        // --- background ----------------------------------------------------------------------
        let ctx = ui.ctx();
        let hover = fade(ctx, resp.id.with("hover"), resp.hovered() && drag.is_none(), 0.10);
        let selected = fade(ctx, resp.id.with("sel"), selection.contains(id), 0.12);
        let dimmed = fade(ctx, resp.id.with("drag"), dragged, 0.12);
        let base = match (entry.kind, self.stripe) {
            (ModKind::Separator, _) => p.fill2,
            (_, true) => crate::ui::stripes::color(ctx, &p, crate::ui::stripes::List::Mods),
            (_, false) => egui::Color32::TRANSPARENT,
        };
        let base = self.links.tint(&p, id).unwrap_or(base);
        let fill = crate::ui::list_style::row_fill(&p, base, hover, selected);
        ui.painter().rect_filled(rect.shrink2(vec2(2.0, 0.5)), 6, fill);

        // --- cells ---------------------------------------------------------------------------
        let row_ctx = RowCtx {
            configurable: self.configurable,
            entry,
            priority: self.index,
            session: self.session,
            collapsed: self.view.collapsed.contains(&id),
        };
        let mut x = rect.left();
        let opacity = 1.0 - 0.55 * dimmed;
        // A separator is a band up to the priority column (MO2 keeps that column visible).
        let separator = entry.kind == ModKind::Separator;
        let mut band_end = rect.right();
        let columns = self.registry.columns();
        for (at, &(index, width)) in self.cols.iter().enumerate() {
            let column = &columns[index];
            let cell = Rect::from_min_max(pos2(x + 6.0, rect.top()), pos2(x + width - 2.0, rect.bottom()));
            if separator {
                // The band stops before the priority column when that is the last one;
                // elsewhere the band covers the whole row.
                if column.id() != "priority" || at.saturating_add(1) != self.cols.len() {
                    x += width;
                    continue;
                }
                band_end = band_end.min(x);
            }
            x += width;
            if !ui.is_rect_visible(cell) {
                continue;
            }
            // Named after the mod: the default id counts the rows on screen, so while scrolling
            // a cell would pass its state (hover, a press) to the mod that takes its place.
            let builder = UiBuilder::new()
                .scope_id(resp.id.with(("cell", index)))
                .max_rect(cell)
                .layout(Layout::left_to_right(Align::Center));
            // A child that does not take space in the parent: the row already did.
            let mut cell_ui = ui.new_child(builder);
            cell_ui.set_opacity(opacity);
            let acted = column.cell(&mut cell_ui, &row_ctx);
            out.action = out.action.or(acted.map(|a| to_action(a, selection)));
        }

        if separator {
            let band = Rect::from_min_max(rect.min, pos2(band_end, rect.bottom()));
            super::separator::show(
                ui,
                band,
                entry,
                self.group,
                !row_ctx.collapsed,
                crate::ui::mod_menu::color_preview(ui.ctx(), id)
                    .or_else(|| self.session.meta(id).and_then(|m| m.color)),
            );
        }
        resp.context_menu(|ui| {
            egui_glass::frost::menu(ui, |ui| {
                if let Some(action) =
                    crate::ui::mod_menu::row(ui, self.session, selection, id, self.mod_actions, self.configurable)
                {
                    out.action = Some(action);
                }
            });
        });
        out
    }
}

/// A cell action becomes an app action. Toggling a selected row toggles the whole selection,
/// which is how bulk enable/disable works without a separate menu.
fn to_action(action: RowAction, selection: &Selection) -> Action {
    match action {
        RowAction::ReloadedSettings(id) => Action::ReloadedSettings(id),
        RowAction::HiddenFiles(id) => Action::HiddenFiles(id),
        RowAction::ToggleEnabled(id) => {
            let ids = if selection.contains(id) { selection.ids().to_vec() } else { vec![id] };
            Action::Toggle(ids, id)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Grid, RowsCache};
    use super::*;
    use crate::ui::list_style::MARK;
    use egui::{Event, Modifiers, MouseWheelUnit, RawInput, Shape, TouchPhase};
    use moon_core::{AppHome, GameRegistry, Instance, InstanceConfig, ModId};

    fn session(dir: &std::path::Path, mods: usize) -> Session {
        let home = AppHome::open(dir.join("home")).unwrap();
        let mut config = InstanceConfig::new("skyrimse", dir.join("game"));
        config.base_dir = Some(dir.join("base"));
        let instance = Instance::create(&home, &GameRegistry::default(), "I", config).unwrap();
        for i in 0..mods {
            std::fs::create_dir_all(instance.mods_dir().join(format!("Mod {i:03}"))).unwrap();
        }
        Session::open(instance, "Default").unwrap()
    }

    #[test]
    fn checks_that_scroll_into_view_show_their_state_at_once() {
        let tmp = tempfile::tempdir().unwrap();
        let mut session = session(tmp.path(), 100);
        let ids: Vec<ModId> = session.mods().entries().iter().map(|e| e.id).collect();
        let mut registry = Registry::default();
        registry.register(&crate::builtin::Builtin);
        let (mut view, mut selection, mut drag) = (ViewState::new(), Selection::default(), None);
        let mut cache = RowsCache::default();
        let ctx = egui::Context::default();
        let mut time = 0.0;

        // The fills of the checks drawn in a frame that scrolls by `y` points.
        let mut frame = |session: &Session, y: f32| {
            time += 1.0 / 60.0;
            let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 400.0));
            let mut events = vec![Event::PointerMoved(pos2(400.0, 200.0))];
            if y != 0.0 {
                events.push(Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: vec2(0.0, y),
                    phase: TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: Modifiers::NONE,
                });
            }
            let input = RawInput { time: Some(time), screen_rect: Some(screen), events, ..Default::default() };
            let out = ctx.run_ui(input, |ui| {
                Grid {
                    session,
                    registry: &registry,
                    view: &mut view,
                    selection: &mut selection,
                    drag: &mut drag,
                    cache: &mut cache,
                    actions: &mut Vec::new(),
                    mod_actions: &[],
                    overwrite_picked: false,
                    keyboard_blocked: false,
                    vim_navigation: false,
                    double_click: ModDoubleClick::default(),
                    alt_click: ModDoubleClick::default(),
                }
                .show(ui);
            });
            let fills: Vec<egui::Color32> = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    // Below the header, whose own check covers all mods.
                    Shape::Rect(r) if r.rect.size() == vec2(MARK, MARK) && r.rect.top() > 40.0 => Some(r.fill),
                    _ => None,
                })
                .collect();
            out.drop_without_applying_deltas();
            fills
        };

        for enabled in [true, false] {
            session.edit(|list| list.set_enabled(&ids, enabled));
            // At rest: the checks in view fade to their new state.
            for _ in 0..30 {
                frame(&session, 0.0);
            }
            let settled = *frame(&session, 0.0).last().unwrap();
            for step in 0..120 {
                let y = if step < 60 { -37.0 } else { 37.0 };
                let fills = frame(&session, y);
                assert!(fills.len() > 5, "the checks are found");
                assert!(fills.iter().all(|&f| f == settled), "enabled {enabled}, step {step}: {fills:?}");
            }
        }
    }
}
