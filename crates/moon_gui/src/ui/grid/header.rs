//! The grid header: column titles that sort on click, with an animated direction arrow.
//! Edges resize a column, titles drag to reorder, and a right click shows or hides columns;
//! all of it is kept in the view state (saved with the settings).

use crate::plugin_api::Registry;
use egui::{Align2, CursorIcon, Rect, Sense, Stroke, TextStyle, Ui, pos2, vec2};
use egui_glass::{MenuItem, Palette};
use moon_grid::{SortBy, ViewState};
use moon_i18n::{k, t, tf};

const HEADER_H: f32 = 26.0;
/// Width of the grab area on a column's right edge.
const EDGE: f32 = 6.0;
/// How far a title moves before it is a reorder and not a click.
const DRAG_START: f32 = 6.0;

/// `cols`: the columns as drawn, (index in the registry, width). `left`: space before the
/// first column (the conflict-link gutter). Returns the state the user clicked the checkbox to.
pub(super) fn show(
    ui: &mut Ui,
    session: &moon_core::Session,
    registry: &Registry,
    cols: &[(usize, f32)],
    view: &mut ViewState,
    left: f32,
    count: super::EnabledCount,
) -> Option<bool> {
    let mut set_all = None;
    let p = Palette::get(ui.ctx());
    let (rect, back) = ui.allocate_exact_size(vec2(ui.available_width(), HEADER_H), Sense::click());
    let painter = ui.painter_at(rect);
    egui_glass::paint::gradient_rect(
        &painter,
        rect,
        egui::CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 },
        p.fill2.gamma_multiply(0.65),
        p.fill.gamma_multiply(0.25),
    );
    painter.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, p.line.gamma_multiply(0.55)));

    let columns = registry.columns();
    let shown: Vec<&str> = cols.iter().map(|&(i, _)| columns[i].id()).collect();
    let ids: Vec<&str> = columns.iter().map(|c| c.id()).collect();
    let font = TextStyle::Small.resolve(ui.style());
    let mut x = rect.left() + left;
    let mut cells = Vec::with_capacity(cols.len());
    let mut reorder = None;
    let mut edges = Vec::with_capacity(cols.len());
    for (at, &(index, width)) in cols.iter().enumerate() {
        let column = &columns[index];
        let cell = Rect::from_min_size(pos2(x, rect.top()), vec2(width, HEADER_H));
        cells.push(cell);
        x += width;
        // The priority column sorts by the list order itself; others by their values. Compared
        // without building a `SortBy` (which owns a String): this runs every frame.
        let is_priority = column.id() == "priority";
        let sortable = is_priority || column.sortable();
        let active = match &view.sort {
            SortBy::Priority => is_priority,
            SortBy::Column(id) => id == column.id(),
        };
        if column.id() == "enabled" {
            let mut checked = count.total > 0 && count.enabled == count.total;
            let indeterminate = count.enabled > 0 && !checked;
            let builder = egui::UiBuilder::new()
                .max_rect(cell.shrink2(vec2(6.0, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center));
            let mut child = ui.new_child(builder);
            let check = egui::Checkbox::without_text(&mut checked).indeterminate(indeterminate);
            let hint = if view.is_filtered() {
                k::mods::TOGGLE_MATCHING_MODS
            } else {
                k::mods::ENABLE_OR_DISABLE_ALL_VISIBLE_MODS
            };
            let response = child.add_enabled(count.total > 0, check).on_hover_ui(|ui| {
                ui.label(tf(hint, &[("n", &count.total.to_string())]));
            });
            if response.changed() {
                set_all = Some(checked);
            }
        } else {
            let id = ui.scope_id().with(("header", column.id()));
            let resp = ui.interact(cell.with_max_x(cell.right() - EDGE / 2.0), id, Sense::click_and_drag());
            let color = if active || resp.hovered() { p.text } else { p.text2 };
            let title_pos = pos2(cell.left() + 8.0, cell.center().y);
            painter.with_clip_rect(cell).text(title_pos, Align2::LEFT_CENTER, column.title(), font.clone(), color);
            if active {
                sort_arrow(ui, &painter, cell, view.ascending, &p);
            }
            if sortable && resp.clicked() {
                view.click_header(if is_priority { SortBy::Priority } else { SortBy::Column(column.id().to_owned()) });
            }
            reorder = reorder.or_else(|| drag_title(ui, &resp, column.id()));
            resp.context_menu(|ui| egui_glass::frost::menu(ui, |ui| column_menu(ui, session, registry, view)));
        }
        let next = cols.get(at.saturating_add(1)).map(|&(i, w)| (columns[i].id(), w));
        edges.push((cell, column.id(), next));
    }
    // A border between titles, as a table has.
    for cell in cells.iter().skip(1) {
        painter.vline(cell.left(), rect.y_range().shrink(4.0), Stroke::new(1.0, p.line.gamma_multiply(0.55)));
    }
    // Edges after every title: a later widget wins where two overlap, and an edge reaches into
    // the next title. Registered before it, a drag on the edge's right half moved that column
    // instead of resizing.
    // Right of the name column the columns are pinned to the right side, so the column a
    // border sizes is the one after it there: the border then follows the pointer.
    let fill_at = edges.iter().position(|(_, id, _)| *id == "name").unwrap_or(usize::MAX);
    for (at, (cell, id, next)) in edges.into_iter().enumerate() {
        resize_edge(ui, cell, &ids, id, next, at >= fill_at, view);
    }
    if let Some((id, pointer_x)) = reorder {
        drop_column(ui, &cells, &shown, id, pointer_x, view, &p);
    }
    back.context_menu(|ui| egui_glass::frost::menu(ui, |ui| column_menu(ui, session, registry, view)));
    set_all
}

