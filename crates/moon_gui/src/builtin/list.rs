//! The header of a side panel list, with what the mod grid's header offers: click a title to
//! sort (again: reverse), drag a title to reorder, drag an edge to resize (double click:
//! default width), right click to show or hide columns. The layout and the sort are kept
//! per list in the settings (`PanelCtx::lists`).
//!
//! Also the cell painter the lists share: text cut with "…" to its column, and a tooltip
//! with the full text of every cut cell when the row is hovered.

use egui::{
    Align2, Color32, CursorIcon, FontId, Rangef, Rect, RectAlign, Response, Sense, Stroke, TextStyle, Tooltip, Ui,
    pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};
use egui_glass::{MenuItem, Palette, widgets::SortBy};
use moon_grid::{ListView, SortKey};
use moon_i18n::{k, t};

/// Row ids refer to one snapshot. Ranges and bulk actions use its visible order.
#[derive(Debug, Default)]
pub(super) struct FileSelection {
    ids: rustc_hash::FxHashSet<usize>,
    anchor: Option<usize>,
}

impl FileSelection {
    fn click(&mut self, id: usize, ctrl: bool, shift: bool, visible: impl Iterator<Item = usize>) {
        if !ctrl {
            self.ids.clear();
        }
        if shift && let Some(anchor) = self.anchor {
            let mut inside = false;
            for key in visible {
                let endpoint = key == anchor || key == id;
                if endpoint || inside {
                    self.ids.insert(key);
                }
                if endpoint {
                    if inside || anchor == id {
                        break;
                    }
                    inside = true;
                }
            }
            return;
        }
        self.anchor = Some(id);
        if !self.ids.insert(id) {
            self.ids.remove(&id);
        }
    }

    pub(super) fn retain(&mut self, shown: &[usize]) {
        if self.ids.is_empty() && self.anchor.is_none() {
            return;
        }
        let visible: rustc_hash::FxHashSet<_> = shown.iter().copied().collect();
        self.ids.retain(|id| visible.contains(id));
        self.anchor = self.anchor.filter(|id| visible.contains(id));
    }
    pub(super) fn keys(
        &mut self,
        ui: &Ui,
        visible: impl Iterator<Item = usize> + Clone,
        text: impl Fn(usize) -> String,
    ) {
        let focus = list_focus(ui);
        if !focus.has_focus() || egui::Popup::is_any_open(ui.ctx()) {
            return;
        }
        if select_all_pressed(ui) {
            self.anchor = visible.clone().next();
            self.ids = visible.clone().collect();
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            *self = Self::default();
        }
        if ui.input(|i| i.events.contains(&egui::Event::Copy)) && !self.ids.is_empty() {
            ui.ctx().copy_text(visible.filter(|id| self.ids.contains(id)).map(text).collect::<Vec<_>>().join("\n"));
        }
    }

    pub(super) fn row(
        &mut self,
        ui: &Ui,
        response: &Response,
        id: usize,
        visible: impl Iterator<Item = usize>,
        p: &Palette,
    ) {
        if response.clicked() && !crate::ui::explorer_click(response) {
            let m = ui.input(|i| i.modifiers);
            self.click(id, m.command, m.shift, visible);
        } else if response.secondary_clicked() && !self.ids.contains(&id) {
            self.click(id, false, false, std::iter::empty());
        }
        if self.ids.contains(&id) || response.hovered() {
            ui.painter().rect_filled(response.rect, 4.0, if self.ids.contains(&id) { p.sel } else { p.fill2 });
        }
    }

    pub(super) fn targets(&self, id: usize) -> impl Iterator<Item = usize> + '_ {
        self.ids.iter().copied().filter(move |_| self.ids.contains(&id)).chain((!self.ids.contains(&id)).then_some(id))
    }
}

