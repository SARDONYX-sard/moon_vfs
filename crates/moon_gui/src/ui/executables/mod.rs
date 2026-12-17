//! The executables window: MO2's "Modify Executables" dialog (Tools › Executables, or
//! `<Edit...>` at the end of the run list).
//!
//! The window edits a copy; Save hands it to the app, which stores it.

mod editor;
mod libraries;
mod register;
pub(crate) use register::can_register;

use egui_glass::Button;
use moon_core::{InstanceConfig, instance::ProgramLibraries};
use moon_i18n::{k, t};

use crate::app::{Action, App};

#[derive(Debug)]
pub(crate) struct ExecutablesWindow {
    programs: Vec<editor::Program>,
    /// The profile the forced libraries belong to: the active one when the window opened.
    profile: String,
    selected: usize,
    /// Mod names for "create files in mod", read when the window opens.
    mods: Vec<String>,
}

impl ExecutablesWindow {
    /// `selected`: the program to show first (the one picked in the run list).
    ///
    /// # Errors
    /// When the profile's settings cannot be read: saving the window would then erase them.
    pub(crate) fn new(session: &moon_core::Session, selected: usize) -> moon_core::Result<Self> {
        let instance = &session.instance;
        let forced = instance.profile_settings(&session.profile.name)?.forced_libraries;
        let programs = instance.config.executables.iter().map(|exe| editor::Program {
            exe: exe.clone(),
            stored_title: Some(exe.title.clone()),
            libraries: forced.get(&exe.title).cloned().unwrap_or_default().merged(&instance.game.force_load),
        });
        Ok(Self {
            programs: programs.collect(),
            profile: session.profile.name.clone(),
            selected,
            mods: session
                .mods()
                .entries()
                .iter()
                .filter(|e| e.kind == moon_core::ModKind::Regular)
                .map(|e| e.name.to_string())
                .collect(),
        })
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
                defaults: &instance.game.force_load,
            };
            // The editor's divider fills its height: bounded, it leaves room for the buttons.
            let height = (ui.available_height() - 40.0).max(120.0);
            let size = egui::vec2(ui.available_width(), height);
            ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_min_height(height);
                editor::ui(ui, &mut state.programs, &mut state.selected, &mut env);
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                save = ui.add(Button::new(t(k::common::SAVE)).primary()).clicked();
                cancel = ui.add(Button::new(t(k::common::CANCEL)).ghost()).clicked();
            });
        });
        if save {
            let mut config: InstanceConfig = instance.config.clone();
            config.executables = state.programs.iter().map(|p| p.exe.clone()).collect();
            let libraries: Vec<_> = state
                .programs
                .iter()
                .map(|p| ProgramLibraries {
                    stored_title: p.stored_title.clone(),
                    title: p.exe.title.clone(),
                    libraries: p.libraries.clone(),
                })
                .collect();
            match instance.save_forced_libraries(&state.profile, &libraries) {
                Ok(()) => self.actions.push(Action::SaveInstance(Box::new(config))),
                Err(e) => {
                    // The edits stay open for another try.
                    self.error(e.to_string());
                    self.executables = Some(state);
                }
            }
            return;
        }
        if open && !cancel {
            self.executables = Some(state);
        }
    }
}