/// The sort direction arrow; rotates between up and down when the direction flips.
fn sort_arrow(ui: &Ui, painter: &egui::Painter, cell: Rect, ascending: bool, p: &Palette) {
    let t = ui.ctx().animate_bool_with_time(ui.scope_id().with("sort_dir"), ascending, 0.15);
    let c = pos2(cell.right() - 12.0, cell.center().y);
    let dy = egui::lerp(3.0..=-3.0, t);
    painter.line_segment([c + vec2(-3.5, -dy * 0.5), c + vec2(0.0, dy * 0.5)], Stroke::new(1.4, p.accent));
    painter.line_segment([c + vec2(0.0, dy * 0.5), c + vec2(3.5, -dy * 0.5)], Stroke::new(1.4, p.accent));
}

/// A title being dragged sideways: `(column id, pointer x)` while it moves and in the frame
/// it is dropped.
fn drag_title(ui: &Ui, resp: &egui::Response, id: &'static str) -> Option<(&'static str, f32)> {
    // The press origin is kept here: egui clears its own on the release frame, the one
    // frame where the move is applied.
    if resp.drag_started()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        ui.data_mut(|d| d.insert_temp(resp.id, pos.x));
    }
    if !(resp.dragged() || resp.drag_stopped()) {
        return None;
    }
    let origin = ui.data(|d| d.get_temp::<f32>(resp.id))?;
    let pos = ui.input(|i| i.pointer.latest_pos())?;
    ((pos.x - origin).abs() > DRAG_START).then_some((id, pos.x))
}

/// The insertion mark while a title is dragged, and the move when it is released.
fn drop_column(ui: &Ui, cells: &[Rect], shown: &[&str], id: &str, pointer_x: f32, view: &mut ViewState, p: &Palette) {
    // The gap nearest to the pointer: before cell `to`.
    let to = cells.iter().position(|c| pointer_x < c.center().x).unwrap_or(cells.len());
    let gap = cells.get(to).map_or_else(|| cells.last().map_or(0.0, |c| c.right()), |c| c.left());
    let top = cells.first().map_or(0.0, |c| c.top());
    ui.painter().line_segment([pos2(gap, top + 3.0), pos2(gap, top + HEADER_H - 3.0)], Stroke::new(2.0, p.accent));
    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    if ui.input(|i| i.pointer.any_released()) {
        let from = shown.iter().position(|c| *c == id).unwrap_or(0);
        // Taking the column out first shifts the gaps after it by one.
        let to = if to > from { to.saturating_sub(1) } else { to };
        view.columns.move_to(shown, id, to);
    }
}

/// The grab area on a column's right edge. `next`: the next column, with width. `after_fill`:
/// the edge is at or right of the stretching name column, so it sizes the next column (a drag
/// to the right makes it narrower); the last edge there has nothing to size.
fn resize_edge(
    ui: &Ui,
    cell: Rect,
    ids: &[&str],
    id: &'static str,
    next: Option<(&'static str, f32)>,
    after_fill: bool,
    view: &mut ViewState,
) {
    let (target, width, sign) = match (after_fill, next) {
        (true, Some((next, width))) => (next, width, -1.0),
        (true, None) => return,
        (false, _) => (id, cell.width(), 1.0),
    };
    let edge = Rect::from_center_size(pos2(cell.right(), cell.center().y), vec2(EDGE, HEADER_H));
    let resp = ui.interact(edge, ui.scope_id().with(("edge", id)), Sense::click_and_drag());
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    if resp.dragged() {
        view.columns.set_width(ids, target, (width + resp.drag_delta().x * sign).max(32.0));
    }
    if resp.double_clicked() {
        // Back to the default width, as list views do on a double click of the edge.
        view.columns.reset_width(target);
    }
}

/// Show or hide columns, or go back to the default layout.
fn column_menu(ui: &mut Ui, session: &moon_core::Session, registry: &Registry, view: &mut ViewState) {
    for column in registry.columns() {
        // The name and enabled columns are the list itself: always shown.
        if !column.applies(session) || matches!(column.id(), "name" | "enabled") {
            continue;
        }
        let shown = !view.columns.is_hidden(column.id());
        let mark = if shown { "✔" } else { "" };
        if ui.add(MenuItem::new(column.title()).trailing(mark)).clicked() {
            let ids: Vec<&str> = registry.columns().iter().map(|c| c.id()).collect();
            view.columns.set_hidden(&ids, column.id(), shown);
        }
    }
    ui.separator();
    if ui.add(MenuItem::new(t(k::mods::RESET_COLUMNS))).clicked() {
        view.columns = moon_grid::ColumnLayout::default();
        ui.close();
    }
}