/// The "Copy path" entry of a menu: `paths`, one per line.
pub(crate) fn copy_path_item<P: AsRef<std::path::Path>>(ui: &mut Ui, label: &str, paths: &[P]) {
    if ui.add(MenuItem::new(label)).clicked() {
        let lines: Vec<String> = paths.iter().map(|p| shown_path(p.as_ref())).collect();
        ui.ctx().copy_text(lines.join("\n"));
        ui.close();
    }
}

/// A path as the system writes it: mod files are kept with `/`, which not every Windows
/// program that a path is pasted into takes.
fn shown_path(path: &std::path::Path) -> String {
    let text = path.display().to_string();
    if cfg!(windows) { text.replace('/', "\\") } else { text }
}

/// A packed entry can reveal its container but must never delete it.
pub(super) fn file_menu(
    ui: &mut Ui,
    ctx: &mut crate::plugin_api::PanelCtx<'_>,
    paths: Vec<std::path::PathBuf>,
    trash: bool,
) -> bool {
    use crate::plugin_api::Request;
    if paths.is_empty() {
        return false;
    }
    let label = |key| format!("{} ({})", t(key), paths.len());
    if ui.add(MenuItem::new(label(k::tree::REVEAL))).clicked() {
        ctx.requests.push(Request::RevealMany(paths));
        ui.close();
        return false;
    }
    copy_path_item(ui, &label(k::tree::COPY_PATH), &paths);
    if trash && ui.add(MenuItem::new(label(k::saves::DELETE)).danger()).clicked() {
        ctx.requests.push(Request::Trash(paths));
        ui.close();
        return true;
    }
    false
}

#[cfg(windows)]
#[test]
fn copied_paths_use_the_separator_of_the_system() {
    assert_eq!(shown_path(std::path::Path::new(r"D:\mods\A/textures/x.dds")), r"D:\mods\A\textures\x.dds");
}

#[test]
fn file_ranges_follow_display_order() {
    let mut s = FileSelection::default();
    let order = [3, 1, 5, 0];
    s.click(5, false, false, order.into_iter());
    s.click(3, false, true, order.into_iter());
    assert_eq!(s.ids, [3, 1, 5].into_iter().collect());
    s.click(1, true, false, order.into_iter());
    assert_eq!(s.ids, [3, 5].into_iter().collect());
    s.click(0, true, true, order.into_iter());
    assert_eq!(s.ids.len(), 4);
}

const HEADER_H: f32 = 24.0;
const EDGE: f32 = 6.0;
const DRAG_START: f32 = 6.0;
const GAP: f32 = 8.0;
/// Room for the list's floating scroll bar on the right.
const SCROLL_BAR: f32 = 12.0;

/// A focus target for the list body, independent of which virtual rows are rendered.
fn list_focus(ui: &Ui) -> Response {
    let area = Rect::from_x_y_ranges(ui.max_rect().x_range(), ui.clip_rect().y_range()).intersect(ui.clip_rect());
    let response = ui.interact(area, ui.scope_id().with("list_keys"), Sense::focusable_noninteractive());
    // Rows handle the click. Claim list focus on release, after egui clears
    // the previous focus for clicks on a different widget.
    if ui.input(|i| i.pointer.primary_clicked()) && ui.rect_contains_pointer(area) {
        response.request_focus();
    }
    response
}

pub(super) fn select_all(ui: &Ui) -> bool {
    let focus = list_focus(ui);
    focus.has_focus() && !egui::Popup::is_any_open(ui.ctx()) && select_all_pressed(ui)
}

fn select_all_pressed(ui: &Ui) -> bool {
    ui.input_mut(|i| {
        i.consume_key(egui::Modifiers::CTRL, egui::Key::A) || i.consume_key(egui::Modifiers::COMMAND, egui::Key::A)
    })
}

