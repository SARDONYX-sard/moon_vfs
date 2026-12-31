//! A row of the plugins list: checkbox and name, origin mod, flags, priority, load order
//! index, painted in the header's columns; click selects, drag reorders, right click opens
//! MO2's plugin menu.

use crate::plugin_api::{PanelCtx, Request};
use crate::ui::list_style;
use egui::{Rect, RichText, Sense, Ui, pos2, vec2};
use egui_glass::Palette;
use moon_i18n::{k, t, tf};

use super::{PluginsPanel, ROW};
use crate::builtin::list::{Cells, Header};

/// The columns, as in MO2 plus the origin mod.
pub(super) const NAME: usize = 0;
pub(super) const ORIGIN: usize = 1;
pub(super) const FLAGS: usize = 2;
pub(super) const PRIORITY: usize = 3;
pub(super) const INDEX: usize = 4;
pub(super) const CONFLICTS: usize = 5;

impl PluginsPanel {
    fn checkbox_request(&self, plugins: &[moon_core::plugins::Plugin], index: usize, enabled: bool) -> Request {
        let clicked = &plugins[index];
        let names = if self.selected.contains(&clicked.key) {
            plugins.iter().filter(|p| !p.primary && self.selected.contains(&p.key)).map(|p| p.name.clone()).collect()
        } else {
            vec![clicked.name.clone()]
        };
        Request::SetPluginsEnabled(names, enabled)
    }

