//! The mod grid: a header and virtualised rows, drawn by hand.
//!
//! Only the rows on screen are laid out (`show_rows`), and the row order is cached and rebuilt
//! only when the list or the view changes, so a frame costs the same with 50 or 5000 mods.
//! Behaviour (what is visible, where a drop lands) comes from `moon_grid`; this module only
//! paints and collects input.

mod file_drop;
mod header;
mod keyboard;
mod links;
mod row;
mod separator;

use crate::plugin_api::{Registry, RowCtx};
use egui::{Id, Rect, ScrollArea, Ui, vec2};
use egui_glass::Palette;
use moon_core::{ModId, Session};
use moon_grid::{Selection, SortValue, ViewState, can_drag, visible_rows};
use moon_i18n::{k, tf};

use crate::app::{Action, Drag};

pub(crate) const ROW_H: f32 = 22.0;

/// The rows shown, cached together with what they were computed from.
#[derive(Debug, Default)]
pub(crate) struct RowsCache {
    /// Bumped by the app on every edit of the list.
    generation: u64,
    configurable: rustc_hash::FxHashMap<ModId, bool>,
    view: Option<ViewState>,
    /// Indexes into the mod list, in display order.
    rows: Vec<usize>,
    /// The same rows as ids (for Shift-click ranges).
    ids: Vec<ModId>,
    enabled: EnabledCount,
    /// The mods of each separator's group, whatever the filter shows of it.
    groups: rustc_hash::FxHashMap<ModId, EnabledCount>,
    /// Bumped whenever `rows` is rebuilt: what derived caches compare against.
    version: u64,
    /// Conflict links of the picked mod.
    links: links::Links,
    /// A display row the jump buttons asked to bring into view (applied the next frame:
    /// the scroll area is built before the buttons).
    jump: Option<usize>,
    /// A mod to bring into view once the rows are rebuilt (see [`Self::reveal`]).
    reveal: Option<ModId>,
    /// Where archives dragged from the file manager would land (kept until they drop).
    file_target: Option<moon_grid::DropTarget>,
    /// The rows' scroll offset and view height of the last frame: what is in view.
    shown: (f32, f32),
    keyboard: keyboard::Keyboard,
}

impl RowsCache {
    /// Background of the overwrite row while the picked mod shares files with it.
    pub(crate) fn overwrite_tint(&self, p: &Palette) -> Option<egui::Color32> {
        self.links.overwrite_tint(p)
    }

    /// Bumped on every edit of the list: what panels compare to refresh their caches.
    pub(crate) const fn generation(&self) -> u64 {
        self.generation
    }

    /// The visible rows' mods, in display order.
    pub(crate) fn visible_ids(&self) -> &[ModId] {
        &self.ids
    }

    /// The conflict jump buttons (beside the filter): `▲ 2/5 ▼` while the picked mod has
    /// conflicts. The rows scroll to the mod on the next frame.
    pub(crate) fn conflict_jump(&mut self, ui: &mut Ui) {
        if let Some(forward) = links::jump_buttons(ui, &self.links) {
            self.jump = self.links.step(forward);
            ui.ctx().request_repaint();
        }
    }

    /// Bring mod `id` into view on the next frame, when its row is shown and out of view (a
    /// row in view stays where it is: the list does not jump under the pointer).
    pub(crate) fn scroll_to(&mut self, id: ModId) {
        let Some(row) = self.ids.iter().position(|&i| i == id) else { return };
        #[expect(clippy::cast_precision_loss, reason = "row counts, far below 2^24")]
        let y = row as f32 * ROW_H;
        let (offset, height) = self.shown;
        if y < offset || y + ROW_H > offset + height {
            self.jump = Some(row);
        }
    }

    /// Bring a mod just added to the list into view. Unlike [`Self::scroll_to`] it may have no
    /// row yet: the rows are rebuilt when the grid is next drawn.
    pub(crate) const fn reveal(&mut self, id: ModId) {
        self.reveal = Some(id);
    }

    /// The row the last dragged files were over, for the install that follows their drop.
    pub(crate) fn take_file_target(&mut self) -> Option<moon_grid::DropTarget> {
        self.file_target.take()
    }

