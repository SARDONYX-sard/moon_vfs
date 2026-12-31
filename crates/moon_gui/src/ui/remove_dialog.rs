//! The question before mods or files leave the disk: what goes, and whether to
//! the recycle bin or for good.

use egui::{Key, Response, RichText, ScrollArea, Shape, Ui};
use egui_glass::{Button, Palette};
use moon_core::{Disposal, ModId};
use moon_i18n::{k, t, tf};

use super::dialogs::Outcome;
use crate::app::Manage;

/// Height of the names' list, about eight rows: a separator's group can hold hundreds of mods,
/// and the buttons must stay on the screen.
const NAMES_HEIGHT: f32 = 160.0;

/// What is removed.
#[derive(Debug, Clone)]
pub(crate) enum Removal {
    Mods(Vec<ModId>),
    Overwrite,
    /// A file or folder of a mod (`None`: of the overwrite directory).
    File(Option<ModId>, String),
}

#[derive(Debug, Clone)]
pub(crate) struct Remove {
    pub(super) title: &'static str,
    /// What goes, as in "Remove {what}?".
    what: String,
    /// The names of what goes, when `what` does not name it.
    names: Vec<String>,
    removal: Removal,
    /// Set by the button pressed.
    how: Disposal,
}

impl Remove {
    pub(crate) const fn new(title: &'static str, what: String, names: Vec<String>, removal: Removal) -> Self {
        Self { title, what, names, removal, how: Disposal::RecycleBin }
    }

    pub(super) fn ui(&mut self, ui: &mut Ui) -> Outcome {
        let p = Palette::get(ui.ctx());
        ui.label(tf(k::mods::REMOVE_Q, &[("what", &self.what)]));
        if !self.names.is_empty() {
            ScrollArea::vertical().id_salt("removed_names").max_height(NAMES_HEIGHT).show(ui, |ui| {
                for name in &self.names {
                    ui.label(RichText::new(name).small().color(p.text3));
                }
            });
        }

        ui.add_space(8.0);
        let answer = ui.horizontal(|ui| buttons(ui, true)).inner;
        // No key confirms: it removes something.
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            return Outcome::Close;
        }
        match answer {
            Answer::Stay => Outcome::Stay,
            Answer::Cancel => Outcome::Close,
            Answer::Remove(how) => {
                self.how = how;
                Outcome::Ok
            }
        }
    }

    pub(super) fn request(self) -> Manage {
        match self.removal {
            Removal::Mods(ids) => Manage::Remove(ids, self.how),
            Removal::Overwrite => Manage::ClearOverwrite(self.how),
            Removal::File(id, rel) => Manage::DeleteFile(id, rel, self.how),
        }
    }
}

/// The button pressed in this frame.
pub(super) enum Answer {
    Stay,
    Cancel,
    Remove(Disposal),
}

/// A button filled with the danger colour, as the primary button is with the accent:
/// [`Button::danger`] alone colours only the text.
pub(super) fn danger_button(ui: &mut Ui, enabled: bool, text: &str) -> Response {
    // Kept free below the button, whose place is known only once it is added.
    let fill = ui.painter().add(Shape::Noop);
    let response = ui.add_enabled(enabled, Button::new(text).ghost().danger());

    // The strengths and the corner of egui_glass's primary button, dimmed as it dims.
    let strength = match (enabled, response.hovered()) {
        (false, _) => 0.24 * 0.4,
        (true, false) => 0.24,
        (true, true) => 0.42,
    };
    let color = Palette::get(ui.ctx()).danger.gamma_multiply(strength);
    ui.painter().set(fill, Shape::rect_filled(response.rect, 9.0, color));
    response
}

/// "To recycle bin", "Delete permanently" and Cancel: one click for either way.
/// `enabled`: files can be removed now.
pub(super) fn buttons(ui: &mut Ui, enabled: bool) -> Answer {
    let mut answer = Answer::Stay;
    if ui.add_enabled(enabled, Button::new(t(k::mods::TO_RECYCLE_BIN)).primary()).clicked() {
        answer = Answer::Remove(Disposal::RecycleBin);
    }
    let permanent = danger_button(ui, enabled, t(k::mods::DELETE_PERMANENTLY));
    if permanent.on_hover_text(t(k::mods::CANNOT_BE_UNDONE)).clicked() {
        answer = Answer::Remove(Disposal::Permanent);
    }
    if ui.add(Button::new(t(k::common::CANCEL)).ghost()).clicked() {
        answer = Answer::Cancel;
    }
    answer
}
