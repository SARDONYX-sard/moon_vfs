// SPDX-License-Identifier: GPL-3.0-or-later

//! Edit a Reloaded-II mod's user settings without changing its manifest.

// Reloaded-II (GPL-3.0) https://github.com/Reloaded-Project/Reloaded-II/tree/4523c1bffadd9fb563d0afa3cee1078b440e006f

use egui::{RichText, Ui};
use egui_code_editor::{CodeEditor, CodeEditorState};
use egui_glass::{Button, Palette};
use moon_core::{
    ModId, Session,
    moon_reloaded::settings::{self, Property, SettingsFile},
};
use moon_i18n::{k, t};
use serde_json::Value;

use crate::app::{Action, App, Manage};

#[derive(Debug)]
pub(crate) struct Editor {
    translator: crate::app::translate::Translator,
    pages: Vec<SettingsFile>,
    selected: usize,
    before: Value,
    json: Option<String>,
    state: Box<CodeEditorState>,
    error: Option<String>,
}

pub(crate) fn available(session: &Session, id: ModId) -> bool {
    if !session.instance.game.reloaded {
        return false;
    }
    let manifests = session.reloaded_manifests(id);
    if manifests.is_empty() {
        return false;
    }
    let Some(loader) = session.instance.reloaded_loader() else { return false };
    // The editor opens every manifest together. A broken page prevents opening the package.
    let mut found = false;
    for path in manifests {
        let Ok(has_pages) = settings::has_settings(&loader, &path) else { return false };
        found |= has_pages;
    }
    found
}

impl App {
    pub(crate) fn open_reloaded_settings(&mut self, id: ModId) {
        let Some(session) = self.session.as_ref().filter(|s| s.instance.game.reloaded) else { return };
        match Editor::load(session, id) {
            Ok(editor) => self.reloaded_settings = Some(editor),
            Err(error) => self.error(error),
        }
    }

    pub(super) fn reloaded_settings_window(&mut self) {
        let Some(mut editor) = self.reloaded_settings.take() else { return };
        if self.session.is_none() {
            return;
        }
        let mut open = true;
        egui_glass::GlassWindow::new("reloaded_settings", t(k::mods::RELOADED_SETTINGS)).modal(0.75).show(
            &self.ctx.clone(),
            &mut open,
            |ui| editor.ui(ui, self),
        );
        if open {
            self.reloaded_settings = Some(editor);
        }
    }
}

impl Editor {
    // Execute_Internal opens the configurations for the selected mod.
    // source/Reloaded.Mod.Launcher.Lib/Commands/Mod/ConfigureModCommand.cs:209
    fn load(session: &Session, id: ModId) -> Result<Self, String> {
        let loader = session.instance.reloaded_loader().ok_or_else(|| t(k::mods::RELOADED_MISSING).to_owned())?;
        let mut pages = Vec::new();
        for manifest in session.reloaded_manifests(id) {
            pages.extend(settings::for_mod(&loader, &manifest).map_err(|e| format!("{}: {e}", manifest.display()))?);
        }
        let first = pages.first().ok_or_else(|| t(k::mods::RELOADED_EMPTY).to_owned())?;
        Ok(Self {
            translator: Default::default(),
            before: first.values.clone(),
            pages,
            selected: 0,
            json: None,
            state: Box::default(),
            error: None,
        })
    }

