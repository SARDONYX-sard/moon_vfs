//! The right pane, as in MO2: the program to start and the Run button on top, then tabs
//! contributed by plugins (the built-in ones included).

use crate::plugin_api::PanelCtx;
use egui::{Margin, RichText, ScrollArea, vec2};
use egui_glass::{Button, widgets};
use moon_i18n::{k, t, tf};

use crate::{
    app::{Action, App, shortcut::Place},
    ui::icons::Icon,
};

impl App {
    pub(super) fn side_panel(&mut self, ui: &mut egui::Ui) {
        // Picking a mod leaves the overwrite row.
        self.overwrite_selected &= self.selection.is_empty();
        let Some(session) = &self.session else { return };
        let transfers = self.transfers();
        let mut width = self.settings.side_width;
        let released = resizable(ui, &mut width, |ui| {
            let rect = ui.available_rect_before_wrap().intersect(ui.clip_rect());
            egui_glass::frost::paint_surface(ui.painter(), rect, egui::CornerRadius::same(8));

            // --- program + Run ------------------------------------------------------------
            let exes = &session.instance.config.executables;
            ui.horizontal(|ui| {
                // Hidden programs are skipped; the index stays the one in the full list.
                let visible: Vec<usize> = (0..exes.len()).filter(|&i| !exes[i].hidden).collect();
                let mut index = if visible.contains(&self.run_index) {
                    self.run_index
                } else {
                    visible.first().copied().unwrap_or(0)
                };
                let ctx = &self.ctx;
                let generation = self.rows.generation();
                let icon = |icons: &mut crate::ui::exe_icons::ExeIcons, i: usize| {
                    icons.of_program(ctx, generation, &exes[i].binary, |t| session.program_icon_file(t))
                };
                let current = visible.contains(&index).then(|| icon(&mut self.exe_icons, index)).flatten();
                let image =
                    crate::ui::exe_icons::image(current.as_ref(), 20.0).unwrap_or_else(|| Icon::Program.image());
                let title = exes.get(index).filter(|e| !e.hidden).map_or(t(k::run::NO_PROGRAM), |e| e.title.as_str());
                // A button and a popup list rather than a combo box: icons per entry, a
                // bounded height, and the same menu style as everywhere else.
                // Run and the shortcut button take about 150 points; the picker gets the
                // rest, so the row never needs more than the pane's width.
                let width = (ui.available_width() - 150.0).max(60.0);
                let picker = Button::new(RichText::new(format!("{title}  ▾")).strong())
                    .icon(image, vec2(20.0, 20.0))
                    .min_size(vec2(width, 30.0));
                let response = ui.add(picker).on_hover_text(t(k::run::PROGRAM_TO_RUN_RIGHT_CLICK_ONE_TO_PIN_IT));
                egui::Popup::menu(&response).width(width).show(egui_glass::frost::menu_contents(|ui| {
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        for &i in &visible {
                            let exe = &exes[i];
                            let texture = icon(&mut self.exe_icons, i);
                            let image = crate::ui::exe_icons::image(texture.as_ref(), 16.0)
                                .unwrap_or_else(|| Icon::Program.image());
                            let mut item = egui_glass::MenuItem::new(&exe.title).icon(image);
                            if i == index {
                                item = item.trailing("✔");
                            }
                            let row = ui.add(item);
                            if row.clicked() {
                                index = i;
                                self.actions.push(Action::SelectProgram(i));
                                ui.close();
                            }
                            row.context_menu(egui_glass::frost::menu_contents(|ui| {
                                super::toolbar::pin_menu(ui, exe, i, &mut self.actions);
                            }));
                        }
                    });
                    ui.separator();
                    let edit = egui_glass::MenuItem::new(t(k::run::EDIT_EXECUTABLES)).icon(Icon::Executables.image());
                    if egui_glass::widgets::menu_item(ui, edit) {
                        self.actions.push(Action::EditExecutables(index));
                    }
                }));
                self.run_index = index;
                if let Some((title, launched)) = &self.running {
                    // Running: MO2's lock window as a button: what runs, and Stop.
                    ui.add(egui::Spinner::new().size(16.0));
                    if launched.cleaning() {
                        ui.label(t(k::run::CLEANING));
                    } else {
                        let stop = Button::new(RichText::new(t(k::run::STOP)).size(15.0)).danger();
                        if ui
                            .add(stop)
                            .on_hover_text(format!("{title} is running: end it and what it started"))
                            .clicked()
                        {
                            launched.kill();
                        }
                    }
                } else {
                    let can_run = !visible.is_empty() && !self.jobs.is_busy();
                    let run = Button::new(RichText::new(t(k::run::RUN)).size(15.0))
                        .icon(Icon::Run.image(), vec2(18.0, 18.0))
                        .primary();
                    if ui.add_enabled(can_run, run).clicked() {
                        self.actions.push(Action::Run(index));
                    }
                }
                // MO2's shortcut button: tool bar, desktop, Start menu.
                if let Some(exe) = exes.get(index).filter(|_| !visible.is_empty()) {
                    crate::ui::icons::menu(ui, Icon::Link, t(k::run::SHORTCUT), |ui| {
                        super::toolbar::pin_menu(ui, exe, index, &mut self.actions);
                        for place in [Place::Desktop, Place::StartMenu] {
                            let item =
                                egui_glass::MenuItem::new(tf(k::run::CREATE_SHORTCUT, &[("place", place.label())]));
                            if egui_glass::widgets::menu_item(ui, item) {
                                self.actions.push(Action::Shortcut(index, place));
                            }
                        }
                    });
                }
            });
            ui.add_space(10.0);

            // --- tabs ---------------------------------------------------------------------
            let panels = self.registry.panels_mut();
            if panels.is_empty() {
                return;
            }
            // Only the tabs for this game; the saved tab id survives games without it.
            let applies: Vec<usize> = (0..panels.len()).filter(|&i| panels[i].applies(session)).collect();
            // Tabs the user hid stay off the bar; the last one cannot be hidden.
            let hidden = &self.settings.hidden_tabs;
            let mut shown: Vec<usize> =
                applies.iter().copied().filter(|&i| !hidden.iter().any(|h| h == panels[i].id())).collect();
            if shown.is_empty() {
                shown.extend(applies.first());
            }
            let Some(&first) = shown.first() else { return };
            let titles: Vec<&str> = shown.iter().map(|&i| panels[i].title()).collect();
            let current = shown.iter().position(|&i| panels[i].id() == self.settings.side_tab).unwrap_or(0);
            let mut at = current;
            // Segments are as wide as the widest title: with many tabs (plugins add
            // them) the bar scrolls rather than pushing the pane wider than the user set.
            ui.scope(|ui| {
                // A thin solid bar under the tabs, only when they overflow: a floating
                // one would cover them, and a hidden one leaves no hint there is more.
                let mut bar = egui::style::ScrollStyle::solid();
                bar.bar_width = 4.0;
                bar.bar_inner_margin = 2.0;
                bar.bar_outer_margin = 0.0;
                ui.spacing_mut().scroll = bar;
                let bar = ScrollArea::horizontal()
                    .id_salt("side_tabs")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                    .show(ui, |ui| widgets::segmented(ui, "side_tab", &mut at, &titles, true));
                // Right-click: show or hide each tab (some never use Plugins or Archives).
                bar.inner.context_menu(egui_glass::frost::menu_contents(|ui| {
                    for &i in &applies {
                        let id = panels[i].id();
                        let visible = !self.settings.hidden_tabs.iter().any(|h| h == id);
                        let item =
                            egui_glass::MenuItem::new(panels[i].title()).trailing(if visible { "✔" } else { "" });
                        if ui.add(item).clicked() {
                            if visible {
                                self.settings.hidden_tabs.push(id.to_owned());
                            } else {
                                self.settings.hidden_tabs.retain(|h| h != id);
                            }
                            self.actions.push(Action::SaveSettings);
                        }
                    }
                }));
            });
            if at != current {
                panels[shown[at]].id().clone_into(&mut self.settings.side_tab);
                self.actions.push(Action::SaveSettings);
            }
            let tab = shown.get(at).copied().unwrap_or(first);
            ui.add_space(6.0);
            let id = panels[tab].id();
            let plugins_tab = id == "plugins";
            let follow_origin = if plugins_tab {
                self.settings.plugins_follow_origin.unwrap_or(self.settings.follow_origin)
            } else {
                self.settings.follow_origin
            };
            let mut plugin_settings_changed = false;
            let mut requests = Vec::new();
            // Small map; compared after the panel to save a changed layout.
            let lists_before = self.settings.lists.clone();
            // A panel wider than the pane scrolls sideways; letting it widen the pane
            // undid every resize the user made.
            // Not scrolled by dragging: a drag in a list header resizes or moves a column.
            let sources = egui::scroll_area::ScrollSource::SCROLL_BAR | egui::scroll_area::ScrollSource::MOUSE_WHEEL;
            let area = ScrollArea::horizontal().id_salt(("side_body", tab)).auto_shrink(false).scroll_source(sources);
            area.show(ui, |ui| {
                let mut ctx = PanelCtx {
                    follow_origin,
                    plugin_records: self.settings.plugin_records,
                    session,
                    selection: self.selection.ids(),
                    overwrite: self.overwrite_selected,
                    editor_vim: self.settings.editor_vim,
                    generation: self.rows.generation(),
                    requests: &mut requests,
                    lists: &mut self.settings.lists,
                    sorting_plugins: self.sorting,
                    transfers: &transfers,
                    downloads_finished: self.downloads.finished,
                };
                // A hair narrower than the view: content exactly as wide as the view
                // still showed the bar (fractional widths round up).
                ui.set_max_width((ui.available_width() - 1.0).floor());
                panels[tab].ui(ui, &mut ctx);
                if plugins_tab {
                    if ctx.follow_origin != follow_origin {
                        self.settings.plugins_follow_origin = Some(ctx.follow_origin);
                        plugin_settings_changed = true;
                    }
                    if ctx.plugin_records != self.settings.plugin_records {
                        self.settings.plugin_records = ctx.plugin_records;
                        plugin_settings_changed = true;
                    }
                }
            });
            self.pending_requests.extend(requests);
            if plugin_settings_changed || self.settings.lists != lists_before {
                self.actions.push(Action::SaveSettings);
            }
        });
        self.settings.side_width = width;
        if released {
            self.actions.push(Action::SaveSettings);
        }
    }
}

