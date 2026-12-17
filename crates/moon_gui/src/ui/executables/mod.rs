//! The executables window: MO2's "Modify Executables" dialog (Tools › Executables, or
//! `<Edit...>` at the end of the run list).
//!
//! The window edits a copy; Save hands it to the app, which stores it.

mod editor;
mod register;
pub(crate) use register::can_register;

use egui_glass::Button;
use moon_core::{InstanceConfig, instance::Executable};
use moon_i18n::{k, t};

use crate::app::{Action, App};

#[derive(Debug)]
pub(crate) struct ExecutablesWindow {
    exes: Vec<Executable>,
    selected: usize,
    /// Mod names for "create files in mod", read when the window opens.
    mods: Vec<String>,
}

impl ExecutablesWindow {
    /// `selected`: the program to show first (the one picked in the run list).
    pub(crate) fn new(session: &moon_core::Session, selected: usize) -> Self {
        Self {
            exes: session.instance.config.executables.clone(),
            selected,
            mods: session
                .mods()
                .entries()
                .iter()
                .filter(|e| e.kind == moon_core::ModKind::Regular)
                .map(|e| e.name.to_string())
                .collect(),
        }
    }
}

impl App {
    pub(super) fn executables_window(&mut self) {
        let Some(mut state) = self.executables.take() else { return };
        let Some(session) = &self.session else { return };
        let mut open = true;
        let (mut save, mut cancel) = (false, false);
        let instance = &session.instance;
        let window = egui_glass::GlassWindow::new("executables", t(k::executables::EXECUTABLES))
            .subtitle(t(k::executables::PROGRAMS_STARTED_THROUGH_THE_VIRTUAL_FILE_SYSTEM))
            .size(720.0, 0.0)
            .tall();
        window.show(&self.ctx, &mut open, |ui| {
            let expand = |t: &str| instance.expand(t);
            let mut env = editor::Env {
                ctx: &self.ctx,
                icons: &mut self.exe_icons,
                expand: &expand,
                game_dir: &instance.config.game_dir,
                mods: &state.mods,
            };
            // The editor's divider fills its height: bounded, it leaves room for the buttons.
            let height = (ui.available_height() - 40.0).max(120.0);
            let size = egui::vec2(ui.available_width(), height);
            ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_min_height(height);
                editor::ui(ui, &mut state.exes, &mut state.selected, &mut env);
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                save = ui.add(Button::new(t(k::common::SAVE)).primary()).clicked();
                cancel = ui.add(Button::new(t(k::common::CANCEL)).ghost()).clicked();
            });
        });
        if save {
            let mut config: InstanceConfig = instance.config.clone();
            config.executables = std::mem::take(&mut state.exes);
            self.actions.push(Action::SaveInstance(Box::new(config)));
            return;
        }
        if open && !cancel {
            self.executables = Some(state);
        }
    }
}