    /// Mark the cache stale after an edit of the list.
    pub(crate) fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.view = None;
        self.configurable.clear();
    }

    fn refresh(&mut self, session: &Session, view: &ViewState, registry: &Registry) {
        if view.version_filter == moon_grid::VersionFilter::All && self.view.as_ref().is_some_and(|v| v.same_rows(view))
        {
            return;
        }
        let list = session.mods();
        self.rows = visible_rows(list, view, |column, entry| {
            let priority = list.position(entry.id).unwrap_or(0);
            let ctx = RowCtx { entry, priority, session, configurable: false, collapsed: false };
            registry.column(column).and_then(|c| c.sort_value(&ctx)).unwrap_or(SortValue::Int(0))
        });
        if view.version_filter != moon_grid::VersionFilter::All {
            use moon_grid::VersionFilter as F;
            use std::cmp::Ordering;
            self.rows.retain(|&i| {
                let comparison = session
                    .meta(list.entries()[i].id)
                    .and_then(|m| moon_core::version::compare(&m.newest_version, &m.version));
                matches!(
                    (view.version_filter, comparison),
                    (F::Older, Some(Ordering::Greater))
                        | (F::Latest, Some(Ordering::Equal))
                        | (F::Newer, Some(Ordering::Less))
                        | (F::Unknown, None)
                )
            });
        }
        let ids: Vec<_> = self.rows.iter().map(|&i| list.entries()[i].id).collect();
        if self.view.as_ref().is_some_and(|v| v.same_rows(view)) && self.ids == ids {
            return;
        }
        self.ids = ids;
        self.enabled = EnabledCount::from_rows(list, &self.rows);
        self.groups = EnabledCount::by_group(list);
        self.view = Some(view.clone());
        self.version = self.version.wrapping_add(1);
    }
}

/// Everything the grid reads and writes, borrowed from the app for one frame.
pub(crate) struct Grid<'a> {
    pub session: &'a Session,
    pub registry: &'a Registry,
    pub view: &'a mut ViewState,
    pub selection: &'a mut Selection,
    pub drag: &'a mut Option<Drag>,
    pub cache: &'a mut RowsCache,
    pub actions: &'a mut Vec<Action>,
    pub mod_actions: &'a [(String, String)],
    /// The overwrite row (under the list) is the selection.
    pub overwrite_picked: bool,
    pub keyboard_blocked: bool,
    pub vim_navigation: bool,
    pub double_click: crate::settings::ModDoubleClick,
    pub alt_click: crate::settings::ModDoubleClick,
}

