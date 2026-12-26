//! The tool bar below the menu: MO2's row of large icon buttons, in MO2's order. Instance
//! work (adding games, Steam, MO2 import and export) lives in the instance manager, as in MO2.

use egui::{Align, Layout, Popup, Response, RichText, Ui, vec2};
use egui_glass::{Button, Palette};
use moon_core::instance::{Executable, config::ToolbarSide};
use moon_i18n::{k, t};

use crate::{
    app::{Action, App, ModTool},
    ui::{
        dialogs::Dialog,
        icons::{Icon, TOOL},
    },
};

const TOOLS: &[(Icon, moon_i18n::Key)] = &[
    (Icon::Instance, k::toolbar::INSTANCE_MANAGER),
    (Icon::Install, k::toolbar::INSTALL_MOD),
    (Icon::Nexus, k::menu::file::VISIT_NEXUS),
    (Icon::Profiles, k::toolbar::PROFILES),
    (Icon::Refresh, k::toolbar::REFRESH_MODS),
    (Icon::Executables, k::executables::EXECUTABLES),
    (Icon::Tools, k::menu::tools::TOOL_PLUGINS),
    (Icon::Settings, k::settings::SETTINGS),
];

#[derive(Clone)]
struct ToolbarDrag(String);

impl App {
    pub(super) fn toolbar(&mut self, ui: &mut Ui) {
        let p = Palette::get(&self.ctx);
        let edit_id = ui.unique_id().with("toolbar_edit");
        let mut editing = ui.data(|d| d.get_temp::<bool>(edit_id).unwrap_or(false));
        let mut order = self.settings.toolbar_order.clone();
        order.retain(|id| TOOLS.iter().any(|(icon, _)| icon.name() == id));
        for (icon, _) in TOOLS {
            if !order.iter().any(|id| id == icon.name()) {
                order.push(icon.name().into());
            }
        }
        let mut hidden = self.settings.toolbar_hidden.clone();
        let nexus = self.session.as_ref().map(|s| s.instance.game.nexus_domain.clone()).unwrap_or_default();
        ui.spacing_mut().item_spacing.x = 6.0;
        // The buttons as they are now: editing changes `order` on the way.
        let tools: Vec<_> =
            order.iter().filter_map(|id| TOOLS.iter().copied().find(|(icon, _)| icon.name() == id)).collect();
        for (icon, key) in tools {
            let id = icon.name();
            if hidden.iter().any(|h| h == id)
                || (self.session.is_none() && !matches!(icon, Icon::Instance | Icon::Settings))
                || (icon == Icon::Nexus && nexus.is_empty())
            {
                continue;
            }
            let mut button = Button::image(icon.image(), TOOL).min_size(vec2(40.0, 34.0));
            if editing {
                button = button.sense(egui::Sense::click_and_drag());
            }
            let response = ui.add(button).on_hover_text(t(key));
            if editing {
                response.dnd_set_drag_payload(ToolbarDrag(id.to_owned()));
                if let Some(payload) = response.dnd_release_payload::<ToolbarDrag>()
                    && payload.0 != id
                {
                    let after =
                        ui.input(|i| i.pointer.interact_pos()).is_some_and(|pos| pos.x > response.rect.center().x);
                    order.retain(|x| x != &payload.0);
                    if let Some(index) = order.iter().position(|x| x == id) {
                        order.insert(index.saturating_add(usize::from(after)), payload.0.clone());
                    }
                }
                if response.dnd_hover_payload::<ToolbarDrag>().is_some() {
                    let x =
                        if ui.input(|i| i.pointer.interact_pos()).is_some_and(|pos| pos.x > response.rect.center().x) {
                            response.rect.right()
                        } else {
                            response.rect.left()
                        };
                    ui.painter().vline(x, response.rect.y_range(), egui::Stroke::new(2.0, p.accent));
                }
            } else if icon == Icon::Tools {
                click_menu(&response).show(egui_glass::frost::menu_contents(|ui| self.tool_plugins_menu(ui)));
            } else if response.clicked() {
                match icon {
                    Icon::Instance => self.actions.push(Action::InstanceManager),
                    Icon::Install => {
                        if let Some(session) = &self.session
                            && let Some(file) = crate::ui::mod_menu::pick_archive_in(&session.instance.downloads_dir())
                        {
                            self.actions.push(Action::ModTool(ModTool::Install(file)));
                        }
                    }
                    Icon::Nexus => {
                        let _ = open::that_detached(format!("https://www.nexusmods.com/{nexus}"));
                    }
                    Icon::Profiles => self.dialog = Some(Dialog::Profiles { selected: None, options: None }),
                    Icon::Refresh => self.actions.push(Action::Rescan),
                    Icon::Executables => self.actions.push(Action::EditExecutables(self.run_index)),
                    Icon::Settings => self.actions.push(Action::OpenSettings(self.settings_tab)),
                    _ => {}
                }
            }
            response.context_menu(egui_glass::frost::menu_contents(|ui| {
                if ui.add(egui_glass::MenuItem::new(t(k::toolbar::HIDE_BUTTON))).clicked() {
                    hidden.push(id.to_owned());
                    ui.close();
                }
                toolbar_menu(ui, &mut editing, &mut order, &mut hidden);
            }));
        }
        // A recovery target only when all available tools are hidden.
        if !order.iter().any(|id| {
            !hidden.contains(id)
                && TOOLS.iter().any(|(icon, _)| {
                    icon.name() == id
                        && (self.session.is_some() || matches!(icon, Icon::Instance | Icon::Settings))
                        && (*icon != Icon::Nexus || !nexus.is_empty())
                })
        }) {
            let recovery = ui.add(crate::ui::icons::small(Icon::Menu)).on_hover_text(t(k::toolbar::CUSTOMIZE));
            click_menu(&recovery)
                .show(egui_glass::frost::menu_contents(|ui| toolbar_menu(ui, &mut editing, &mut order, &mut hidden)));
            recovery.context_menu(egui_glass::frost::menu_contents(|ui| {
                toolbar_menu(ui, &mut editing, &mut order, &mut hidden);
            }));
        }
        // Match the resizable run pane, leaving room for tools and right-aligned pins.
        if let Some(session) = &self.session {
            let pins = session.instance.config.executables.iter().filter(|e| e.toolbar);
            if pins.clone().any(|e| e.toolbar_side == ToolbarSide::Left) {
                let window = ui.ctx().content_rect().width();
                let pane = self.settings.side_width.unwrap_or(window * 0.38).min(window * 0.6);
                let free = ui.available_width();
                let reserved = pins.count() as f32 * (40.0 + ui.spacing().item_spacing.x);
                // Toolbar margins are 12 on each side, the pane has a 10 point inset.
                ui.add_space((free - pane + 22.0).min(free - reserved).max(0.0));
                self.pinned_programs(ui, ToolbarSide::Left);
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            self.pinned_programs(ui, ToolbarSide::Right);
            if self.jobs.is_busy() {
                ui.label(RichText::new(t(k::toolbar::RUNNING)).size(11.5).color(p.text2));
            }
            let (_, blank) = ui.allocate_exact_size(vec2(ui.available_width().max(0.0), 34.0), egui::Sense::click());
            blank.context_menu(egui_glass::frost::menu_contents(|ui| {
                toolbar_menu(ui, &mut editing, &mut order, &mut hidden);
            }));
        });
        ui.data_mut(|d| d.insert_temp(edit_id, editing));
        if self.settings.toolbar_order != order || self.settings.toolbar_hidden != hidden {
            self.settings.toolbar_order = order;
            self.settings.toolbar_hidden = hidden;
            if let Err(e) = self.settings.save(&self.home) {
                self.error(e);
            }
        }
    }