    /// One row of plugin `i`; `can_drag` is false while sorted by anything but priority
    /// (a drop position in a sorted view would not be a load order position).
    pub(super) fn row(
        &mut self,
        ui: &mut Ui,
        ctx: &mut PanelCtx<'_>,
        (shown, i, picked): (&[usize], usize, Option<usize>),
        head: &Header,
        can_drag: bool,
        allow_hover: bool,
    ) {
        let p = Palette::get(ui.ctx());
        // Copies the shared reference: `ctx` stays free to be borrowed mutably below.
        let session = ctx.session;
        let plugin = &session.plugins().plugins()[i];
        let locked = ctx.session.plugins().is_locked(plugin);
        let can_drag = can_drag && !locked;
        let key = plugin.key.as_str();
        let selected = self.selected.contains(key);
        let sense = if can_drag { Sense::click_and_drag() } else { Sense::click() };
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), sense);
        let hover = allow_hover && response.hovered();
        // Same perspective as the mod list: green when the picked plugin wins.
        let tint = picked.and_then(|index| self.records.get(index)).and_then(|conflict| {
            if conflict.earlier.binary_search(&i).is_ok() {
                Some(p.ok)
            } else if conflict.later.binary_search(&i).is_ok() {
                Some(p.danger)
            } else {
                None
            }
        });
        // Only colored: a mod can have many plugins, so there is no one row to scroll to.
        let of_picked_mod = plugin.origin.is_some_and(|id| ctx.selection.contains(&id));
        if selected || hover || of_picked_mod || tint.is_some() {
            let base = match tint {
                Some(color) => color.gamma_multiply(0.22),
                None if of_picked_mod => p.accent.gamma_multiply(0.14),
                None => egui::Color32::TRANSPARENT,
            };
            let fill = list_style::row_fill(&p, base, f32::from(hover), f32::from(selected));
            ui.painter().rect_filled(rect.shrink2(vec2(2.0, 0.5)), 6, fill);
        }
        if of_picked_mod {
            ui.painter().rect_filled(mod_bar(rect), 1, p.accent);
        }
        let mut cells = Cells::new();
        // Checkbox, then the name in the rest of the first column.
        if let Some(name_cell) = head.cell(NAME, rect) {
            if !plugin.primary && checkbox(ui, &p, name_cell, &plugin.name, plugin.enabled) {
                let request = self.checkbox_request(ctx.session.plugins().plugins(), i, !plugin.enabled);
                self.push(ctx, request);
            }
            let mut left = name_cell.left() + 24.0;
            if locked {
                let x = if plugin.primary { name_cell.left() + 9.0 } else { left + 7.0 };
                let icon = Rect::from_center_size(pos2(x, name_cell.center().y), vec2(14.0, 14.0));
                let tint = if plugin.primary { p.text3 } else { p.accent };
                crate::ui::icons::Icon::Lock.image().tint(tint).paint_at(ui, icon);
                if !plugin.primary {
                    left += 18.0;
                }
            }
            let missing = &self.derived.missing[i];
            let color = match () {
                () if !missing.is_empty() => p.danger,
                () if !plugin.enabled => p.text3,
                () => p.text,
            };
            cells.body(ui, Some(name_cell.with_min_x(left.min(name_cell.right()))), &plugin.name, color);
        }
        cells.small(ui, head.cell(ORIGIN, rect), &self.derived.origin[i], p.text2, false);
        let color = if plugin.header.light {
            p.ok
        } else if plugin.header.master {
            p.accent
        } else {
            p.text2
        };
        cells.small(ui, head.cell(FLAGS, rect), &self.derived.flags[i], color, false);
        cells.small(ui, head.cell(PRIORITY, rect), &i.to_string(), p.text2, true);
        let mono = egui::FontId::monospace(11.5);
        cells.text(ui, head.cell(INDEX, rect), &self.derived.index[i], mono, p.text, true);
        if let Some(conflict) = self.records.get(i) {
            let (label, color) = match conflict.rank() {
                1 => (t(k::mods::CONFLICT_WINS), p.ok),
                2 => (t(k::mods::CONFLICT_MIXED), p.warn),
                3 => (t(k::mods::CONFLICT_LOSES), p.danger),
                _ if conflict.error.is_some() => ("!", p.warn),
                _ => ("", p.text),
            };
            let cell = head.cell(CONFLICTS, rect);
            cells.small(ui, cell, label, color, false);
            if conflict.rank() != 0
                && let Some(cell) = cell
            {
                let button = ui
                    .interact(cell, response.id.with("record_details"), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(t(k::plugins::DETAILS));
                if button.clicked() {
                    self.records.open(i, ctx.session, ui.ctx());
                }
            }
        }
        // Not the cells' own tooltip (their cut texts): this one shows every cell in full.
        let response = if allow_hover {
            let missing = &self.derived.missing[i];
            response.on_hover_ui(egui_glass::frost::tooltip_contents(|ui| {
                if locked {
                    ui.label(t(if plugin.primary { k::plugins::PRIMARY_LOCKED } else { k::plugins::PRIORITY_LOCKED }));
                }
                if !missing.is_empty() {
                    ui.label(RichText::new(tf(k::plugins::MISSING_MASTERS, &[("masters", missing)])).color(p.danger));
                }
                if let Some(conflict) = self.records.get(i) {
                    if let Some(error) = &conflict.error {
                        ui.colored_label(p.warn, error);
                    }
                    for (peers, label, color) in [
                        (&conflict.earlier, k::plugins::RECORD_WINS, p.ok),
                        (&conflict.later, k::plugins::RECORD_LOSSES, p.danger),
                    ] {
                        if !peers.is_empty() {
                            ui.colored_label(color, format!("{} ({})", t(label), peers.len()));
                            for &j in peers.iter().take(12) {
                                ui.label(&ctx.session.plugins().plugins()[j].name);
                            }
                            if peers.len() > 12 {
                                ui.weak("…");
                            }
                        }
                    }
                }
                super::tooltip::show(
                    ui,
                    plugin,
                    &self.derived.origin[i],
                    missing,
                    ctx.session.plugin_companions(&plugin.name),
                );
            }))
        } else {
            response
        };

        if crate::ui::explorer_click(&response) {
            ctx.requests.push(Request::Reveal(plugin.path.clone()));
        } else if response.clicked() {
            let mods = ui.input(|i| i.modifiers);
            let plugins = ctx.session.plugins().plugins();
            self.select_row(key, shown.iter().map(|&j| plugins[j].key.clone()), mods.command || mods.ctrl, mods.shift);
            if ctx.follow_origin
                && self.selected.contains(key)
                && let Some(origin) = plugin.origin
            {
                ctx.requests.push(Request::Select(origin));
            }
        }
        response.context_menu(egui_glass::frost::menu_contents(|ui| self.menu(ui, ctx, key, i)));
        if !can_drag {
            return;
        }
        if response.drag_started() && !selected {
            self.selected.clear();
            self.anchor = Some(key.to_owned());
            self.selected.insert(key.to_owned());
        }
        response.dnd_set_drag_payload(i);
    }

    pub(super) fn drop_rows(&mut self, ui: &Ui, ctx: &mut PanelCtx<'_>, rows: &[usize]) {
        if let Some(at) = dropped_at(ui, rows) {
            let list = ctx.session.plugins().plugins();
            // move_to removes movable selections before counting insertion positions.
            let above = list[..at]
                .iter()
                .filter(|p| !ctx.session.plugins().is_locked(p) && self.selected.contains(&p.key))
                .count();
            let names = self.movable_names(ctx.session);
            self.push(ctx, Request::MovePlugins(names, at.saturating_sub(above)));
        }
    }

    /// MO2's plugin context menu: enable / disable, move, open the origin.
    fn menu(&mut self, ui: &mut Ui, ctx: &mut PanelCtx<'_>, key: &str, index: usize) {
        if !self.selected.contains(key) {
            self.selected.clear();
            self.anchor = Some(key.to_owned());
            self.selected.insert(key.to_owned());
        }
        // A copy of the shared reference: the closure below borrows `ctx` mutably.
        let session = ctx.session;
        let list = session.plugins();
        let origin = list.plugins()[index].origin;
        if self.records.get(index).is_some_and(|c| c.rank() != 0) {
            if ui.add(egui_glass::MenuItem::new(t(k::plugins::DETAILS))).clicked() {
                self.records.open(index, session, ui.ctx());
                ui.close();
            }
            ui.separator();
        }
        let (locked, movable): (Vec<_>, Vec<_>) = list
            .plugins()
            .iter()
            .filter(|p| !p.primary && self.selected.contains(&p.key))
            .partition(|p| list.is_locked(p));
        let names: Vec<_> = locked.iter().chain(&movable).map(|p| p.name.clone()).collect();
        let all: Vec<String> = list.plugins().iter().filter(|p| !p.primary).map(|p| p.name.clone()).collect();
        let mut push = |this: &mut Self, ui: &mut Ui, label: &str, request: Request| {
            if ui.add(egui_glass::MenuItem::new(label)).clicked() {
                this.push(ctx, request);
                ui.close();
            }
        };
        if names.is_empty() {
            ui.weak(t(k::plugins::PRIMARY_LOCKED));
        } else {
            push(self, ui, t(k::common::ENABLE_SELECTED), Request::SetPluginsEnabled(names.clone(), true));
            push(self, ui, t(k::common::DISABLE_SELECTED), Request::SetPluginsEnabled(names.clone(), false));
        }
        ui.separator();
        push(self, ui, t(k::plugins::ENABLE_ALL), Request::SetPluginsEnabled(all.clone(), true));
        push(self, ui, t(k::plugins::DISABLE_ALL), Request::SetPluginsEnabled(all, false));
        if !names.is_empty() {
            ui.separator();
        }
        if !locked.is_empty() {
            let unlock = locked.iter().map(|p| p.name.clone()).collect();
            push(self, ui, t(k::plugins::UNLOCK_PRIORITY), Request::SetPluginsLocked(unlock, false));
        }
        if !movable.is_empty() {
            let names: Vec<_> = movable.iter().map(|p| p.name.clone()).collect();
            push(self, ui, t(k::plugins::LOCK_PRIORITY), Request::SetPluginsLocked(names.clone(), true));
            ui.menu_button(
                t(k::common::SEND_TO),
                egui_glass::frost::menu_contents(|ui| {
                    push(self, ui, t(k::common::TOP), Request::MovePlugins(names.clone(), 0));
                    push(self, ui, t(k::common::BOTTOM), Request::MovePlugins(names.clone(), usize::MAX));
                    push(self, ui, t(k::mods::PRIORITY), Request::AskPluginPriority(names.clone()));
                }),
            );
        }
        ui.separator();
        let paths: Vec<_> =
            list.plugins().iter().filter(|p| self.selected.contains(&p.key)).map(|p| p.path.clone()).collect();
        super::super::list::copy_path_item(ui, &format!("{} ({})", t(k::tree::COPY_PATH), paths.len()), &paths);
        push(self, ui, &format!("{} ({})", t(k::tree::REVEAL), paths.len()), Request::RevealMany(paths));
        if let Some(origin) = origin
            && let Some(entry) = session.mods().get(origin)
        {
            push(self, ui, t(k::plugins::OPEN_ORIGIN), Request::OpenPath(session.mod_dir(&entry.dir_name())));
            push(self, ui, t(k::plugins::SELECT_ORIGIN), Request::Select(origin));
            push(self, ui, t(k::mod_info::OPEN_ORIGIN_INFO), Request::ModInfo(origin));
        } else {
            push(self, ui, t(k::plugins::OPEN_GAME_DATA), Request::OpenPath(session.instance.target_dir()));
        }
    }
}

