//! The parts of a game definition a user fills in to support a game: where its documents and
//! saves are (path templates, with the folder they give now), and the libraries to load into
//! its programs once hooked. Shown in the settings' Game tab and the new game wizard.

use std::path::{Path, PathBuf};

use egui::{RichText, TextEdit, Ui};
use egui_glass::{Button, Palette, widgets};
use moon_core::{GameDef, game::ForceLoad};
use moon_i18n::{k, t, tf};

use crate::app::{Action, App};

/// What is being edited, as text fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GameForm {
    documents_dir: String,
    saves_dir: String,
    save_ext: String,
    save_glob: String,
    /// Process pattern, and the libraries one per line.
    force_load: Vec<(String, String)>,
    /// The folders the templates give, worked out when they change: a pattern reads folders
    /// on disk, too slow for every frame.
    preview: Option<Preview>,
}

/// The folders of one pair of templates.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Preview {
    /// `(documents, saves)` templates they were worked out for.
    key: (String, String),
    documents: Option<PathBuf>,
    saves: Option<PathBuf>,
}

impl GameForm {
    pub(crate) fn new(def: &GameDef) -> Self {
        Self {
            documents_dir: def.documents_dir.clone(),
            saves_dir: def.saves_dir.clone(),
            save_ext: def.save_ext.clone(),
            save_glob: def.save_glob.clone(),
            force_load: def.force_load.iter().map(|f| (f.process.clone(), f.libraries.join("\n"))).collect(),
            preview: None,
        }
    }

    /// Write the fields into `def`.
    pub(crate) fn apply(&self, def: &mut GameDef) {
        self.documents_dir.trim().clone_into(&mut def.documents_dir);
        self.saves_dir.trim().clone_into(&mut def.saves_dir);
        self.save_ext.trim().trim_start_matches('.').clone_into(&mut def.save_ext);
        self.save_glob.trim().clone_into(&mut def.save_glob);
        def.force_load = self
            .force_load
            .iter()
            .filter(|(process, _)| !process.trim().is_empty())
            .map(|(process, libraries)| ForceLoad {
                process: process.trim().to_owned(),
                libraries: libraries.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect(),
            })
            .collect();
    }