/// File lists have per-row actions. Select their filtered contents for copying
/// without turning a single-file command into a bulk operation.
pub(super) fn copy_selection(ui: &Ui, text: impl FnOnce() -> String) {
    let focus = list_focus(ui);
    let id = focus.id.with("all");
    let mut selected = ui.data(|d| d.get_temp::<bool>(id).unwrap_or_default());
    if !focus.has_focus() || ui.input(|i| i.pointer.primary_pressed() || i.key_pressed(egui::Key::Escape)) {
        selected = false;
    } else if !egui::Popup::is_any_open(ui.ctx()) {
        selected |= select_all_pressed(ui);
        if selected && ui.input(|i| i.events.contains(&egui::Event::Copy)) {
            ui.ctx().copy_text(text());
        }
    }
    ui.data_mut(|d| d.insert_temp(id, selected));
    if selected {
        ui.painter().rect_filled(ui.max_rect(), 0.0, Palette::get(ui.ctx()).sel);
    }
}

/// How wide a column is by default.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Width {
    Fixed(f32),
    /// A share of the row.
    Share(f32),
    /// The rest; the list's main column, always shown.
    Fill,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Col<'a> {
    pub(super) id: &'static str,
    pub(super) title: &'a str,
    pub(super) width: Width,
    pub(super) sortable: bool,
}

impl<'a> Col<'a> {
    pub(super) const fn new(id: &'static str, title: &'a str, width: Width) -> Self {
        Self { id, title, width, sortable: true }
    }
}

/// The header's result: the x range of each column (by index into the columns given;
/// `None` when hidden) and the sort order.
pub(super) struct Header {
    pub(super) cols: Vec<Option<Rangef>>,
    pub(super) sort: SortBy,
}

impl Header {
    /// The cell of column `c` in `row`, when shown.
    pub(super) fn cell(&self, c: usize, row: Rect) -> Option<Rect> {
        self.cols[c].map(|x| Rect::from_x_y_ranges(x, row.y_range()))
    }
}