impl Grid<'_> {
    pub(crate) fn show(self, ui: &mut Ui) {
        let Self {
            session,
            registry,
            view,
            selection,
            drag,
            cache,
            actions,
            mod_actions,
            overwrite_picked,
            keyboard_blocked,
            vim_navigation,
            double_click,
            alt_click,
        } = self;
        let cols = column_layout(session, registry, view, ui.available_width() - links::GUTTER);
        cache.refresh(session, view, registry);
        if let Some(id) = cache.reveal.take() {
            cache.scroll_to(id);
        }
        if let Some(enabled) = header::show(ui, session, registry, &cols, view, links::GUTTER, cache.enabled) {
            let ids = toggle_targets(session.mods(), &cache.rows, enabled);
            actions.push(Action::Manage(crate::app::Manage::SetAllVisible(ids, enabled)));
        }
        keyboard::handle(ui, session, view, selection, cache, actions, keyboard_blocked, vim_navigation);
        let picked = match selection.ids() {
            _ if overwrite_picked => Some(links::Pick::Overwrite),
            [one] => Some(links::Pick::Mod(*one)),
            _ => None,
        };
        cache.links.refresh(cache.version, &cache.ids, session, picked);

        let draggable = can_drag(view);
        let mut line: Option<f32> = None;
        // `show_rows` adds the spacing to the row height: it must be zero before the call, or
        // the scroll range drifts from the rows drawn.
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut area = ScrollArea::vertical().id_salt("mod_grid").auto_shrink(false);
        if let Some(row) = cache.jump.take() {
            // Centred in the view, as far as the list allows. An offset past the end makes
            // the scroll area snap back on the next frame (a visible bounce at the bottom
            // rows): it is clamped to the scrollable range here.
            #[expect(clippy::cast_precision_loss, reason = "row counts, far below 2^24")]
            let (y, max) = (
                (row as f32 + 0.5).mul_add(ROW_H, -ui.available_height() / 2.0),
                (cache.rows.len() as f32).mul_add(ROW_H, -ui.available_height()),
            );
            area = area.vertical_scroll_offset(y.min(max).max(0.0));
        }
        let (hovered, dropped) = ui.input(|i| {
            let archive = |p: &Option<std::path::PathBuf>| {
                p.as_deref().is_some_and(|p| moon_archive::is_archive(p) || p.is_dir())
            };
            (i.raw.hovered_files.iter().any(|f| archive(&f.path)), !i.raw.dropped_files.is_empty())
        });
        let files_dragged = hovered && draggable;
        let links = &cache.links;
        let body = area.show_rows(ui, ROW_H, cache.rows.len(), |ui, range| {
            for (slot, &index) in cache.rows[range.clone()].iter().enumerate() {
                let entry = &session.mods().entries()[index];
                let configurable = session.instance.game.reloaded
                    && entry.kind == moon_core::ModKind::Regular
                    && *cache
                        .configurable
                        .entry(entry.id)
                        .or_insert_with(|| super::reloaded_settings::available(session, entry.id));
                let row = row::Row {
                    configurable,
                    double_click,
                    alt_click,
                    session,
                    mod_actions,
                    registry,
                    view,
                    cols: &cols,
                    index,
                    stripe: !range.start.saturating_add(slot).is_multiple_of(2),
                    links,
                    group: cache.groups.get(&entry.id).copied().unwrap_or_default(),
                    left: links::GUTTER,
                };
                let out = row.show(ui, selection, drag, &cache.ids, draggable);
                actions.extend(out.action);
                line = line.or(out.drop_line);
            }
            if drag.is_some() {
                if let Some(pos) = ui.ctx().pointer_latest_pos() {
                    super::drag_scroll::edge_scroll(ui, pos);
                }
            } else if files_dragged && let Some(pos) = file_drop::pointer(ui) {
                super::drag_scroll::near_list(ui, pos);
            }
        });
        if line.is_none()
            && let Some(state) = drag.as_mut()
        {
            // Off the rows: a collapsed separator must be hovered afresh to open.
            state.hover = None;
        }
        cache.shown = (body.state.clamped_offset().y, body.inner_rect.height());
        cache.keyboard.area = Some(body.inner_rect);
        let fade = ui.ctx().animate_bool_with_time(Id::unique("conflict_links"), picked.is_some(), 0.15);
        if fade > 0.0 {
            let area = body.inner_rect;
            let gutter = Rect::from_min_max(area.min, egui::pos2(area.left() + links::GUTTER, area.bottom()));
            // The overwrite row sits right under the list: its lines end (or start) there.
            let below = crate::ui::overwrite_row::ROW_H;
            let painter = ui.painter_at(area.with_max_y(area.bottom() + below));
            let top = area.top() - body.state.clamped_offset().y;
            links.paint(&painter, &Palette::get(ui.ctx()), gutter, top, area.bottom() + below / 2.0, fade);
        }

        if files_dragged {
            let top = body.inner_rect.top() - body.state.clamped_offset().y;
            cache.file_target = file_drop::target(ui, body.inner_rect, top, &cache.ids);
        } else if !dropped {
            // Kept on the drop's frame: the app reads it after the grid is drawn.
            cache.file_target = None;
        }
        finish_drag(ui, body.inner_rect, drag, line, actions);
    }
}

/// Use the final filtered indices for both the checkbox and its action. Looking up
/// each id separately would scan the mod list once per row.
fn regular_rows<'a>(list: &'a moon_core::ModList, rows: &'a [usize]) -> impl Iterator<Item = &'a moon_core::ModEntry> {
    rows.iter().map(|&i| &list.entries()[i]).filter(|e| e.kind == moon_core::ModKind::Regular)
}