    fn apply_json(&mut self) -> Result<(), String> {
        if let Some(text) = &self.json {
            self.pages[self.selected].edit_json(text).map_err(|e| e.to_string())?;
            self.json = None;
        }
        Ok(())
    }

    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        let p = Palette::get(ui.ctx());
        let page = &self.pages[self.selected];
        let dirty = page.values != self.before
            || self
                .json
                .as_ref()
                .is_some_and(|text| serde_json::to_string_pretty(&self.before).as_ref().ok() != Some(text));
        let mut selected = self.selected;
        ui.horizontal(|ui| {
            if self.pages.len() > 1 {
                ui.add_enabled_ui(!dirty, |ui| {
                    egui::ComboBox::from_id_salt("settings_file").selected_text(&page.title).width(300.0).show_ui(
                        ui,
                        egui_glass::frost::menu_contents(|ui| {
                            for (i, file) in self.pages.iter().enumerate() {
                                ui.selectable_value(&mut selected, i, &file.title);
                            }
                        }),
                    );
                })
                .response
                .on_disabled_hover_text(t(k::mods::RELOADED_SWITCH));
            } else {
                ui.strong(&page.title);
            }
            if let Some(dir) = page.path().parent().filter(|d| d.is_dir())
                && ui.add(Button::new(t(k::common::OPEN_FOLDER)).small()).clicked()
            {
                app.actions.push(Action::Manage(Manage::OpenPath(dir.to_path_buf())));
            }
        });
        if selected != self.selected {
            self.json = None;
            self.selected = selected;
            self.before = self.pages[selected].values.clone();
            self.error = None;
        }
        ui.label(RichText::new(self.pages[selected].path().display().to_string()).small().color(p.text3));
        ui.horizontal(|ui| {
            if ui.add(Button::new(t(k::mods::RELOADED_FIELDS)).selected(self.json.is_none())).clicked() {
                self.error = self.apply_json().err();
            }
            if ui.add(Button::new("JSON").selected(self.json.is_some())).clicked() && self.json.is_none() {
                self.json = serde_json::to_string_pretty(&self.pages[selected].values).ok();
                *self.state = CodeEditorState::default();
            }
            ui.separator();
            if ui.add(Button::new(t(k::common::SAVE)).primary()).clicked() {
                let result = self.apply_json().and_then(|()| self.pages[selected].save().map_err(|e| e.to_string()));
                match result {
                    Ok(()) => {
                        self.before = self.pages[selected].values.clone();
                        self.error = None;
                        app.info(t(k::mods::RELOADED_SAVED));
                    }
                    Err(e) => self.error = Some(e),
                }
            }
            if ui.add_enabled(dirty, Button::new(t(k::settings::REVERT))).clicked() {
                self.pages[selected].values = self.before.clone();
                self.json = None;
                self.error = None;
            }
        });
        if let Some(error) = &self.error {
            ui.colored_label(p.danger, error);
        }
        ui.separator();
        ui.push_id(selected, |ui| {
            if let Some(text) = &mut self.json {
                egui::ScrollArea::both().show(ui, |ui| {
                    CodeEditor::new("config_json", text).show(ui, &mut self.state);
                });
            } else {
                let target = app.settings.auto_translate.then(|| crate::app::translate::target_of(&app.ui_lang()));
                egui::ScrollArea::vertical()
                    .show(ui, |ui| fields(ui, &mut self.pages[selected], &self.translator, target.as_deref()));
            }
        });
    }
}

// Property.Parse supplies labels, categories, descriptions and order.
// source/Reloaded.Mod.Launcher.Lib/Models/Model/Configuration/Native/Schema/Property.cs:91
fn fields(ui: &mut Ui, page: &mut SettingsFile, translator: &crate::app::translate::Translator, target: Option<&str>) {
    if page.properties.is_empty() {
        generic(ui, &mut page.values, &page.descriptions, translator, target);
        return;
    }
    let mut category = None;
    for property in &page.properties {
        if property.category != category {
            category.clone_from(&property.category);
            if let Some(name) = &category {
                ui.heading(name);
            }
        }
        if let Some(value) = page.values.get_mut(&property.name) {
            ui.push_id(&property.name, |ui| {
                let name = property.display_name.as_ref().unwrap_or(&property.name);
                let row = ui.horizontal(|ui| {
                    ui.label(name);
                    field(ui, value, Some(property));
                });
                row.response.on_hover_ui(|ui| {
                    let default = property
                        .default_value
                        .as_ref()
                        .filter(|v| !v.is_null())
                        .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned));
                    tooltip(ui, name, property.description.as_deref(), default.as_deref(), translator, target);
                });
            });
        }
    }
}

// Reloaded.Mod.Launcher/Theme/Default/R-II/Controls.xaml: PropertyGridTooltip
fn tooltip(
    ui: &mut Ui,
    name: &str,
    description: Option<&str>,
    default: Option<&str>,
    translator: &crate::app::translate::Translator,
    target: Option<&str>,
) {
    use crate::app::translate::Translation;
    ui.set_max_width(420.0);
    ui.strong(name);
    if let Some(description) = description.filter(|s| !s.trim().is_empty()) {
        let mut translated = None;
        if let Some(target) = target {
            match translator.get(description, target) {
                Some(Translation::Done(text)) => translated = Some(text),
                Some(Translation::Failed(_)) => {}
                state => {
                    if state.is_none() {
                        let ctx = ui.ctx().clone();
                        translator.request(description, target, move || ctx.request_repaint());
                    }
                    ui.spinner();
                }
            }
        }
        ui.label(translated.as_deref().unwrap_or(description));
    }
    if let Some(value) = default {
        ui.small(moon_i18n::tf(k::mods::RELOADED_DEFAULT, &[("value", value)]));
    }
}