    /// Programs pinned to the tool bar (MO2's executable shortcuts): their icon, one click runs.
    fn pinned_programs(&mut self, ui: &mut Ui, side: ToolbarSide) {
        let Some(session) = &self.session else { return };
        let exes = &session.instance.config.executables;
        for offset in 0..exes.len() {
            let i =
                if side == ToolbarSide::Right { exes.len().saturating_sub(1).saturating_sub(offset) } else { offset };
            let exe = &exes[i];
            if !exe.toolbar || exe.toolbar_side != side {
                continue;
            }
            let texture = self
                .exe_icons
                .of_program(&self.ctx, self.rows.generation(), &exe.binary, |t| session.program_icon_file(t));
            let image = crate::ui::exe_icons::image(texture.as_ref(), 22.0).unwrap_or_else(|| Icon::Program.image());
            let button = Button::image(image, TOOL);
            let busy = self.jobs.is_busy();
            let response = ui.add_enabled(!busy, button.min_size(vec2(40.0, 34.0))).on_hover_text(&exe.title);
            if response.clicked() {
                self.actions.push(Action::Run(i));
            }
            response.context_menu(egui_glass::frost::menu_contents(|ui| {
                pin_menu(ui, exe, i, &mut self.actions);
            }));
        }
    }
}

/// The menu of a left click, for a button that has a context menu too.
///
/// egui gives both the same id: a right click would open the two of them, and a left click none,
/// as the context menu closes on it.
fn click_menu(button: &Response) -> Popup<'_> {
    Popup::menu(button).id(button.id.with("click_menu"))
}

