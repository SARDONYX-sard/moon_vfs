//! The paths of an instance, as in MO2's Settings › Paths: base directory, downloads, mods,
//! profiles, overwrite. Used by the new-instance wizard and the instance settings window.
//!
//! Values are templates (`%BASE_DIR%/mods`), so moving the base directory moves everything
//! that was not placed elsewhere on purpose. A folder picked with Browse below the base
//! directory is written back as `%BASE_DIR%/...` for the same reason. The resolved path is
//! shown under each field; nothing is created here (directories appear when first used).

use std::path::{Path, PathBuf};

use egui::{RichText, Ui};
use egui_glass::{Button, Palette};
use moon_core::{InstanceConfig, instance::config::BASE_DIR};
use moon_i18n::{k, t, tf};

#[derive(Debug, Clone)]
pub(crate) struct PathsForm {
    pub(crate) game_dir: String,
    /// Empty: the instance directory in the portable home.
    pub(crate) base: String,
    pub(crate) downloads: String,
    pub(crate) mods: String,
    pub(crate) profiles: String,
    pub(crate) overwrite: String,
    /// The game's mod loader (`Reloaded-II`, `Flagrum`) and its folder; `None` for games
    /// without one.
    pub(crate) loader: Option<(&'static str, String)>,
}

impl PathsForm {
    pub(crate) fn new(config: &InstanceConfig) -> Self {
        Self {
            game_dir: config.game_dir.display().to_string(),
            base: config.base_dir.as_ref().map(|b| b.display().to_string()).unwrap_or_default(),
            downloads: config.downloads_dir.clone(),
            mods: config.mods_dir.clone(),
            profiles: config.profiles_dir.clone(),
            overwrite: config.overwrite_dir.clone(),
            loader: None,
        }
    }

    /// Shows the folder of the game's mod loader named `name` too.
    pub(crate) fn with_loader(mut self, name: &'static str, config: &InstanceConfig) -> Self {
        let dir = config.loader_dir.as_ref().map(|d| d.display().to_string()).unwrap_or_default();
        self.loader = Some((name, dir));
        self
    }

    /// Write the edited paths into `config`.
    pub(crate) fn apply(&self, config: &mut InstanceConfig) {
        config.game_dir = PathBuf::from(self.game_dir.trim());
        let base = self.base.trim();
        config.base_dir = (!base.is_empty()).then(|| PathBuf::from(base));
        config.downloads_dir = self.downloads.trim().to_owned();
        config.mods_dir = self.mods.trim().to_owned();
        config.profiles_dir = self.profiles.trim().to_owned();
        config.overwrite_dir = self.overwrite.trim().to_owned();
        if let Some((_, dir)) = &self.loader {
            let dir = dir.trim();
            config.loader_dir = (!dir.is_empty()).then(|| PathBuf::from(dir));
        }
    }

    /// `instance_dir`: the default base directory (shown when the base is empty).
    pub(crate) fn ui(&mut self, ui: &mut Ui, instance_dir: &Path) {
        let p = Palette::get(ui.ctx());
        let mut config = InstanceConfig::new("", "");
        self.apply(&mut config);
        let base = config.base(instance_dir);

        row(ui, &p, t(k::paths::MANAGED_GAME), &mut self.game_dir, None, t(k::common::GAME_FOLDER), None);
        let hint = format!("{} ({})", instance_dir.display(), t(k::paths::PORTABLE));
        row(ui, &p, t(k::paths::BASE_DIRECTORY), &mut self.base, None, &hint, None);
        ui.add_space(4.0);
        for (label, value) in [
            (t(k::paths::PATH_DOWNLOADS), &mut self.downloads),
            (t(k::paths::PATH_MODS), &mut self.mods),
            (t(k::paths::PATH_PROFILES), &mut self.profiles),
            (t(k::paths::PATH_OVERWRITE), &mut self.overwrite),
        ] {
            let resolved = config.expand(value, instance_dir);
            row(ui, &p, label, value, Some(&base), &format!("{BASE_DIR}/{}", label.to_lowercase()), Some(resolved));
        }
        if let Some((name, dir)) = &mut self.loader {
            ui.add_space(4.0);
            let label = tf(k::paths::LOADER_DIR, &[("loader", name)]);
            row(ui, &p, &label, dir, None, t(k::paths::LOADER_DIR_HINT), None);
            ui.label(RichText::new(t(k::paths::LOADER_DIR_NOTE)).small().color(p.text3));
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new(tf(k::paths::BASE_DIR_HINT, &[("var", BASE_DIR), ("dir", &base.display().to_string())]))
                .small()
                .color(p.text3),
        );
    }
}

/// Width of the labels, so the fields line up as in MO2's Paths tab.
const LABEL_W: f32 = 110.0;
/// Width of the path fields.
const FIELD_W: f32 = 340.0;

/// One labelled path field with Browse, and the resolved path below it (one line, cut).
fn row(
    ui: &mut Ui,
    p: &Palette,
    label: &str,
    value: &mut String,
    base: Option<&Path>,
    hint: &str,
    resolved: Option<PathBuf>,
) {
    ui.horizontal(|ui| {
        ui.add_sized([LABEL_W, 22.0], egui::Label::new(label).halign(egui::Align::Min));
        ui.add(egui::TextEdit::singleline(value).hint_text(hint).desired_width(FIELD_W));
        if ui.add(Button::new(t(k::common::BROWSE)).small()).clicked()
            && let Some(dir) = rfd::FileDialog::new().set_title(label).pick_folder()
        {
            *value = template(&dir, base);
        }
    });
    if let Some(resolved) = resolved {
        let note = if resolved.is_dir() { "" } else { "  (created when first used)" };
        ui.horizontal(|ui| {
            ui.add_space(LABEL_W + ui.spacing().item_spacing.x);
            ui.set_max_width(FIELD_W + 80.0);
            let text = RichText::new(format!("{}{note}", resolved.display())).small().color(p.text3);
            ui.add(egui::Label::new(text).truncate());
        });
    }
}

/// `dir` as a template: `%BASE_DIR%/rest` when it is below `base`.
fn template(dir: &Path, base: Option<&Path>) -> String {
    match base.and_then(|b| dir.strip_prefix(b).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => BASE_DIR.to_owned(),
        Some(rest) => format!("{BASE_DIR}/{}", rest.to_string_lossy().replace('\\', "/")),
        None => dir.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picked_folders_below_the_base_become_templates() {
        let base = Path::new("/e/modding");
        assert_eq!(template(Path::new("/e/modding/mods"), Some(base)), "%BASE_DIR%/mods");
        assert_eq!(template(Path::new("/e/modding"), Some(base)), "%BASE_DIR%");
        assert_eq!(template(Path::new("/f/dl"), Some(base)), Path::new("/f/dl").display().to_string());
    }

    #[test]
    fn apply_round_trips_and_empty_base_means_portable() {
        let mut config = InstanceConfig::new("skyrimse", "/games/skyrim");
        config.base_dir = Some("/e/modding".into());
        config.mods_dir = "/f/mods".into();
        let mut form = PathsForm::new(&config);
        let mut out = InstanceConfig::new("skyrimse", "");
        form.apply(&mut out);
        assert_eq!(out, config);
        form.base.clear();
        form.apply(&mut out);
        assert_eq!(out.base_dir, None);
    }
}
