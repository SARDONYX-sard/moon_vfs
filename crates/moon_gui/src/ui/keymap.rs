//! The keys of the text editors, plain or Vim: one setting for every editor.

use egui::Ui;
use egui_code_editor::Keymap;
use moon_i18n::{k, t};

pub(crate) const fn of(vim: bool) -> Keymap {
    if vim { Keymap::Vim } else { Keymap::Normal }
}

/// The list to choose from; `vim` is changed at once, the caller saves it.
pub(crate) fn picker(ui: &mut Ui, vim: &mut bool) {
    egui::ComboBox::from_id_salt("editor_keymap")
        .selected_text(of(*vim).label())
        .width(80.0)
        .show_ui(
            ui,
            egui_glass::frost::menu_contents(|ui| {
                for value in [false, true] {
                    ui.selectable_value(vim, value, of(value).label());
                }
            }),
        )
        .response
        .on_hover_text(t(k::ini_editor::KEYMAP));
}
