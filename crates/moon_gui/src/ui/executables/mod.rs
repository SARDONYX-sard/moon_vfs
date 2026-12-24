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
            let program_file = |t: &str| session.program_file(t);
            let mut env = editor::Env {
                ctx: &self.ctx,
                icons: &mut self.exe_icons,
                program_file: &program_file,
                game_dir: &instance.config.game_dir,
                mods: &state.mods,
                defaults: &instance.game.force_load,
            };
            (save, cancel) = above_buttons(ui, |ui| {
                editor::ui(ui, &mut state.programs, &mut state.selected, &mut env);
            })
            .map(|button| button.clicked())
            .into();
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

/// Show `add` in the height left above Save and Cancel, which stay at the bottom: the editor
/// scrolls within its height, so it cannot push them out of the window. Returns both buttons.
fn above_buttons(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) -> [egui::Response; 2] {
    const GAP: f32 = 8.0;
    const BUTTON_H: f32 = 28.0;
    let below = ui.spacing().item_spacing.y + GAP + BUTTON_H;
    let height = (ui.available_height() - below).max(120.0);
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), height),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_min_height(height);
            add(ui);
        },
    );
    ui.add_space(GAP);
    ui.horizontal(|ui| {
        [ui.add(Button::new(t(k::common::SAVE)).primary()), ui.add(Button::new(t(k::common::CANCEL)).ghost())]
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buttons_stay_in_sight_below_a_long_editor() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(690.0, 300.0));
        // The list and the options both overflow this height.
        let mut programs: Vec<_> = (0..30).map(|_| editor::Program::default()).collect();
        let program_file = |_: &str| std::path::PathBuf::new();
        let mut env = editor::Env {
            ctx: &ctx,
            icons: &mut crate::ui::exe_icons::ExeIcons::default(),
            program_file: &program_file,
            game_dir: std::path::Path::new(""),
            mods: &[],
            defaults: &[],
        };
        for _ in 0..3 {
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            ctx.run_ui(input, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                let buttons = above_buttons(ui, |ui| editor::ui(ui, &mut programs, &mut 0, &mut env));
                for button in buttons {
                    assert!(screen.contains_rect(button.rect), "{:?}", button.rect);
                }
            })
            .drop_without_applying_deltas();
        }
    }
}
