//! The "force load libraries" rows of a program (MO2's dialog of the same name), kept in the
//! active profile.

use egui::{RichText, ScrollArea, TextEdit, Ui};
use egui_glass::{Button, Palette};
use moon_core::instance::{ForcedLibraries, LibraryRule};
use moon_i18n::{k, t};

use super::editor::{Env, Program};
use crate::ui::Switch;

pub(super) fn ui(ui: &mut Ui, program: &mut Program, env: &Env<'_>) {
    let p = Palette::get(ui.ctx());
    let Program { exe, libraries, .. } = program;
    ui.horizontal(|ui| {
        ui.add(Switch::new(&mut libraries.enabled, t(k::executables::FORCE_LIBRARIES)))
            .on_hover_text(t(k::executables::FORCE_LIBRARIES_HINT));
        if libraries.enabled && ui.add(Button::new(t(k::executables::ADD_LIBRARY)).small()).clicked() {
            // The program itself is the usual target; a launcher's game is typed in.
            let process = exe.binary.rsplit(['/', '\\']).next().unwrap_or_default().to_owned();
            libraries.rules.push(LibraryRule { process, library: String::new(), enabled: true });
        }
    });
    if !libraries.enabled || libraries.rules.is_empty() {
        return;
    }
    ui.label(RichText::new(t(k::executables::FORCE_LIBRARIES_ROWS)).size(11.5).color(p.text3));
    let mut remove = None;
    ScrollArea::vertical().id_salt("forced_libraries").max_height(110.0).show(ui, |ui| {
        for (i, rule) in libraries.rules.iter_mut().enumerate() {
            remove = row(ui, rule, env).then_some(i).or(remove);
        }
    });
    if let Some(i) = remove {
        libraries.rules.remove(i);
    }
}

/// One rule; returns whether to remove it. A rule of the game definition can only be switched off.
fn row(ui: &mut Ui, rule: &mut LibraryRule, env: &Env<'_>) -> bool {
    let default = rule.complete() && ForcedLibraries::is_default(rule, env.defaults);
    ui.horizontal(|ui| {
        ui.checkbox(&mut rule.enabled, "");
        if default {
            ui.label(&rule.process);
            ui.add(egui::Label::new(&rule.library).truncate()).on_hover_text(t(k::executables::LIBRARY_FROM_GAME));
            return false;
        }
        ui.add(TextEdit::singleline(&mut rule.process).hint_text("game.exe").desired_width(130.0));
        let width = (ui.available_width() - 110.0).max(100.0);
        ui.add(TextEdit::singleline(&mut rule.library).hint_text("plugins/library.dll").desired_width(width));
        if ui.add(Button::new(t(k::common::BROWSE)).small()).clicked()
            && let Some(file) = rfd::FileDialog::new()
                .add_filter("DLL", &["dll", "asi"])
                .add_filter("*", &["*"])
                .set_directory(env.game_dir)
                .pick_file()
        {
            // Relative to the game when inside it, so moving the game keeps the rule working.
            let path = file.strip_prefix(env.game_dir).unwrap_or(&file);
            rule.library = path.to_string_lossy().replace('\\', "/");
        }
        ui.add(Button::new("×").small().ghost()).on_hover_text(t(k::executables::REMOVE)).clicked()
    })
    .inner
}