fn generic(
    ui: &mut Ui,
    value: &mut Value,
    descriptions: &rustc_hash::FxHashMap<String, settings::Help>,
    translator: &crate::app::translate::Translator,
    target: Option<&str>,
) {
    match value {
        Value::Object(map) => {
            for (name, child) in map {
                ui.push_id(name, |ui| {
                    let help = descriptions.get(name);
                    let title = help.and_then(|h| h.display_name.as_deref()).unwrap_or(name);
                    let response = if child.is_object() || child.is_array() {
                        ui.collapsing(title, |ui| generic(ui, child, descriptions, translator, target)).header_response
                    } else {
                        ui.horizontal(|ui| {
                            ui.label(title);
                            field(ui, child, None);
                        })
                        .response
                    };
                    if let Some(h) = help {
                        response.on_hover_ui(|ui| {
                            tooltip(ui, title, h.description.as_deref(), h.default.as_deref(), translator, target);
                        });
                    }
                });
            }
        }
        Value::Array(array) => {
            for (index, child) in array.iter_mut().enumerate() {
                ui.collapsing(index.to_string(), |ui| generic(ui, child, descriptions, translator, target));
            }
        }
        _ => field(ui, value, None),
    }
}

fn field(ui: &mut Ui, value: &mut Value, property: Option<&Property>) {
    match value {
        Value::Bool(on) => {
            ui.checkbox(on, "");
        }
        Value::String(text) => {
            // source/Reloaded.Mod.Template/templates/native/ConfigSchema.json:50 (Enums accept strings and labelled choices.)
            if let Some(p) = property.filter(|p| !p.values.is_empty()) {
                let label = p
                    .values
                    .iter()
                    .map(|v| v.names())
                    .find(|(name, _)| name == text)
                    .map_or(text.as_str(), |(_, label)| label);
                egui::ComboBox::from_id_salt("choice").selected_text(label).show_ui(ui, |ui| {
                    for (name, label) in p.values.iter().map(|v| v.names()) {
                        ui.selectable_value(text, name.to_owned(), label);
                    }
                });
            } else {
                ui.text_edit_singleline(text);
                // source/Reloaded.Mod.Template/templates/native/ConfigSchema.json:64 (A file picker supplements the string field.)
                if let Some(p) = property.filter(|p| p.file_picker.is_some() || p.folder_picker.is_some())
                    && ui.add(Button::new(t(k::common::BROWSE)).small()).clicked()
                {
                    let dialog = rfd::FileDialog::new();
                    let path = if p.folder_picker.is_some() { dialog.pick_folder() } else { dialog.pick_file() };
                    if let Some(path) = path {
                        *text = path.display().to_string();
                    }
                }
            }
        }
        Value::Number(n) => {
            if let Some(mut number) = n.as_f64() {
                let integer = property.map_or_else(|| !n.is_f64(), Property::is_integer);
                // source/Reloaded.Mod.Template/templates/native/ConfigSchema.json:24 (Slider bounds and step size.)
                let response = if let Some(slider) = property.and_then(|p| p.slider.as_ref()) {
                    let step = slider.small_change.unwrap_or(if integer { 1.0 } else { 0.01 });
                    ui.add(egui::Slider::new(&mut number, slider.minimum..=slider.maximum).step_by(step))
                } else {
                    ui.add(egui::DragValue::new(&mut number).speed(if integer { 1.0 } else { 0.1 }))
                };
                if response.changed() {
                    #[expect(clippy::cast_possible_truncation, reason = "Rounded integer setting")]
                    let edited = if integer { Value::from(number.round() as i64) } else { Value::from(number) };
                    *value = edited;
                }
            }
        }
        _ => {
            ui.weak("JSON");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use moon_core::{AppHome, GameRegistry, Instance, InstanceConfig, ModKind, ModList};
    use std::fs;

    #[test]
    fn managed_field_hover_shows_help_without_changing_the_json() {
        let ctx = egui::Context::default();
        let translator = Default::default();
        let mut value = serde_json::json!({"Notify": false});
        let mut descriptions = rustc_hash::FxHashMap::default();
        descriptions.insert(
            "Notify".into(),
            settings::Help {
                display_name: Some("Notification tone".into()),
                description: Some("Change the sound".into()),
                default: Some("true".into()),
            },
        );
        let mut labels = Vec::new();
        for frame in 0..8 {
            let input = egui::RawInput {
                time: Some(f64::from(frame) * 0.25),
                events: if frame == 1 { vec![egui::Event::PointerMoved(egui::pos2(20.0, 12.0))] } else { vec![] },
                ..Default::default()
            };
            let output = ctx.run_ui(input, |ui| generic(ui, &mut value, &descriptions, &translator, None));
            for shape in &output.shapes {
                if let egui::Shape::Text(text) = &shape.shape {
                    labels.push(text.galley.text().to_owned());
                }
            }
            output.drop_without_applying_deltas();
        }
        assert!(labels.iter().any(|label| label == "Notification tone"));
        assert!(labels.iter().any(|label| label == "Change the sound"), "{labels:?}");
        assert!(labels.iter().any(|label| label.ends_with("true")));
        assert_eq!(value, serde_json::json!({"Notify": false}));
    }

    #[test]
    fn editor_uses_the_selected_mod_id_and_reports_invalid_json() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join("home")).unwrap();
        let mut config = InstanceConfig::new("persona5royal", tmp.path());
        let loader = tmp.path().join("Reloaded");
        fs::create_dir_all(loader.join("Loader")).unwrap();
        config.loader_dir = Some(loader.clone());
        let instance = Instance::create(&home, &GameRegistry::default(), "Settings", config).unwrap();
        let dir = instance.mods_dir().join("Costume");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("ModConfig.json"), r#"{"ModId":"p5r.costume"}"#).unwrap();
        let user = loader.join("User/Mods/p5r.costume");
        fs::create_dir_all(&user).unwrap();
        let path = user.join("Config.json");
        let mut list = ModList::new();
        list.push("Costume", false, ModKind::Regular);
        instance.create_profile("Default", list).unwrap();
        let mut session = Session::open(instance, "Default").unwrap();
        session.rescan_all();
        let id = session.mods().find("Costume").unwrap().id;
        let ctx = egui::Context::default();
        let menu = |session: &Session| {
            let output = ctx.run_ui(Default::default(), |ui| {
                crate::ui::mod_menu::row(
                    ui,
                    session,
                    &moon_grid::Selection::default(),
                    id,
                    &[],
                    available(session, id),
                );
            });
            let visible = output.shapes.iter().any(|shape| {
                matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.text() == t(k::mods::RELOADED_SETTINGS))
            });
            output.drop_without_applying_deltas();
            visible
        };
        let mut registry = crate::plugin_api::Registry::default();
        registry.register(&crate::builtin::Builtin);
        let column = registry.column("reloaded_settings").unwrap();
        assert!(column.applies(&session));
        let click = |session: &Session| {
            use egui::{Event, Modifiers, PointerButton, pos2};
            let ctx = egui::Context::default();
            let pos = pos2(12.0, 12.0);
            let row = crate::plugin_api::RowCtx {
                entry: session.mods().get(id).unwrap(),
                priority: 0,
                session,
                collapsed: false,
                configurable: available(session, id),
            };
            let mut action = None;
            for events in [
                vec![Event::PointerMoved(pos)],
                vec![
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: Modifiers::NONE,
                    },
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: false,
                        modifiers: Modifiers::NONE,
                    },
                ],
            ] {
                ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
                    action = column.cell(ui, &row);
                })
                .drop_without_applying_deltas();
            }
            action
        };
        assert!(!menu(&session), "a manifest alone has no settings");
        assert_eq!(click(&session), None);
        fs::write(&path, r#"{"Enabled":false,"Names":["A"],"Volume":10}"#).unwrap();
        assert!(menu(&session));
        assert_eq!(click(&session), Some(crate::plugin_api::RowAction::ReloadedSettings(id)));
        session.instance.game.reloaded = false;
        assert!(!column.applies(&session));
        assert!(!menu(&session));
        session.instance.game.reloaded = true;
        let mut editor = Editor::load(&session, id).unwrap();
        assert_eq!(editor.pages[0].path(), path);
        egui::Context::default()
            .run_ui(Default::default(), |ui| fields(ui, &mut editor.pages[0], &editor.translator, None))
            .drop_without_applying_deltas();
        editor.json = Some("{".into());
        assert!(editor.apply_json().is_err());
        assert_eq!(editor.pages[0].values["Enabled"], false);
        editor.json = Some(r#"{"Enabled":true}"#.into());
        editor.apply_json().unwrap();
        editor.pages[0].save().unwrap();
        assert_eq!(Editor::load(&session, id).unwrap().pages[0].values["Enabled"], true);
    }
}