/// Paint the header. `default_sort`: the column index and direction when the user never
/// chose one.
pub(super) fn header(ui: &mut Ui, columns: &[Col<'_>], view: &mut ListView, default_sort: SortBy) -> Header {
    let p = Palette::get(ui.ctx());
    let (rect, back) = ui.allocate_exact_size(vec2(ui.available_width(), HEADER_H), Sense::click());
    let ids: Vec<&str> = columns.iter().map(|c| c.id).collect();
    // The fill column is never hidden: it is the list itself.
    let order: Vec<usize> =
        view.columns.order(&ids).into_iter().chain(columns.iter().position(|c| c.width == Width::Fill)).fold(
            Vec::new(),
            |mut v, i| {
                if !v.contains(&i) {
                    v.push(i);
                }
                v
            },
        );
    let row = Rangef::new(rect.left() + 6.0, rect.right() - SCROLL_BAR);
    let width_of = |i: usize| match (view.columns.width(columns[i].id), columns[i].width) {
        (_, Width::Fill) => 0.0,
        (Some(w), _) => w,
        (None, Width::Fixed(w)) => w,
        (None, Width::Share(s)) => row.span() * s,
    };
    let fixed: f32 = order.iter().map(|&i| width_of(i)).sum::<f32>() + GAP * order.len().saturating_sub(1) as f32;
    let fill = (row.span() - fixed).max(40.0);
    let mut cols = vec![None; columns.len()];
    let mut x = row.min;
    for &i in &order {
        let w = if columns[i].width == Width::Fill { fill } else { width_of(i) };
        cols[i] = Some(Rangef::new(x, x + w));
        x += w + GAP;
    }

    let sort = view
        .sort
        .as_ref()
        .and_then(|k| ids.iter().position(|id| *id == k.column).map(|c| SortBy::new(c, k.descending)))
        .unwrap_or(default_sort);
    let font = TextStyle::Small.resolve(ui.style());
    let shown: Vec<&str> = order.iter().map(|&i| columns[i].id).collect();
    let cells: Vec<Rect> =
        order.iter().filter_map(|&i| cols[i]).map(|x| Rect::from_x_y_ranges(x, rect.y_range())).collect();
    let mut reorder = None;
    for (at, &i) in order.iter().enumerate() {
        let column = &columns[i];
        let cell = cells[at];
        let id = ui.scope_id().with(("list_title", column.id));
        let resp = ui.interact(cell.with_max_x(cell.right() - EDGE / 2.0), id, Sense::click_and_drag());
        let active = sort.column == i;
        let color = if active || resp.hovered() { p.text } else { p.text3 };
        let arrow = match (active, sort.descending) {
            (false, _) => "",
            (true, false) => " ⏶",
            (true, true) => " ⏷",
        };
        let title = format!("{}{arrow}", column.title);
        ui.painter().with_clip_rect(cell).text(cell.left_center(), Align2::LEFT_CENTER, title, font.clone(), color);
        if column.sortable && resp.clicked() {
            let descending = active && !sort.descending;
            view.sort = Some(SortKey { column: column.id.to_owned(), descending });
        }
        // The press origin is kept here: egui clears its own on the release frame, the one
        // frame where the move is applied.
        if resp.drag_started()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            ui.data_mut(|d| d.insert_temp(id, pos.x));
        }
        if (resp.dragged() || resp.drag_stopped())
            && let (Some(origin), Some(pos)) =
                (ui.data(|d| d.get_temp::<f32>(id)), ui.input(|i| i.pointer.latest_pos()))
            && (pos.x - origin).abs() > DRAG_START
        {
            reorder = Some((column.id, pos.x));
        }
        resp.context_menu(egui_glass::frost::menu_contents(|ui| menu(ui, columns, view)));
    }
    // A border between titles, as a table has.
    for cell in cells.iter().skip(1) {
        let x = cell.left() - GAP / 2.0;
        ui.painter().vline(x, rect.y_range().shrink(4.0), Stroke::new(1.0, p.line));
    }
    // Edges after every title: where they overlap the later widget wins, and an edge reaches
    // into the next title (a resize must not turn into a reorder). Right of the fill column the
    // columns are pinned to the right side, so a border there sizes the column after it: the
    // border then follows the pointer. The last border there has nothing to size.
    let fill_at = order.iter().position(|&i| columns[i].width == Width::Fill).unwrap_or(usize::MAX);
    for (at, &i) in order.iter().enumerate() {
        match order.get(at.saturating_add(1)) {
            Some(&n) if at >= fill_at => {
                resize(ui, cells[at], cells[at.saturating_add(1)], true, &ids, columns[n].id, view);
            }
            None if at >= fill_at => {}
            _ => resize(ui, cells[at], cells[at], false, &ids, columns[i].id, view),
        }
    }
    if let Some((id, x)) = reorder {
        let to = cells.iter().position(|c| x < c.center().x).unwrap_or(cells.len());
        let gap = cells.get(to).map_or_else(|| cells.last().map_or(0.0, |c| c.right()), |c| c.left() - GAP / 2.0);
        ui.painter().vline(gap, rect.y_range(), Stroke::new(2.0, p.accent));
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        if ui.input(|i| i.pointer.any_released()) {
            let from = shown.iter().position(|c| *c == id).unwrap_or(0);
            view.columns.move_to(&shown, id, if to > from { to.saturating_sub(1) } else { to });
        }
    }
    back.context_menu(egui_glass::frost::menu_contents(|ui| menu(ui, columns, view)));
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, p.line));
    let sort = view
        .sort
        .as_ref()
        .and_then(|k| ids.iter().position(|id| *id == k.column).map(|c| SortBy::new(c, k.descending)))
        .unwrap_or(default_sort);
    Header { cols, sort }
}