/// The right pane, `width` points wide (`None`: a share of the window). Returns whether the user
/// just finished resizing it.
///
/// Only a drag changes `width`. egui's own memory of the panel is not used: it lives for one
/// session, and it keeps the size a narrow window squeezed the pane to (the first frames of a
/// start come before the window has its size), which would then replace the user's width.
fn resizable(ui: &mut egui::Ui, width: &mut Option<f32>, add: impl FnOnce(&mut egui::Ui)) -> bool {
    let available = ui.available_width();
    let panel = egui::Panel::right("side");
    let id = ui.scope_id().with("side");
    ui.data_mut(|d| d.remove::<egui::containers::panel::PanelState>(id));
    let handle = ui.ctx().read_response(id.with("__resize"));
    let shown = panel
        .resizable(true)
        .default_size(width.unwrap_or(available * 0.38))
        .size_range(260.0..=(available * 0.6).max(260.0))
        .frame(egui::Frame::NONE.inner_margin(Margin::symmetric(10, 8)))
        .show(ui, add);
    let released = handle.as_ref().is_some_and(|h| h.drag_stopped());
    if released || handle.is_some_and(|h| h.dragged()) {
        *width = Some(shown.response.rect.width());
    }
    released
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, RawInput, Rect, pos2};

    #[test]
    fn only_a_drag_changes_the_stored_width() {
        let ctx = egui::Context::default();
        let mut saved = Some(500.0);
        let drawn = std::cell::Cell::new(0.0);
        let frame = |window: f32, saved: &mut Option<f32>, events| {
            let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(window, 400.0));
            let mut released = false;
            ctx.run_ui(RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                released = resizable(ui, saved, |ui| {
                    drawn.set(ui.max_rect().width() + 20.0);
                    ui.take_available_space();
                });
            })
            .drop_without_applying_deltas();
            released
        };
        // The window starts small, then gets its real size.
        frame(600.0, &mut saved, vec![]);
        assert!(drawn.get() < 400.0, "squeezed to {}", drawn.get());
        frame(1200.0, &mut saved, vec![]);
        frame(1200.0, &mut saved, vec![]);
        assert_eq!(saved, Some(500.0));
        assert!((drawn.get() - 500.0).abs() < 2.0, "drawn {}", drawn.get());

        let button = |x, pressed| Event::PointerButton {
            pos: pos2(x, 200.0),
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        frame(1200.0, &mut saved, vec![Event::PointerMoved(pos2(700.0, 200.0))]);
        frame(1200.0, &mut saved, vec![button(700.0, true)]);
        frame(1200.0, &mut saved, vec![Event::PointerMoved(pos2(800.0, 200.0))]);
        assert!(frame(1200.0, &mut saved, vec![button(800.0, false)]), "a finished drag is reported");
        assert!((saved.unwrap() - 400.0).abs() < 2.0, "saved {saved:?}");
        assert!(!frame(1200.0, &mut saved, vec![]));
        assert!((drawn.get() - 400.0).abs() < 2.0, "keeps the dragged width");
    }
}
