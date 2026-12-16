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
    open_error: Option<String>,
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
            open_error: None,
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
    /// Returns true only for an explicit click on the loader import button.
    pub(crate) fn ui(&mut self, ui: &mut Ui, instance_dir: &Path) -> bool {
        let mut requested = None;
        let import = self.fields(ui, instance_dir, |dir| requested = Some(dir.to_owned()));
        if let Some(dir) = requested {
            self.open_error = open_directory(&dir).err();
        }
        if let Some(error) = &self.open_error {
            ui.label(RichText::new(error).small().color(Palette::get(ui.ctx()).danger));
        }
        import
    }

    fn fields(&mut self, ui: &mut Ui, instance_dir: &Path, mut open: impl FnMut(&Path)) -> bool {
        let p = Palette::get(ui.ctx());
        let mut config = InstanceConfig::new("", "");
        self.apply(&mut config);
        let base = config.base(instance_dir);

        let hint = format!("{} ({})", instance_dir.display(), t(k::paths::PORTABLE));
        for (label, value, dir, hint) in [
            (t(k::paths::MANAGED_GAME), &mut self.game_dir, config.game_dir.as_path(), t(k::common::GAME_FOLDER)),
            (t(k::paths::BASE_DIRECTORY), &mut self.base, base.as_path(), hint.as_str()),
        ] {
            ui.horizontal(|ui| {
                folder_button(ui, label, dir, &mut open);
                path_field(ui, label, value, None, hint, FIELD_W);
            });
        }
        ui.add_space(4.0);
        for (key, value) in [
            (k::paths::PATH_DOWNLOADS, &mut self.downloads),
            (k::paths::PATH_MODS, &mut self.mods),
            (k::paths::PATH_PROFILES, &mut self.profiles),
            (k::paths::PATH_OVERWRITE, &mut self.overwrite),
        ] {
            let label = t(key);
            let resolved = config.expand(value.trim(), instance_dir);
            ui.horizontal(|ui| {
                folder_button(ui, label, &resolved, &mut open);
                let hint = format!("{BASE_DIR}/{}", label.to_lowercase());
                path_field(ui, label, value, Some(&base), &hint, FIELD_W);
            });
            resolved_hint(ui, &p, &resolved);
            if key == k::paths::PATH_PROFILES {
                ui.horizontal(|ui| {
                    ui.add_space(LABEL_W + ui.spacing().item_spacing.x);
                    ui.set_max_width(FIELD_W + 80.0);
                    ui.add(egui::Label::new(RichText::new(t(k::paths::PROFILES_HINT)).small().color(p.text3)).wrap());
                });
            }
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new(tf(k::paths::BASE_DIR_HINT, &[("var", BASE_DIR), ("dir", &base.display().to_string())]))
                .small()
                .color(p.text3),
        );
        if let Some((name, dir)) = &mut self.loader {
            ui.add_space(4.0);
            let label = tf(k::paths::LOADER_DIR, &[("loader", name)]);
            let import = ui
                .horizontal(|ui| {
                    folder_button(ui, &label, Path::new(dir.trim()), &mut open);
                    let width = (ui.available_width() - 285.0).clamp(90.0, FIELD_W);
                    let browsing = path_field(ui, &label, dir, None, t(k::paths::LOADER_DIR_HINT), width);
                    if browsing {
                        self.open_error = None;
                    }
                    if ui.add_enabled(!browsing, Button::new(t(k::paths::LOADER_DETECT)).small()).clicked() {
                        if let Some(found) = detect_loader(name) {
                            *dir = found.display().to_string();
                            self.open_error = None;
                        } else {
                            self.open_error = Some(tf(k::paths::LOADER_MISSING, &[("loader", name)]));
                        }
                    }
                    ui.push_id("loader_import", |ui| {
                        ui.add_enabled(!browsing, Button::new(t(k::paths::LOADER_IMPORT)).small().primary()).clicked()
                    })
                    .inner
                })
                .inner;
            let layout = match *name {
                "Reloaded-II" => k::paths::RELOADED_LAYOUT,
                "Flagrum" => k::paths::FLAGRUM_LAYOUT,
                _ => k::paths::LOADER_DIR_HINT,
            };
            ui.label(RichText::new(t(layout)).small().color(p.text3));
            ui.label(RichText::new(t(k::paths::LOADER_DIR_NOTE)).small().color(p.text3));
            return import;
        }
        false
    }
}

fn detect_loader(name: &str) -> Option<PathBuf> {
    use moon_core::moon_reloaded::LoaderConfig;
    match name {
        "Reloaded-II" => {
            let loader = LoaderConfig::load()?;
            let dir = loader.launcher_dir()?;
            LoaderConfig::from_dir(dir)?;
            Some(dir.to_owned())
        }
        "Flagrum" => Some(moon_core::moon_flagrum::FlagrumDir::locate()?.root),
        _ => None,
    }
}

/// Width of the labels, so the fields line up as in MO2's Paths tab.
const LABEL_W: f32 = 132.0;
/// Width of the path fields.
const FIELD_W: f32 = 340.0;

/// Return whether Browse opened, including when the picker was cancelled.
fn path_field(ui: &mut Ui, label: &str, value: &mut String, base: Option<&Path>, hint: &str, width: f32) -> bool {
    ui.add(egui::TextEdit::singleline(value).hint_text(hint).desired_width(width));
    let browse = ui.add(Button::new(t(k::common::BROWSE)).small()).clicked();
    if browse && let Some(dir) = rfd::FileDialog::new().set_title(label).pick_folder() {
        *value = template(&dir, base);
    }
    browse
}

