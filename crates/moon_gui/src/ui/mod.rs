//! Drawing, laid out like MO2: title bar, menu bar, tool bar; the mod pane (profile, mod list,
//! filter) on the left, the run pane with tabs on the right; a status bar. Without an open
//! instance the mod pane shows the welcome screen instead, and placeholders while one opens.

pub(crate) mod backups;
pub(crate) mod dialogs;
pub(crate) mod drag_scroll;
pub(crate) mod exe_icons;
pub(crate) mod executables;
pub(crate) mod fomod;
pub(crate) mod game_form;
mod gamebanana;
pub(crate) mod grid;
pub(crate) mod icons;
pub(crate) mod stripes;
mod switch;
pub(crate) use switch::Switch;
pub(crate) mod install_dialog;
pub(crate) mod instance_manager;
pub(crate) mod keymap;
pub(crate) mod list_style;
mod loading;
pub(crate) mod log_window;
pub(crate) mod lua_ask;
pub(crate) mod lua_permissions;
mod lua_settings;
mod menu;
mod menu_settings;
pub(crate) mod mod_info;
mod mod_menu;
mod mod_pane;
pub(crate) mod mod_updates;
pub(crate) mod new_game;
mod nexus_tab;
mod overwrite_row;
pub(crate) mod paths_form;
mod pick_mod;
pub(crate) mod place_ask;
pub(crate) mod preview;
mod problems;
mod profiles_dialog;
pub(crate) mod reloaded_settings;
pub(crate) mod remove_dialog;
pub(crate) mod row_scroll;
pub(crate) mod search;
mod settings_data;
pub(crate) mod settings_window;
mod side;
mod status;
pub(crate) mod task_line;
pub(crate) mod theme_editor;
pub(crate) mod theme_list;
mod title_bar;
mod tool_window;
mod toolbar;
mod welcome;

use egui::{Margin, Ui};
use egui_glass::Palette;

use crate::app::App;

impl App {
    pub(crate) fn draw(&mut self, ui: &mut Ui, background: Option<(&egui::TextureHandle, f32)>) {
        self.refresh_problems();
        self.title_bar(ui);
        self.status_bar(ui);
        self.problems_panel(ui);

        let opening = self.session.is_none().then(|| self.opening.clone()).flatten();
        if self.session.is_some() {
            self.side_panel(ui);
        } else if opening.is_some() {
            self.side_skeleton(ui);
        }

        let p = Palette::get(&self.ctx);
        egui::CentralPanel::no_frame().show(ui, |ui| {
            egui::Frame::NONE.inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
                if self.session.is_some() {
                    self.mod_pane(ui);
                } else if let Some(name) = &opening {
                    self.mod_pane_skeleton(ui, name);
                } else {
                    self.welcome(ui, &p);
                }
            });
        });
        self.instance_manager_window();
        self.new_game_window();
        self.settings_window();
        self.executables_window();
        self.mod_info_window();
        self.overwrite_info_window();
        let vim = self.settings.editor_vim;
        if let Some(preview) = &mut self.preview
            && !preview.show(&self.ctx, &mut self.settings.editor_vim)
        {
            self.preview = None;
        }
        if self.settings.editor_vim != vim {
            self.actions.push(crate::app::Action::SaveSettings);
        }
        self.reloaded_settings_window();
        self.mod_updates_window();
        self.dialog_window();
        self.fomod_window();
        self.place_ask_window();
        self.lua_ask_window();
        self.lua_mod_action_window();
        self.lua_permission_window();
        self.theme_editor_window(background);
        self.tool_window();
        self.gamebanana_window();
        self.log_window(background);
    }

    fn grid(&mut self, ui: &mut Ui) {
        self.restore_mod_scroll();
        let Some(session) = &self.session else { return };
        let mod_actions = self.lua_mod_actions(&session.instance.game.id);
        grid::Grid {
            session,
            registry: &self.registry,
            view: &mut self.settings.view,
            selection: &mut self.selection,
            drag: &mut self.drag,
            cache: &mut self.rows,
            actions: &mut self.actions,
            mod_actions: &mod_actions,
            overwrite_picked: self.overwrite_selected,
            vim_navigation: self.settings.vim_navigation,
            double_click: self.settings.mod_double_click,
            alt_click: self.settings.mod_alt_click,
            keyboard_blocked: self.dialog.is_some()
                || self.fomod.is_some()
                || self.place_ask.is_some()
                || self.show_settings
                || self.instance_manager.is_some()
                || self.new_game.is_some()
                || self.reloaded_settings.is_some()
                || self.mod_info.is_some()
                || self.overwrite_info.is_some()
                || self.executables.is_some()
                || self.theme_editor.is_some()
                || self.tool.is_some()
                || self.lua.as_ref().is_some_and(|lua| {
                    !lua.asks.is_empty() || !lua.permission_asks.is_empty() || lua.mod_action.is_some()
                }),
        }
        .show(ui);
        self.track_mod_scroll();
    }
}

/// Use Alt alone to preserve selection shortcuts.
pub(crate) fn explorer_click(response: &egui::Response) -> bool {
    response.clicked() && response.ctx.input(|i| i.modifiers.matches_exact(egui::Modifiers::ALT))
}

/// Enter or Ctrl+Enter this frame: OK of a dialog whose fields are single lines. Read from
/// the input, not from a text field losing focus: that shows a frame late, when the key is
/// no longer down, and a field that keeps its focus never loses it.
pub(crate) fn submitted(ui: &Ui) -> bool {
    ui.input(|i| {
        i.key_pressed(egui::Key::Enter)
            && (i.modifiers.is_none() || i.modifiers.matches_exact(egui::Modifiers::COMMAND))
    })
}