    /// The fields. `base` is the rest of the definition (the Steam id gives the default saves
    /// folder); `shipped` is the game database's definition, which a default button puts back
    /// field by field. A folder the user asks to open is returned.
    pub(crate) fn ui(
        &mut self,
        ui: &mut Ui,
        base: &GameDef,
        game_dir: &Path,
        shipped: Option<&GameDef>,
    ) -> Option<PathBuf> {
        let shipped = shipped.map(GameForm::new);
        let p = Palette::get(ui.ctx());
        let mut def = base.clone();
        self.apply(&mut def);
        let key = (def.documents_dir.clone(), def.saves_dir.clone());
        if self.preview.as_ref().is_none_or(|v| v.key != key) {
            let (documents, saves) = (def.documents_dir_in(game_dir), def.saves_dir_in(game_dir));
            self.preview = Some(Preview { key, documents, saves });
        }
        let (documents, saves) =
            self.preview.as_ref().map(|v| (v.documents.clone(), v.saves.clone())).unwrap_or_default();
        let mut open = None;

        widgets::section_label(ui, t(k::game_form::FOLDERS));
        ui.label(RichText::new(t(k::game_form::PLACEHOLDERS)).size(11.5).color(p.text3));
        let field =
            Field { label: t(k::game_form::DOCUMENTS), hint: "", default: shipped.as_ref().map(|s| &*s.documents_dir) };
        open = open.or(path_field(ui, &field, &mut self.documents_dir, documents.as_deref()));
        let default_saves = def.saves_template();
        let hint = if self.saves_dir.trim().is_empty() { default_saves.as_str() } else { "" };
        let field = Field { label: t(k::game_form::SAVES), hint, default: shipped.as_ref().map(|s| &*s.saves_dir) };
        open = open.or(path_field(ui, &field, &mut self.saves_dir, saves.as_deref()));
        ui.horizontal(|ui| {
            ui.label(t(k::game_form::SAVE_GLOB));
            ui.add(TextEdit::singleline(&mut self.save_glob).hint_text("001*Slot.bin"));
            if let Some(s) = &shipped {
                default_button(ui, &mut self.save_glob, &s.save_glob);
            }
        });
        if self.valid_save_glob() {
            ui.small(t(k::game_form::SAVE_GLOB_HINT));
        } else {
            ui.colored_label(p.danger, t(k::game_form::INVALID_SAVE_GLOB));
        }
        ui.horizontal(|ui| {
            ui.label(t(k::game_form::SAVE_EXT));
            ui.add(TextEdit::singleline(&mut self.save_ext).hint_text("ess").desired_width(80.0));
            if let Some(s) = &shipped {
                default_button(ui, &mut self.save_ext, &s.save_ext);
            }
        });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            widgets::section_label(ui, t(k::game_form::FORCE_LOAD));
            if let Some(s) = shipped.as_ref().filter(|s| s.force_load != self.force_load) {
                let value = s.force_load.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>().join(", ");
                if default_clicked(ui, &value) {
                    self.force_load.clone_from(&s.force_load);
                }
            }
        });
        ui.label(RichText::new(t(k::game_form::FORCE_LOAD_HINT)).size(11.5).color(p.text3));
        let mut remove = None;
        for (i, (process, libraries)) in self.force_load.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(process).hint_text("*-Win64-Shipping.exe").desired_width(170.0));
                ui.add(
                    TextEdit::multiline(libraries)
                        .hint_text("Game/Binaries/Win64/dinput8.dll")
                        .desired_rows(2)
                        .desired_width((ui.available_width() - 40.0).max(120.0)),
                );
                if ui.add(Button::new("×").small().ghost()).on_hover_text(t(k::game_form::REMOVE)).clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            self.force_load.remove(i);
        }
        if ui.add(Button::new(t(k::game_form::ADD)).small()).clicked() {
            self.force_load.push((String::new(), String::new()));
        }
        open
    }
}

impl App {
    /// The open instance's game definition: folders and force loads. Apply stores it as the
    /// user's own definition of the game.
    pub(super) fn game_tab(&mut self, ui: &mut Ui) {
        let p = Palette::get(ui.ctx());
        let Some(session) = &self.session else {
            ui.label(RichText::new(t(k::settings::OPEN_AN_INSTANCE_TO_SET_ITS_PATHS)).color(p.text3));
            return;
        };
        // Edit the shared definition without copying the instance's loader override.
        let game = self.games.get(&session.instance.game.id).unwrap_or(&session.instance.game);
        ui.label(RichText::new(tf(k::game_form::EDITING, &[("name", &game.name)])).color(p.text2));
        ui.add_space(4.0);
        let shipped = self.games.shipped(&game.id);
        let form = self.game_form.get_or_insert_with(|| GameForm::new(game));
        if let Some(dir) = form.ui(ui, game, &session.instance.config.game_dir, shipped) {
            self.actions.push(Action::Manage(crate::app::Manage::OpenPath(dir)));
        }
        let mut edited = game.clone();
        form.apply(&mut edited);
        let changed = edited != *game;
        let can_apply = changed && form.valid_save_glob();
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(can_apply, egui_glass::Button::new(t(k::settings::APPLY)).primary()).clicked() {
                self.actions.push(Action::SaveGame(Box::new(edited)));
            }
            if ui.add_enabled(changed, egui_glass::Button::new(t(k::settings::REVERT)).ghost()).clicked() {
                self.game_form = None;
            }
            if let Some(shipped) = shipped
                && let Some(form) = &mut self.game_form
            {
                let defaults = GameForm::new(shipped);
                let all = egui_glass::Button::new(t(k::game_form::ALL_DEFAULT)).ghost();
                let response = ui.add_enabled(!form.same_fields(&defaults), all);
                if response.on_hover_text(t(k::game_form::ALL_DEFAULT_HINT)).clicked() {
                    *form = defaults;
                }
            }
        });
    }
}

