//! Settings › Plugins: the Lua plugin folders, each turned on or off, with its declared
//! settings; Reload and the plugins folder.
//!
//! The settings are drawn here from the plugin's declaration: a plugin never draws UI.

use crate::ui::Switch;
use egui::{RichText, Ui};
use egui_glass::{Button, Palette, widgets};
use moon_i18n::{k, t};
use moon_lua::{Field, FieldKind, Value, Values};

use crate::app::{Action, App, Manage};

impl App {
    pub(crate) fn lua_tab(&mut self, ui: &mut Ui) {
        let p = Palette::get(ui.ctx());
        ui.horizontal(|ui| {
            if ui.add(Button::new(t(k::plugins::OPEN_FOLDER)).small()).clicked() {
                // Made here, on request: no folder appears in the home unasked.
                let dir = self.plugins_dir();
                // With the editor definitions, so the folder opens ready for LuaLS.
                match std::fs::create_dir_all(&dir).and_then(|()| moon_lua::api::write_types(&dir)) {
                    Ok(()) => self.actions.push(Action::Manage(Manage::OpenPath(dir))),
                    Err(e) => self.error(format!("{}: {e}", dir.display())),
                }
            }
            if ui.add(Button::new(t(k::plugins::RELOAD)).small().ghost()).clicked() {
                self.save_lua();
            }
        });
        ui.label(RichText::new(t(k::plugins::TRUST_HINT)).small().color(p.text3));
        ui.add_space(6.0);
        let Some(lua) = &mut self.lua else { return };
        if lua.plugins.is_empty() {
            ui.label(RichText::new(t(k::plugins::NONE)).color(p.text3));
            return;
        }
        let mut reload = false;
        let lang = self.ui_lang();
        let Some(lua) = &mut self.lua else { return };
        for plugin in &lua.plugins {
            let tr = |s: &str| plugin.locales.label(&lang, s);
            widgets::card(ui, |ui| {
                let mut on = plugin.enabled;
                let name = plugin.info.as_ref().map_or_else(|| plugin.folder.clone(), |i| tr(&i.name));
                ui.horizontal(|ui| {
                    if ui.add(Switch::new(&mut on, RichText::new(name).strong())).changed() {
                        if on {
                            lua.stored.enabled.insert(plugin.folder.clone());
                        } else {
                            lua.stored.enabled.remove(&plugin.folder);
                        }
                        reload = true;
                    }
                    if let Some(info) = &plugin.info {
                        let needs = format!("moon_vfs {}", info.moon_version);
                        let by = [info.version.as_str(), needs.as_str(), info.author.as_str(), info.license.as_str()]
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join(" · ");
                        ui.label(RichText::new(by).small().color(p.text3));
                    }
                });
                if let Some(info) = plugin.info.as_ref().filter(|i| !i.description.is_empty()) {
                    ui.label(RichText::new(tr(&info.description)).small());
                }
                if let Some(error) = &plugin.error {
                    ui.colored_label(p.danger, error);
                }
                let Some(info) = &plugin.info else { return };
                if super::lua_permissions::switches(ui, &mut lua.stored, &lua.host, &info.id, &info.permissions) {
                    // Saved without a reload: the plugin thread has the new grant already.
                    let _ = self.home.store().put(moon_core::home::ns::SETTINGS, "lua_plugins", &lua.stored);
                    // But the libraries of the games it adds are taken when the plugins load.
                    reload |= !info.game_db.is_empty();
                }
                if info.settings.is_empty() {
                    return;
                }
                let values = lua.stored.settings.entry(info.id.clone()).or_default();
                let mut changed = false;
                for field in &info.settings {
                    let field = moon_lua::Field { label: tr(&field.label), ..field.clone() };
                    changed |= field_ui(ui, &field, values);
                }
                if changed {
                    lua.host.set_settings(info.id.clone(), values.clone());
                    // Saved without a reload: the next call reads them.
                    let _ = self.home.store().put(moon_core::home::ns::SETTINGS, "lua_plugins", &lua.stored);
                }
            });
            ui.add_space(4.0);
        }
        if reload {
            self.save_lua();
        }
    }
}

/// One declared setting; returns whether it changed.
pub(super) fn field_ui(ui: &mut Ui, field: &Field, values: &mut Values) -> bool {
    let value = values.entry(field.id.clone()).or_insert_with(|| field.default.clone());
    let mut changed = false;
    ui.horizontal(|ui| match (&field.kind, value) {
        (FieldKind::Bool, Value::Bool(b)) => changed = ui.add(Switch::new(b, field.label.as_str())).changed(),
        (FieldKind::Text, Value::Text(s)) => {
            ui.label(&field.label);
            changed = ui.text_edit_singleline(s).changed();
        }
        (FieldKind::Number { min, max }, Value::Number(n)) => {
            ui.label(&field.label);
            let range = min.unwrap_or(f64::MIN)..=max.unwrap_or(f64::MAX);
            changed = ui.add(egui::DragValue::new(n).range(range)).changed();
        }
        (FieldKind::Choice(choices), Value::Text(s)) => {
            ui.label(&field.label);
            egui::ComboBox::from_id_salt(("lua_setting", &field.id)).selected_text(s.as_str()).show_ui(
                ui,
                egui_glass::frost::menu_contents(|ui| {
                    for c in choices {
                        changed |= ui.selectable_value(s, c.clone(), c).changed();
                    }
                }),
            );
        }
        // A stored value of another kind (the plugin changed the setting's kind): reset.
        (_, value) => {
            *value = field.default.clone();
            changed = true;
        }
    });
    changed
}