fn toggle_targets(list: &moon_core::ModList, rows: &[usize], enabled: bool) -> Vec<ModId> {
    regular_rows(list, rows).filter(|e| e.enabled != enabled).map(|e| e.id).collect()
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct EnabledCount {
    enabled: usize,
    total: usize,
}

impl EnabledCount {
    fn from_rows(list: &moon_core::ModList, rows: &[usize]) -> Self {
        let mut count = Self::default();
        for entry in regular_rows(list, rows) {
            count.add(entry);
        }
        count
    }

    /// The count of each separator's group (see `ModList::separator_group`), in one pass over
    /// the list. An empty group has none.
    fn by_group(list: &moon_core::ModList) -> rustc_hash::FxHashMap<ModId, Self> {
        let mut groups = rustc_hash::FxHashMap::<ModId, Self>::default();
        let mut separator = None;
        for entry in list.entries() {
            match (entry.kind, separator) {
                (moon_core::ModKind::Separator, _) => separator = Some(entry.id),
                (moon_core::ModKind::Regular, Some(id)) => groups.entry(id).or_default().add(entry),
                _ => {}
            }
        }
        groups
    }

    fn add(&mut self, entry: &moon_core::ModEntry) {
        self.enabled = self.enabled.saturating_add(usize::from(entry.enabled));
        self.total = self.total.saturating_add(1);
    }
}

/// Column widths in points: declared widths, the name column takes what is left.
/// The columns to draw, in the user's order: (index in the registry, width). The name column
/// takes the room the others leave, as MO2's stretching column does.
fn column_layout(session: &Session, registry: &Registry, view: &ViewState, available: f32) -> Vec<(usize, f32)> {
    let columns = registry.columns();
    let ids: Vec<&str> = columns.iter().map(|c| c.id()).collect();
    let mut cols: Vec<(usize, f32)> = view
        .columns
        .order(&ids)
        .into_iter()
        .filter(|&i| columns[i].applies(session))
        .map(|i| (i, view.columns.width(ids[i]).unwrap_or_else(|| columns[i].width())))
        .collect();
    let fixed: f32 = cols.iter().filter(|(i, _)| ids[*i] != "name").map(|(_, w)| w).sum();
    if let Some(name) = cols.iter_mut().find(|(i, _)| ids[*i] == "name") {
        name.1 = (available - fixed).max(160.0);
    }
    cols
}

/// The insertion line, the drag ghost, and the drop itself on release.
fn finish_drag(ui: &mut Ui, area: Rect, drag: &mut Option<Drag>, line: Option<f32>, actions: &mut Vec<Action>) {
    let Some(state) = drag else { return };
    let p = Palette::get(ui.ctx());
    let pointer = ui.ctx().pointer_latest_pos();

    if let Some(y) = line {
        // The line glides between gaps instead of jumping.
        let y = ui.ctx().animate_value_with_time(Id::unique("drop_line"), y, 0.08);
        let painter = ui.painter_at(area);
        painter.line_segment(
            [egui::pos2(area.left() + 4.0, y), egui::pos2(area.right() - 4.0, y)],
            egui::Stroke::new(2.0, p.accent),
        );
        painter.circle_filled(egui::pos2(area.left() + 4.0, y), 3.5, p.accent);
    }
    if let Some(pos) = pointer {
        let layer = egui::LayerId::new(egui::Order::Tooltip, Id::unique("drag_ghost"));
        let painter = ui.ctx().layer_painter(layer);
        let text = tf(k::mods::N_MODS, &[("n", &state.ids.len().to_string())]);
        let font = egui::TextStyle::Small.resolve(ui.style());
        let galley = painter.layout_no_wrap(text, font, p.on_accent());
        let rect = Rect::from_min_size(pos + vec2(14.0, 6.0), galley.size() + vec2(16.0, 8.0));
        painter.rect_filled(rect, 8, p.accent);
        painter.galley(rect.min + vec2(8.0, 4.0), galley, p.on_accent());
    }
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);

    if ui.input(|i| i.pointer.any_released()) {
        if let Some(target) = state.target {
            actions.push(Action::Drop(std::mem::take(&mut state.ids), target));
        }
        *drag = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use moon_core::{ModKind, ModList};

    #[test]
    fn header_only_targets_matching_regular_mods_even_in_collapsed_groups() {
        let mut list = ModList::new();
        let outside = list.push("Other", true, ModKind::Regular);
        list.push("Match DLC", true, ModKind::Foreign);
        let group = list.push("Match group", false, ModKind::Separator);
        let on = list.push("Match one", true, ModKind::Regular);
        let off = list.push("Match two", false, ModKind::Regular);
        list.push("Unrelated", false, ModKind::Regular);
        let mut view = ViewState::new();
        view.toggle_collapsed(group);
        let rows = |view: &ViewState| visible_rows(&list, view, |_, _| SortValue::Int(0));
        assert_eq!(toggle_targets(&list, &rows(&view), false), [outside]);
        view.filter = "match".into();
        let filtered = rows(&view);
        assert_eq!(EnabledCount::from_rows(&list, &filtered), EnabledCount { enabled: 1, total: 2 });
        assert_eq!(toggle_targets(&list, &filtered, true), [off]);
        assert_eq!(toggle_targets(&list, &filtered, false), [on]);
        view.filter = "DLC".into();
        assert_eq!(EnabledCount::from_rows(&list, &rows(&view)), EnabledCount::default());
    }

    #[test]
    fn groups_count_their_own_mods() {
        let mut list = ModList::new();
        list.push("Above every separator", true, ModKind::Regular);
        let group = list.push("Group", false, ModKind::Separator);
        list.push("DLC", true, ModKind::Foreign);
        list.push("on", true, ModKind::Regular);
        list.push("off", false, ModKind::Regular);
        let empty = list.push("Empty", false, ModKind::Separator);
        let last = list.push("Last", false, ModKind::Separator);
        list.push("also off", false, ModKind::Regular);

        let groups = EnabledCount::by_group(&list);
        assert_eq!(groups[&group], EnabledCount { enabled: 1, total: 2 });
        assert_eq!(groups.get(&empty), None);
        assert_eq!(groups[&last], EnabledCount { enabled: 0, total: 1 });
    }
}