impl GameForm {
    pub(crate) fn valid_save_glob(&self) -> bool {
        let glob = self.save_glob.trim();
        !glob.contains(['/', '\\']) && moon_glob::Pattern::new(glob).is_ok()
    }

    /// Whether both hold the same values (the folders worked out aside).
    fn same_fields(&self, other: &Self) -> bool {
        (&self.documents_dir, &self.saves_dir, &self.save_ext, &self.save_glob, &self.force_load)
            == (&other.documents_dir, &other.saves_dir, &other.save_ext, &other.save_glob, &other.force_load)
    }
}

/// A "Default" button, when `text` differs from the game database's `default`.
fn default_button(ui: &mut Ui, text: &mut String, default: &str) {
    if text.trim() != default && default_clicked(ui, default) {
        default.clone_into(text);
    }
}

/// A "Default" button whose hover shows the value it puts back.
fn default_clicked(ui: &mut Ui, value: &str) -> bool {
    let value = if value.is_empty() { t(k::game_form::DEFAULT_EMPTY) } else { value };
    ui.add(Button::new(t(k::game_form::DEFAULT)).small().ghost())
        .on_hover_text(tf(k::game_form::DEFAULT_HINT, &[("value", value)]))
        .clicked()
}

/// A path field's label, the text shown while it is empty, and the game database's value.
struct Field<'a> {
    label: &'a str,
    hint: &'a str,
    default: Option<&'a str>,
}

/// A path template with the folder it gives now (green when it exists) and an open button.
fn path_field(ui: &mut Ui, field: &Field<'_>, text: &mut String, now: Option<&Path>) -> Option<PathBuf> {
    let p = Palette::get(ui.ctx());
    let mut open = None;
    let hint = field.hint;
    ui.horizontal(|ui| {
        ui.label(field.label);
        if let Some(default) = field.default {
            default_button(ui, text, default);
        }
    });
    ui.add(TextEdit::singleline(text).hint_text(hint).desired_width(f32::INFINITY));
    ui.horizontal(|ui| match now {
        Some(dir) if dir.is_dir() => {
            ui.label(RichText::new(format!("→ {}", dir.display())).size(11.5).color(p.ok));
            if ui.add(Button::new(t(k::common::OPEN_FOLDER)).small().ghost()).clicked() {
                open = Some(dir.to_path_buf());
            }
        }
        Some(dir) => {
            ui.label(
                RichText::new(tf(k::game_form::MISSING, &[("path", &dir.display().to_string())]))
                    .size(11.5)
                    .color(p.warn),
            );
        }
        None if text.trim().is_empty() && hint.is_empty() => {
            ui.label(RichText::new(t(k::game_form::NONE)).size(11.5).color(p.text3));
        }
        None => {
            ui.label(RichText::new(t(k::game_form::UNRESOLVED)).size(11.5).color(p.warn));
        }
    });
    open
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_round_trip_and_blank_rows_are_dropped() {
        let def = GameDef {
            saves_dir: "%LOCALAPPDATA%/G/Saved/SaveGames/*".into(),
            save_ext: "sav".into(),
            force_load: vec![ForceLoad {
                process: "*-Win64-Shipping.exe".into(),
                libraries: vec!["a.dll".into(), "b.dll".into()],
            }],
            ..GameDef::default()
        };
        let mut form = GameForm::new(&def);
        form.force_load.push((" ".into(), "c.dll".into()));
        form.save_ext = ".sav".into();
        let mut out = GameDef::default();
        form.apply(&mut out);
        assert_eq!(out.saves_dir, def.saves_dir);
        assert_eq!(out.save_ext, "sav", "the dot is dropped");
        assert_eq!(out.force_load, def.force_load, "one library per line; a row without a program is dropped");
    }
}