pub(super) fn pin_menu(ui: &mut Ui, exe: &Executable, index: usize, actions: &mut Vec<Action>) {
    for (side, label) in
        [(ToolbarSide::Left, k::executables::TOOLBAR_LEFT), (ToolbarSide::Right, k::executables::TOOLBAR_RIGHT)]
    {
        if (!exe.toolbar || exe.toolbar_side != side)
            && egui_glass::widgets::menu_item(ui, egui_glass::MenuItem::new(t(label)))
        {
            actions.push(Action::PinExecutable(index, Some(side)));
        }
    }
    if exe.toolbar && egui_glass::widgets::menu_item(ui, egui_glass::MenuItem::new(t(k::common::REMOVE_FROM_TOOL_BAR)))
    {
        actions.push(Action::PinExecutable(index, None));
    }
}

fn toolbar_menu(ui: &mut Ui, editing: &mut bool, order: &mut Vec<String>, hidden: &mut Vec<String>) {
    ui.checkbox(editing, t(k::toolbar::EDIT_ORDER));
    ui.menu_button(t(k::toolbar::VISIBLE_BUTTONS), |ui| {
        egui_glass::frost::menu(ui, |ui| {
            for (icon, key) in TOOLS {
                let mut visible = !hidden.iter().any(|id| id == icon.name());
                if ui.checkbox(&mut visible, t(*key)).changed() {
                    if visible {
                        hidden.retain(|id| id != icon.name());
                    } else {
                        hidden.push(icon.name().into());
                    }
                }
            }
        });
    });
    if ui.add(egui_glass::MenuItem::new(t(k::toolbar::RESET_LAYOUT))).clicked() {
        *order = TOOLS.iter().map(|(icon, _)| icon.name().into()).collect();
        hidden.clear();
        *editing = false;
        ui.close();
    }
}

#[cfg(test)]
mod tests {
    use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, pos2};

    use super::*;

    /// Whether the (left, right) menu of a button at the top left shows after a click on it.
    fn menus_after(button: PointerButton) -> (bool, bool) {
        const AT: Pos2 = pos2(20.0, 20.0);
        let press = |pressed| Event::PointerButton { pos: AT, button, pressed, modifiers: Modifiers::NONE };

        let ctx = Context::default();
        let mut shown = (false, false);
        // The last frame shows what the click before it opened.
        for events in [vec![Event::PointerMoved(AT)], vec![press(true)], vec![press(false)], vec![]] {
            shown = (false, false);
            let input = RawInput { events, ..RawInput::default() };
            let mut output = ctx.run_ui(input, |ui| {
                let response = ui.add(egui::Button::new("tools").min_size(vec2(80.0, 40.0)));
                click_menu(&response).show(|_| shown.0 = true);
                response.context_menu(|_| shown.1 = true);
            });
            // Nothing is painted here; egui panics on textures dropped without this.
            output.textures_delta.clear();
        }
        shown
    }

    #[test]
    fn each_mouse_button_opens_its_own_menu() {
        assert_eq!(menus_after(PointerButton::Primary), (true, false));
        assert_eq!(menus_after(PointerButton::Secondary), (false, true));
    }
}