/// The bar at the left of a plugin of the mods picked in the mod list. It tells such a row from a
/// selected one, and still shows where a conflict or the selection colors the row.
fn mod_bar(row: Rect) -> Rect {
    Rect::from_min_size(pos2(row.left() + 2.0, row.top() + 3.0), vec2(3.0, row.height() - 6.0))
}

fn checkbox(ui: &mut Ui, p: &Palette, cell: Rect, name: &str, enabled: bool) -> bool {
    // Keep the full hit area without advancing the cursor of the virtualized list.
    let center = pos2(cell.left() + 9.0, cell.center().y);
    let hit = Rect::from_center_size(center, vec2(18.0, 18.0));
    let response = ui.interact(hit, ui.make_persistent_id(("plugin_check", name)), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), enabled, name));
    let mark = Rect::from_center_size(center, egui::Vec2::splat(list_style::MARK));
    list_style::check(ui, p, mark, &response, response.id, enabled);
    response.clicked()
}

fn dropped_at(ui: &Ui, rows: &[usize]) -> Option<usize> {
    let rect = ui.max_rect().with_max_y(ui.clip_rect().bottom());
    if !egui::DragAndDrop::has_payload_of_type::<usize>(ui.ctx()) || !ui.rect_contains_pointer(rect) {
        return None;
    }
    let pos = ui.ctx().pointer_latest_pos()?;
    let (at, y) = drop_target(rows, pos.y - rect.top())?;
    if ui.input(|i| i.pointer.any_released()) {
        egui::DragAndDrop::take_payload::<usize>(ui.ctx())?;
        return Some(at);
    }
    let color = Palette::get(ui.ctx()).accent;
    ui.painter().hline(rect.x_range(), (rect.top() + y).min(rect.bottom() - 1.0), egui::Stroke::new(2.0, color));
    None
}

