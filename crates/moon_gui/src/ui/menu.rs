//! The menu bar, laid out like MO2's (File, View, Tools, Run, Help), so MO2 users find every
//! command where they expect it. Entries push an [`Action`] or open a window.

use egui::{Key, Ui};
use egui_glass::MenuItem;
use moon_grid::GridMode;
use moon_i18n::{k, t};

use crate::{
    app::{Action, App, ModTool},
    ui::{
        dialogs::{Dialog, Then},
        new_game::NewGame,
    },
};

impl App {
    pub(super) fn menu_bar(&mut self, ui: &mut Ui) {
        // MO2's F5: refresh, from anywhere but a text field.
        if self.session.is_some() && !ui.ctx().egui_wants_keyboard_input() && ui.input(|i| i.key_pressed(Key::F5)) {
            self.actions.push(Action::Rescan);
        }
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(t(k::menu::file::TITLE), |ui| egui_glass::frost::menu(ui, |ui| self.file_menu(ui)));
            ui.menu_button(t(k::menu::view::TITLE), |ui| egui_glass::frost::menu(ui, |ui| self.view_menu(ui)));
            ui.menu_button(t(k::menu::tools::TITLE), |ui| egui_glass::frost::menu(ui, |ui| self.tools_menu(ui)));
            if self.session.is_some() {
                ui.menu_button(t(k::menu::run::TITLE), |ui| egui_glass::frost::menu(ui, |ui| self.run_menu(ui)));
            }
            ui.menu_button(t(k::menu::help::TITLE), |ui| {
                egui_glass::frost::menu(ui, |ui| {
                    let page = env!("CARGO_PKG_REPOSITORY");
                    if ui.add(MenuItem::new(t(k::menu::help::PROJECT_PAGE))).on_hover_text(page).clicked() {
                        let _ = open::that_detached(env!("CARGO_PKG_REPOSITORY"));
                        ui.close();
                    }
                    ui.label(crate::app_title());
                });
            });
        });
    }

    /// A menu entry that queues `action`.
    fn item(&mut self, ui: &mut Ui, label: &str, action: Action) {
        if ui.add(MenuItem::new(label)).clicked() {
            self.actions.push(action);
            ui.close();
        }
    }

    fn file_menu(&mut self, ui: &mut Ui) {
        if let Some(session) = &self.session {
            let nexus = session.instance.game.nexus_domain.clone();
            let downloads = session.instance.downloads_dir();
            let (reloaded, flagrum) = (session.instance.game.reloaded, session.instance.game.flagrum);
            let gamebanana = reloaded || session.instance.game.gamebanana != 0;
            let session_curseforge = session.instance.game.curseforge.clone();
            self.item(ui, t(k::menu::file::CHANGE_INSTANCE), Action::InstanceManager);
            if reloaded {
                self.item(
                    ui,
                    t(k::menu::file::IMPORT_RELOADED),
                    Action::OpenSettings(crate::ui::settings_window::tab::PATHS),
                );
            }
            if gamebanana && ui.add(MenuItem::new(t(k::menu::file::GAMEBANANA))).clicked() {
                ui.close();
                self.open_gamebanana();
            }
            if !session_curseforge.is_empty() && ui.add(MenuItem::new(t(k::menu::file::CURSEFORGE))).clicked() {
                ui.close();
                self.open_curseforge();
            }
            if flagrum {
                self.item(
                    ui,
                    t(k::menu::file::IMPORT_FLAGRUM),
                    Action::OpenSettings(crate::ui::settings_window::tab::PATHS),
                );
            }
            if ui.add(MenuItem::new(t(k::menu::file::INSTALL_MOD))).clicked() {
                ui.close();
                let dialog = rfd::FileDialog::new().add_filter(t(k::common::ARCHIVES), &["zip", "7z", "rar", "fmod"]);
                let dialog = if downloads.is_dir() { dialog.set_directory(downloads) } else { dialog };
                if let Some(file) = dialog.pick_file() {
                    self.actions.push(Action::ModTool(ModTool::Install(file)));
                }
            }
            let url = format!("https://www.nexusmods.com/{nexus}");
            let item = ui.add_enabled(!nexus.is_empty(), MenuItem::new(t(k::menu::file::VISIT_NEXUS)));
            if item.on_hover_text(&url).clicked() {
                let _ = open::that_detached(url);
                ui.close();
            }
            ui.separator();
        }
        self.item(ui, t(k::menu::file::IMPORT_MO2), Action::ImportMo2);
        if self.session.is_some() {
            self.item(ui, t(k::menu::file::EXPORT_MO2), Action::ExportMo2);
        }
        self.item(ui, t(k::menu::file::IMPORT_MO2_GAMES), Action::ImportMo2Games);
        ui.separator();
        if ui.add(MenuItem::new(t(k::menu::file::EXIT))).clicked() {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn view_menu(&mut self, ui: &mut Ui) {
        if self.session.is_some() {
            if ui.add(MenuItem::new(t(k::menu::view::REFRESH)).trailing("F5")).clicked() {
                self.actions.push(Action::Rescan);
                ui.close();
            }
            ui.separator();
        }
        let view = &mut self.settings.view;
        ui.radio_value(&mut view.mode, GridMode::Relative, t(k::menu::view::RELATIVE));
        ui.radio_value(&mut view.mode, GridMode::Absolute, t(k::menu::view::ABSOLUTE));
        ui.separator();
        if ui.add(MenuItem::new(t(k::menu::view::RESET))).clicked() {
            view.reset_order();
            ui.close();
        }
        ui.separator();
        let toolbar = egui_glass::widgets::checkbox(ui, &mut self.settings.show_toolbar, t(k::menu::view::TOOLBAR));
        if toolbar.changed() {
            self.actions.push(Action::SaveSettings);
        }
        egui_glass::widgets::checkbox(ui, &mut self.log.open, t(k::menu::view::LOG));
    }

    fn tools_menu(&mut self, ui: &mut Ui) {
        if self.session.is_some() {
            if ui.add(MenuItem::new(t(k::menu::tools::PROFILES))).clicked() {
                self.dialog = Some(Dialog::Profiles { selected: None, options: None });
                ui.close();
            }
            self.item(ui, t(k::menu::tools::EXECUTABLES), Action::EditExecutables(self.run_index));
            ui.menu_button(t(k::menu::tools::TOOL_PLUGINS), |ui| {
                egui_glass::frost::menu(ui, |ui| self.tool_plugins_menu(ui));
            });
            ui.separator();
            for (label, title, then) in [
                (t(k::menu::tools::NEW_MOD), t(k::dialog::NEW_MOD), Then::NewMod(None)),
                (t(k::menu::tools::NEW_SEPARATOR), t(k::dialog::NEW_SEPARATOR), Then::NewSeparator(None)),
            ] {
                if ui.add(MenuItem::new(label)).clicked() {
                    self.dialog = Some(Dialog::Prompt { title, text: String::new(), then });
                    ui.close();
                }
            }
            let item = MenuItem::new(t(k::menu::tools::IMPORT_PROFILES));
            if ui.add(item).on_hover_text(t(k::menu::tools::IMPORT_PROFILES_HINT)).clicked() {
                self.actions.push(Action::ImportMo2Profiles);
                ui.close();
            }
            self.item(ui, t(k::menu::tools::PATHS), Action::OpenSettings(crate::ui::settings_window::tab::PATHS));
            ui.separator();
        }
        if ui.add(MenuItem::new(t(k::menu::tools::ADD_GAME))).clicked() {
            self.new_game = Some(NewGame::start());
            ui.close();
        }
        self.item(ui, t(k::common::DETECT_SUPPORTED_GAMES), Action::DetectSupportedGames);
        ui.separator();
        self.item(ui, t(k::menu::tools::SETTINGS), Action::OpenSettings(self.settings_tab));
    }

    /// The tools of every plugin that apply to the open instance.
    pub(super) fn tool_plugins_menu(&mut self, ui: &mut Ui) {
        let Some(session) = &self.session else { return };
        let tools: Vec<(&'static str, String)> = self
            .registry
            .tools()
            .iter()
            .filter(|tool| tool.applies(session))
            .map(|tool| (tool.id(), tool.title().to_owned()))
            .collect();
        // Lua plugins' tools, for this game.
        let lang = self.ui_lang();
        let lua_tools: Vec<(String, String)> = self.lua.as_ref().map_or_else(Vec::new, |lua| {
            lua.plugins
                .iter()
                .filter_map(|p| Some((p.info.as_ref()?, &p.locales)))
                .filter(|(i, _)| i.applies_to(&session.instance.game.id))
                .filter_map(|(i, locales)| Some((i.id.clone(), locales.label(&lang, i.tool.as_deref()?))))
                .collect()
        });
        if tools.is_empty() && lua_tools.is_empty() {
            ui.label(t(k::menu::tools::NONE_FOR_THIS_GAME));
        }
        for (id, title) in tools {
            if ui.add(MenuItem::new(title)).clicked() {
                self.open_tool(id);
                ui.close();
            }
        }
        if !lua_tools.is_empty() {
            ui.separator();
        }
        for (id, title) in lua_tools {
            if ui.add(MenuItem::new(title)).clicked() {
                self.actions.push(Action::LuaTool(id));
                ui.close();
            }
        }
    }

    fn run_menu(&mut self, ui: &mut Ui) {
        let Some(session) = &self.session else { return };
        for (i, exe) in session.instance.config.executables.iter().enumerate().filter(|(_, e)| !e.hidden) {
            if ui.add_enabled(!self.jobs.is_busy(), MenuItem::new(&exe.title)).clicked() {
                self.actions.push(Action::Run(i));
                ui.close();
            }
        }
        ui.separator();
        self.item(ui, t(k::menu::run::EDIT_EXECUTABLES), Action::EditExecutables(self.run_index));
    }
}