fn folder_button(ui: &mut Ui, label: &str, dir: &Path, open: &mut impl FnMut(&Path)) {
    let button = Button::new(label).small().min_size(egui::vec2(LABEL_W, 22.0));
    if ui
        .add_enabled(!dir.as_os_str().is_empty(), button)
        .on_hover_text(tf(k::paths::OPEN_DIRECTORY, &[("dir", &dir.display().to_string())]))
        .clicked()
    {
        open(dir);
    }
}

fn open_directory(dir: &Path) -> Result<(), String> {
    if !dir.is_dir() {
        return Err(tf(k::paths::DIRECTORY_MISSING, &[("dir", &dir.display().to_string())]));
    }
    std::path::absolute(dir).and_then(open::that_detached).map_err(|e| format!("{}: {e}", dir.display()))
}

fn resolved_hint(ui: &mut Ui, p: &Palette, resolved: &Path) {
    let note = if resolved.is_dir() { "" } else { t(k::paths::CREATED_ON_USE) };
    ui.horizontal(|ui| {
        ui.add_space(LABEL_W + ui.spacing().item_spacing.x);
        ui.set_max_width(FIELD_W + 80.0);
        let text = RichText::new(format!("{}{note}", resolved.display())).small().color(p.text3);
        ui.add(egui::Label::new(text).truncate());
    });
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
    fn only_clicking_import_next_to_browse_requests_an_import() {
        use egui::{Context, Event, PointerButton, RawInput};

        for loader in ["Reloaded-II", "Flagrum"] {
            let ctx = Context::default();
            let config = InstanceConfig::new("", "");
            let mut form = PathsForm::new(&config).with_loader(loader, &config);
            let frame = |form: &mut PathsForm, events| {
                let mut import = false;
                let output = ctx.run_ui(RawInput { events, ..Default::default() }, |ui| {
                    import = form.ui(ui, Path::new("instance"));
                });
                (output, import)
            };
            let (output, import) = frame(&mut form, vec![]);
            assert!(!import);
            output.drop_without_applying_deltas();
            form.loader.as_mut().unwrap().1 = "selected".into();
            let (output, import) = frame(&mut form, vec![]);
            assert!(!import);
            let center = |label| {
                output
                    .shapes
                    .iter()
                    .rev()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) if text.galley.text() == label => {
                            Some(text.pos + text.galley.size() * 0.5)
                        }
                        _ => None,
                    })
                    .unwrap()
            };
            let browse = center(t(k::common::BROWSE));
            let detect = center(t(k::paths::LOADER_DETECT));
            let pos = center(t(k::paths::LOADER_IMPORT));
            assert!(browse.x < detect.x && detect.x < pos.x && (detect.y - browse.y).abs() < 2.0);
            assert!(pos.x > browse.x && (pos.y - browse.y).abs() < 2.0);
            output.drop_without_applying_deltas();
            let mut click = |pos, should_import| {
                for pressed in [true, false] {
                    let events = vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ];
                    let (output, import) = frame(&mut form, events);
                    assert_eq!(import, should_import && !pressed);
                    output.drop_without_applying_deltas();
                }
            };
            click(detect, false);
            click(pos, true);
            if form.open_error.is_some() {
                assert_eq!(form.loader.unwrap().1, "selected");
            }
        }
    }

    #[test]
    fn folder_buttons_open_the_edited_paths_without_importing() {
        use egui::{Context, Event, PointerButton, RawInput};

        let ctx = Context::default();
        let config = InstanceConfig::new("", "game");
        let mut form = PathsForm::new(&config).with_loader("Flagrum", &config);
        form.loader.as_mut().unwrap().1 = "  loader  ".into();
        form.mods = "%GAME_DIR%/custom".into();
        form.downloads = "relative".into();
        let instance = std::env::current_dir().unwrap().join("instance");
        let mut frame = |events| {
            let mut opened = None;
            let output = ctx.run_ui(RawInput { events, ..Default::default() }, |ui| {
                assert!(!form.fields(ui, &instance, |dir| opened = Some(dir.to_owned())));
            });
            (output, opened)
        };
        for (label, expected) in [
            (t(k::paths::MANAGED_GAME).to_owned(), PathBuf::from("game")),
            (t(k::paths::BASE_DIRECTORY).to_owned(), instance.clone()),
            (t(k::paths::PATH_MODS).to_owned(), instance.join("game/custom")),
            (t(k::paths::PATH_DOWNLOADS).to_owned(), instance.join("relative")),
            (t(k::paths::PATH_PROFILES).to_owned(), instance.join("profiles")),
            (t(k::paths::PATH_OVERWRITE).to_owned(), instance.join("overwrite")),
            (tf(k::paths::LOADER_DIR, &[("loader", "Flagrum")]), PathBuf::from("loader")),
        ] {
            let (output, opened) = frame(vec![]);
            assert!(opened.is_none());
            let pos = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => Some(text.pos + text.galley.size() * 0.5),
                    _ => None,
                })
                .unwrap();
            output.drop_without_applying_deltas();
            for pressed in [true, false] {
                let events = vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ];
                let (output, opened) = frame(events);
                assert_eq!(opened.as_ref(), (!pressed).then_some(&expected), "{label}");
                output.drop_without_applying_deltas();
            }
        }
    }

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