/// Load-order boundary and insertion line relative to the first rendered row.
fn drop_target(rows: &[usize], y: f32) -> Option<(usize, f32)> {
    let row = ((y / ROW) as usize).min(rows.len().checked_sub(1)?);
    let after = usize::from(y >= (row as f32 + 0.5) * ROW);
    Some((rows[row].saturating_add(after), row.saturating_add(after) as f32 * ROW))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkbox_click_does_not_reselect_the_row() {
        let ctx = egui::Context::default();
        let mut pos = egui::Pos2::ZERO;
        let mut clicked = false;
        for pressed in [None, Some(true), Some(false)] {
            let mut input = egui::RawInput::default();
            if let Some(pressed) = pressed {
                input.events.push(egui::Event::PointerMoved(pos));
                input.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
            ctx.run_ui(input, |ui| {
                let (rect, row) = ui.allocate_exact_size(vec2(200.0, ROW), Sense::click_and_drag());
                pos = pos2(rect.left() + 9.0, rect.center().y);
                let p = Palette::get(ui.ctx());
                assert_ne!(list_style::row_fill(&p, egui::Color32::TRANSPARENT, 0.0, 1.0), p.accent);
                clicked |= checkbox(ui, &p, rect, "A.esp", true);
                assert!(!row.clicked());
            })
            .drop_without_applying_deltas();
        }
        assert!(clicked);
    }

    /// Every plugin of the picked mods, and the list stays where it is.
    #[test]
    fn plugins_of_the_picked_mods_are_marked_without_a_jump() {
        use crate::plugin_api::Panel as _;
        use moon_core::{AppHome, GameRegistry, Instance, InstanceConfig, ModId, Session};

        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join("home")).unwrap();
        let config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
        let instance = Instance::create(&home, &GameRegistry::default(), "I", config).unwrap();
        // "Far" has the last plugins, which are out of view.
        let far = (0..60).map(|i| ("Far", format!("z{i:02}.esp")));
        let near = [("Two", "a.esp"), ("One", "b.esp"), ("Two", "c.esp")].map(|(m, f)| (m, f.to_owned()));
        for (name, file) in near.into_iter().chain(far) {
            let dir = instance.mods_dir().join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(file), "").unwrap();
        }
        let mut session = Session::open(instance, "Default").unwrap();
        let ids: Vec<ModId> = session.mods().entries().iter().map(|e| e.id).collect();
        session.edit(|list| list.set_enabled(&ids, true));
        let names: Vec<String> = ["a.esp", "b.esp", "c.esp"].map(String::from).into();
        session.edit_plugins(|list| list.move_to(&names, 0)).unwrap();

        let ctx = egui::Context::default();
        let mut panel = PluginsPanel::default();
        let mut lists = moon_grid::ListViews::new();
        // The marked rows, and the first plugin drawn.
        let mut frame = |picked: &[&str]| {
            let selection: Vec<ModId> = picked.iter().map(|name| session.mods().find(name).unwrap().id).collect();
            let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 300.0)));
            let out = ctx.run_ui(egui::RawInput { screen_rect, ..Default::default() }, |ui| {
                let mut ctx = PanelCtx {
                    follow_origin: false,
                    plugin_records: false,
                    session: &session,
                    selection: &selection,
                    overwrite: false,
                    editor_vim: false,
                    generation: 0,
                    requests: &mut Vec::new(),
                    lists: &mut lists,
                    sorting_plugins: false,
                    transfers: &[],
                    downloads_finished: 0,
                };
                panel.ui(ui, &mut ctx);
            });
            let (mut bars, mut plugins) = (Vec::new(), Vec::new());
            for shape in &out.shapes {
                match &shape.shape {
                    egui::Shape::Rect(r)
                        if r.rect.size() == mod_bar(Rect::from_min_size(pos2(0.0, 0.0), vec2(9.0, ROW))).size() =>
                    {
                        bars.push(r.rect.center().y);
                    }
                    egui::Shape::Text(text) if text.galley.text().ends_with(".esp") => {
                        plugins.push((text.visual_bounding_rect().center().y, text.galley.text().to_owned()));
                    }
                    _ => {}
                }
            }
            out.drop_without_applying_deltas();
            let first = plugins[0].1.clone();
            plugins.retain(|(y, _)| bars.iter().any(|bar| (bar - y).abs() < ROW / 2.0));
            (plugins.into_iter().map(|(_, name)| name).collect::<Vec<_>>(), first)
        };
        let expected = |names: &[&str]| (names.iter().map(|n| (*n).to_owned()).collect(), "a.esp".to_owned());
        assert_eq!(frame(&[]), expected(&[]));
        assert_eq!(frame(&["Two"]), expected(&["a.esp", "c.esp"]));
        assert_eq!(frame(&["One", "Two"]), expected(&["a.esp", "b.esp", "c.esp"]));
        for _ in 0..5 {
            assert_eq!(frame(&["Far"]).1, "a.esp", "no jump");
        }
    }

    #[test]
    fn checkbox_sets_the_selection_to_one_state_or_only_the_unselected_row() {
        let plugin = |name: &str, enabled, primary| moon_core::plugins::Plugin {
            file: moon_core::plugins::PluginFile::new(name, None, Default::default(), Default::default()).into(),
            enabled,
            primary,
        };
        let plugins = [
            plugin("Base.esm", true, true),
            plugin("A.esp", true, false),
            plugin("B.esp", false, false),
            plugin("C.esp", false, false),
        ];
        let panel =
            PluginsPanel { selected: plugins[..3].iter().map(|p| p.key.clone()).collect(), ..Default::default() };
        for (index, enabled) in [(1, false), (2, true)] {
            assert_eq!(
                panel.checkbox_request(&plugins, index, enabled),
                Request::SetPluginsEnabled(vec!["A.esp".into(), "B.esp".into()], enabled)
            );
        }
        assert_eq!(panel.checkbox_request(&plugins, 3, true), Request::SetPluginsEnabled(vec!["C.esp".into()], true));
    }

    #[test]
    #[expect(clippy::disallowed_methods, reason = "a fixed offset in each frame, no jump")]
    fn drop_in_last_two_slots_after_scrolling() {
        use egui::{Event, PointerButton, RawInput};
        let ctx = egui::Context::default();
        let rows: Vec<_> = (0..100).collect();
        let frame = |events| {
            let mut dropped = None;
            ctx.run_ui(RawInput { events, ..Default::default() }, |ui| {
                ui.spacing_mut().interact_size.y = 24.0;
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::ScrollArea::vertical().max_height(20.0 * ROW).vertical_scroll_offset(80.0 * ROW).show_rows(
                    ui,
                    ROW,
                    100,
                    |ui, range| {
                        assert_eq!(range.end, 100);
                        for i in range.clone() {
                            let (rect, response) =
                                ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click_and_drag());
                            response.dnd_set_drag_payload(i);
                            checkbox(ui, &Palette::get(ui.ctx()), rect, &i.to_string(), false);
                            if i == 99 {
                                assert_eq!(rect.bottom(), ui.clip_rect().bottom());
                            }
                        }
                        dropped = dropped_at(ui, &rows[range]);
                    },
                );
            })
            .drop_without_applying_deltas();
            dropped
        };
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(vec![]);
        for (y, expected) in [(19.25, 99), (19.75, 100)] {
            let from = pos2(100.0, ROW * 2.5);
            let to = pos2(100.0, ROW * y);
            frame(vec![Event::PointerMoved(from), button(from, true)]);
            frame(vec![Event::PointerMoved(to)]);
            assert_eq!(frame(vec![button(to, false)]), Some(expected));
        }
    }

    #[test]
    fn drop_before_or_after_last_row_and_in_empty_space() {
        let rows = [7, 10];
        assert_eq!(drop_target(&rows, ROW * 0.75), Some((8, ROW)));
        assert_eq!(drop_target(&rows, ROW * 1.25), Some((10, ROW)));
        assert_eq!(drop_target(&rows, ROW * 1.75), Some((11, ROW * 2.0)));
        assert_eq!(drop_target(&rows, ROW * 4.0), Some((11, ROW * 2.0)));
        assert_eq!(drop_target(&[], 0.0), None);
    }
}
