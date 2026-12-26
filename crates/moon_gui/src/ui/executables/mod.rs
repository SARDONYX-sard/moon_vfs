//! The executables window: MO2's "Modify Executables" dialog (Tools › Executables, or
//! `<Edit...>` at the end of the run list).
//!
//! The window edits a copy, which is stored by itself (see [`autosave`]).

mod autosave;
mod editor;
mod libraries;
mod output_mod;
mod register;
pub(crate) use register::can_register;

use egui::RichText;
use egui_glass::{Button, Palette};
use moon_core::instance::ForcedByProfile;
use moon_i18n::{k, t};

use crate::app::App;

#[derive(Debug)]
pub(crate) struct ExecutablesWindow {
    programs: Vec<editor::Program>,
    /// The programs as last stored.
    saved: Vec<editor::Program>,
    /// The programs when the window opened, for "Revert".
    opened: Vec<editor::Program>,
    /// The forced libraries of every profile when the window opened.
    forced: ForcedByProfile,
    /// The programs that could not be stored: not tried again until something changes.
    failed: Option<Vec<editor::Program>>,
    /// The instance the programs belong to.
    instance: String,
    /// The profile the forced libraries belong to: the active one when the window opened.
    profile: String,
    selected: usize,
    output_mod: output_mod::Picker,
}

impl ExecutablesWindow {
    /// `selected`: the program to show first (the one picked in the run list).
    ///
    /// # Errors
    /// When the profiles' settings cannot be read: saving the window would then erase them.
    pub(crate) fn new(session: &moon_core::Session, selected: usize) -> moon_core::Result<Self> {
        let instance = &session.instance;
        let forced = instance.forced_libraries()?;
        let programs = instance.config.executables.iter().map(|exe| editor::Program {
            exe: exe.clone(),
            stored_title: Some(exe.title.clone()),
            libraries: forced.get(&session.profile.name, &exe.title).merged(&instance.game.force_load),
        });
        let programs: Vec<_> = programs.collect();
        Ok(Self {
            saved: programs.clone(),
            opened: programs.clone(),
            programs,
            forced,
            failed: None,
            instance: instance.name().to_owned(),
            profile: session.profile.name.clone(),
            selected,
            output_mod: output_mod::Picker::default(),
        })
    }
}

impl App {
    pub(super) fn executables_window(&mut self) {
        let Some(mut state) = self.executables.take() else { return };
        let Some(session) = &self.session else { return };
        // Another instance was opened: its programs must not be replaced with these.
        if session.instance.name() != state.instance {
            return;
        }
        let mut open = true;
        let mut revert = false;
        let instance = &session.instance;
        let window = egui_glass::GlassWindow::new("executables", t(k::executables::EXECUTABLES))
            .subtitle(t(k::executables::PROGRAMS_STARTED_THROUGH_THE_VIRTUAL_FILE_SYSTEM))
            .size(720.0, 0.0)
            .tall();
        window.show(&self.ctx, &mut open, |ui| {
            let program_file = |t: &str| session.program_file(t);
            let icon_file = |t: &str| session.program_icon_file(t);
            let mut env = editor::Env {
                ctx: &self.ctx,
                icons: &mut self.exe_icons,
                program_file: &program_file,
                icon_file: &icon_file,
                generation: self.rows.generation(),
                game_dir: &instance.config.game_dir,
                mods: session.mods(),
                picker: &mut state.output_mod,
                defaults: &instance.game.force_load,
            };
            let changed = state.programs != state.opened;
            revert = above_footer(ui, changed, |ui| {
                editor::ui(ui, &mut state.programs, &mut state.selected, &mut env);
            })
            .clicked();
        });
        if revert {
            state.revert();
        }
        if self.autosave_executables(&mut state, !open) || open {
            self.executables = Some(state);
        }
    }
}

/// Show `add` in the height left above the footer, which stays at the bottom: the editor
/// scrolls within its height, so it cannot push it out of the window. Returns the Revert
/// button, enabled when something `changed`.
fn above_footer(ui: &mut egui::Ui, changed: bool, add: impl FnOnce(&mut egui::Ui)) -> egui::Response {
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
        let revert =
            ui.add_enabled(changed, Button::new(t(k::settings::REVERT))).on_hover_text(t(k::executables::REVERT_HINT));
        let p = Palette::get(ui.ctx());
        ui.label(RichText::new(t(k::executables::SAVED_AUTOMATICALLY)).color(p.text3));
        revert
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_footer_stays_in_sight_below_a_long_editor() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(690.0, 300.0));
        // The list and the options both overflow this height.
        let mut programs: Vec<_> = (0..30).map(|_| editor::Program::default()).collect();
        let program_file = |_: &str| std::path::PathBuf::new();
        let mut env = editor::Env {
            ctx: &ctx,
            icons: &mut crate::ui::exe_icons::ExeIcons::default(),
            program_file: &program_file,
            icon_file: &program_file,
            generation: 0,
            game_dir: std::path::Path::new(""),
            mods: &moon_core::ModList::new(),
            picker: &mut output_mod::Picker::default(),
            defaults: &[],
        };
        for _ in 0..3 {
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            ctx.run_ui(input, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                let revert = above_footer(ui, true, |ui| editor::ui(ui, &mut programs, &mut 0, &mut env));
                assert!(screen.contains_rect(revert.rect), "{:?}", revert.rect);
            })
            .drop_without_applying_deltas();
        }
    }
}
