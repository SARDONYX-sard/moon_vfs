//! The tooltip of a plugin row, as MO2's: where it comes from, author and description from its
//! header, its masters (each marked loaded or missing), and what its flags mean.

use egui::{RichText, Ui};
use egui_glass::Palette;
use moon_core::plugins::Plugin;
use moon_i18n::{k, t};

/// `origin`: the providing mod's name; `missing`: the masters not loaded before it, joined
/// with `", "` (as the list keeps them).
pub(super) fn show(ui: &mut Ui, plugin: &Plugin, origin: &str, missing: &str, files: &[String]) {
    let p = Palette::get(ui.ctx());
    ui.set_max_width(420.0);
    ui.label(RichText::new(&plugin.name).strong());
    let field = |ui: &mut Ui, label: &str, value: &str| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(label).color(p.text2));
            ui.label(value);
        });
    };
    field(ui, t(k::plugins::TIP_ORIGIN), origin);
    if !files.is_empty() {
        field(ui, t(k::plugins::TIP_ASSOCIATED_FILES), &files.join(", "));
    }
    if let Some(author) = &plugin.header.author {
        field(ui, t(k::plugins::TIP_AUTHOR), author);
    }
    if let Some(description) = &plugin.header.description {
        field(ui, t(k::plugins::TIP_DESCRIPTION), description);
    }
    if !plugin.header.masters.is_empty() {
        ui.label(RichText::new(t(k::plugins::TIP_MASTERS)).color(p.text2));
        let missing: Vec<&str> = missing.split(", ").collect();
        for master in &plugin.header.masters {
            if missing.iter().any(|m| m.eq_ignore_ascii_case(master)) {
                ui.label(RichText::new(format!("  ✗ {master}  {}", t(k::plugins::TIP_NOT_LOADED))).color(p.danger));
            } else {
                ui.label(RichText::new(format!("  ✓ {master}")).color(p.ok));
            }
        }
    }
    let ext = plugin.name.rsplit('.').next().unwrap_or_default();
    let note = match () {
        () if plugin.header.light || ext.eq_ignore_ascii_case("esl") => Some(t(k::plugins::TIP_LIGHT)),
        () if plugin.header.master => Some(t(k::plugins::TIP_MASTER)),
        () => None,
    };
    if let Some(note) = note {
        ui.separator();
        ui.label(RichText::new(note).small().color(p.text2));
    }
}