/// The draggable border after `edge_of`, sizing `sized` (`inverse`: the column after the
/// border, which a drag to the right makes narrower).
fn resize(ui: &Ui, edge_of: Rect, sized: Rect, inverse: bool, ids: &[&str], id: &'static str, view: &mut ListView) {
    let edge = Rect::from_center_size(pos2(edge_of.right() + GAP / 2.0, edge_of.center().y), vec2(EDGE, HEADER_H));
    let resp = ui.interact(edge, ui.scope_id().with(("list_edge", id, inverse)), Sense::click_and_drag());
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    if resp.dragged() {
        let delta = resp.drag_delta().x;
        let width = if inverse { sized.width() - delta } else { sized.width() + delta };
        view.columns.set_width(ids, id, width.max(24.0));
    }
    if resp.double_clicked() {
        view.columns.reset_width(id);
    }
}

fn menu(ui: &mut Ui, columns: &[Col<'_>], view: &mut ListView) {
    for column in columns.iter().filter(|c| c.width != Width::Fill) {
        let shown = !view.columns.is_hidden(column.id);
        if ui.add(MenuItem::new(column.title).trailing(if shown { "✔" } else { "" })).clicked() {
            let ids: Vec<&str> = columns.iter().map(|c| c.id).collect();
            view.columns.set_hidden(&ids, column.id, shown);
        }
    }
    ui.separator();
    if ui.add(MenuItem::new(t(k::mods::RESET_COLUMNS))).clicked() {
        // Columns only: a tree or flat display stays as chosen.
        *view = ListView { flat: view.flat, ..ListView::default() };
        ui.close();
    }
}

/// Cells of one row: paints text cut to its cell and remembers what was cut, for the
/// row's tooltip.
pub(super) struct Cells {
    cut: Vec<String>,
}

impl Cells {
    pub(super) fn new() -> Self {
        Self { cut: Vec::new() }
    }

    /// `text` left (or right) aligned in `cell`, cut with "…" when it does not fit.
    pub(super) fn text(&mut self, ui: &Ui, cell: Option<Rect>, text: &str, font: FontId, color: Color32, right: bool) {
        let Some(cell) = cell else { return };
        let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
        job.wrap = TextWrapping::truncate_at_width(cell.width().max(0.0));
        let galley = ui.painter().layout_job(job);
        if galley.elided {
            self.cut.push(text.to_owned());
        }
        let x = if right { cell.right() - galley.size().x } else { cell.left() };
        ui.painter().galley(pos2(x, cell.center().y - galley.size().y / 2.0), galley, color);
    }

    /// Body-sized text.
    pub(super) fn body(&mut self, ui: &Ui, cell: Option<Rect>, text: &str, color: Color32) {
        self.text(ui, cell, text, TextStyle::Body.resolve(ui.style()), color, false);
    }

    /// Small text.
    pub(super) fn small(&mut self, ui: &Ui, cell: Option<Rect>, text: &str, color: Color32, right: bool) {
        self.text(ui, cell, text, TextStyle::Small.resolve(ui.style()), color, right);
    }

    /// The row's tooltip: the full text of every cut cell, then `extra` lines (`has_extra`:
    /// whether there are any; no tooltip at all when nothing was cut and there are none).
    pub(super) fn tooltip(self, response: Response, has_extra: bool, extra: impl FnOnce(&mut Ui)) -> Response {
        self.show(Tooltip::for_enabled(&response), has_extra, extra);
        response
    }

    /// [`Self::tooltip`] beside the list instead of below the row: a tall one would cover the
    /// rows the user is comparing. Always on the left, since the side panel is at the window's
    /// right edge; near the bottom it grows upwards.
    pub(super) fn tooltip_left(self, response: Response, has_extra: bool, extra: impl FnOnce(&mut Ui)) -> Response {
        let mut tooltip = Tooltip::for_enabled(&response);
        tooltip.popup = tooltip.popup.align(RectAlign::LEFT_START).align_alternatives(&[RectAlign::LEFT_END]);
        self.show(tooltip, has_extra, extra);
        response
    }

    fn show(self, tooltip: Tooltip<'_>, has_extra: bool, extra: impl FnOnce(&mut Ui)) {
        if self.cut.is_empty() && !has_extra {
            return;
        }
        tooltip.show(egui_glass::frost::tooltip_contents(|ui| {
            for text in &self.cut {
                ui.label(text);
            }
            if has_extra {
                extra(ui);
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers, PointerButton, RawInput, ScrollArea};

    #[test]
    fn left_tooltip_never_covers_the_list() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        for y in [20.0, 300.0, 570.0] {
            let ctx = egui::Context::default();
            let row = Rect::from_min_size(pos2(500.0, y), vec2(300.0, 22.0));
            let mut shown = None;
            for frame in 0..10 {
                let input = RawInput {
                    screen_rect: Some(screen),
                    time: Some(f64::from(frame)),
                    events: if frame == 0 { vec![Event::PointerMoved(row.center())] } else { vec![] },
                    ..Default::default()
                };
                ctx.run_ui(input, |ui| {
                    let response = ui.interact(row, egui::Id::unique("row"), Sense::click());
                    let id = Tooltip::next_tooltip_id(ui.ctx(), response.id);
                    Cells::new().tooltip_left(response, true, |ui| {
                        ui.allocate_space(vec2(200.0, 250.0));
                    });
                    shown = egui::AreaState::load(ui.ctx(), id).map(|area| area.rect());
                })
                .drop_without_applying_deltas();
            }
            let shown = shown.expect("the tooltip opens");
            assert!(shown.right() <= row.left() && screen.contains_rect(shown), "row at {y}: {shown:?}");
        }
    }

    #[test]
    fn only_alt_left_click_opens_explorer() {
        let ctx = egui::Context::default();
        let pos = pos2(35.0, 20.0);
        let frame = |modifiers, mut events: Vec<Event>| {
            events.insert(0, Event::ModifiersChanged(modifiers));
            let mut open = false;
            ctx.run_ui(RawInput { events, ..Default::default() }, |ui| {
                let (_, row) = ui.allocate_exact_size(vec2(160.0, 30.0), Sense::click_and_drag());
                open = crate::ui::explorer_click(&row);
            })
            .drop_without_applying_deltas();
            open
        };
        frame(Modifiers::NONE, vec![]);
        for modifiers in [
            Modifiers::CTRL,
            Modifiers::SHIFT,
            Modifiers::CTRL | Modifiers::SHIFT,
            Modifiers::ALT | Modifiers::CTRL,
            Modifiers::NONE,
            Modifiers::ALT,
        ] {
            let click = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers };
            assert!(!frame(modifiers, vec![Event::PointerMoved(pos), click(true)]));
            assert_eq!(frame(modifiers, vec![click(false)]), modifiers == Modifiers::ALT);
        }
    }

    #[test]
    fn select_all_belongs_to_the_clicked_list_until_a_text_field_takes_focus() {
        let ctx = egui::Context::default();
        let pos = pos2(50.0, 52.0);
        let click =
            |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let key =
            Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::CTRL };
        for copy_only in [false, true] {
            let frame = |events, edit: bool| {
                let mut selected = false;
                ctx.run_ui(RawInput { events, ..Default::default() }, |ui| {
                    let search = ui.text_edit_singleline(&mut String::new());
                    if edit {
                        search.request_focus();
                    }
                    ScrollArea::vertical().max_height(110.0).show_rows(ui, 22.0, 100, |ui, range| {
                        if copy_only {
                            copy_selection(ui, || {
                                selected = true;
                                String::new()
                            });
                        } else {
                            selected |= select_all(ui);
                        }
                        for _ in range {
                            ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click_and_drag());
                        }
                    });
                })
                .drop_without_applying_deltas();
                selected
            };
            frame(vec![], false);
            frame(vec![Event::PointerMoved(pos), click(true)], false);
            frame(vec![click(false)], false);
            if copy_only {
                frame(vec![key.clone()], false);
                assert!(frame(vec![Event::Copy], false));
            } else {
                assert!(frame(vec![key.clone()], false));
            }
            frame(vec![], true);
            assert!(!frame(vec![key.clone(), Event::Copy], true));
        }
    }
}
