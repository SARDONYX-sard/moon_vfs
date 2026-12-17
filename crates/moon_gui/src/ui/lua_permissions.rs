//! Permissions of Lua plugins (`ctx.unsafe`): asked once when a plugin that wants new ones
//! loads, changed later in Settings › Plugins. Code outside the sandbox runs only with the
//! user's yes.
//!
//! ```text
//!  Plugin permissions
//!  Game tuning asks for:
//!   • Change the CPUs and the priority of programs Moon VFS started
//!  Outside the sandbox: allow only what you expect this plugin to do.
//!                                          [Allow] [Deny]
//! ```

use std::collections::BTreeSet;

use egui::{RichText, Ui};
use egui_glass::{Button, Palette};
use moon_i18n::{k, t, tf};

use crate::app::{
    App,
    lua::{LuaPlugins, Stored},
};

/// What a permission allows, in the UI language.
pub(crate) fn describe(permission: &str) -> String {
    match permission {
        "process" => tf(k::plugins::PERM_PROCESS, &[("app", crate::APP_NAME)]),
        moon_lua::MOD_FILES_READ => t(k::plugins::PERM_MOD_FILES_READ).to_owned(),
        moon_lua::MOD_FILES_WRITE => t(k::plugins::PERM_MOD_FILES_WRITE).to_owned(),
        other => other.to_owned(),
    }
}

impl LuaPlugins {
    /// Queue the plugins turned on that ask for permissions the user has not answered yet.
    pub(crate) fn queue_permission_asks(&mut self) {
        for info in self.plugins.iter().filter(|p| p.enabled).filter_map(|p| p.info.as_ref()) {
            let asked = self.stored.asked.get(&info.id);
            let new = info.permissions.iter().any(|p| !asked.is_some_and(|a| a.contains(p)));
            if new && !self.permission_asks.contains(&info.id) {
                self.permission_asks.push_back(info.id.clone());
            }
        }
    }
}

/// Allow or refuse `permissions` of plugin `id`, and tell the plugin thread.
fn answer(stored: &mut Stored, host: &moon_lua::Host, id: &str, permissions: &[String], allow: bool) {
    stored.asked.entry(id.to_owned()).or_default().extend(permissions.iter().cloned());
    let granted = stored.granted.entry(id.to_owned()).or_default();
    for p in permissions {
        if allow {
            granted.insert(p.clone());
        } else {
            granted.remove(p);
        }
    }
    host.set_granted(id.to_owned(), granted.clone());
}

/// The permission switches of a plugin's card in Settings › Plugins; true when one changed.
pub(crate) fn switches(ui: &mut Ui, stored: &mut Stored, host: &moon_lua::Host, id: &str, asks: &[String]) -> bool {
    if asks.is_empty() {
        return false;
    }
    let mut changed = false;
    ui.label(RichText::new(t(k::plugins::PERMISSIONS)).small().strong());
    let granted: BTreeSet<String> = stored.granted.get(id).cloned().unwrap_or_default();
    for permission in asks {
        let mut on = granted.contains(permission);
        if ui.add(crate::ui::Switch::new(&mut on, describe(permission))).changed() {
            answer(stored, host, id, std::slice::from_ref(permission), on);
            changed = true;
        }
    }
    changed
}

impl App {
    pub(super) fn lua_permission_window(&mut self) {
        let lang = self.ui_lang();
        let Some(lua) = &mut self.lua else { return };
        let Some(id) = lua.permission_asks.front().cloned() else { return };
        let Some(plugin) = lua.plugins.iter().find(|p| p.info.as_ref().is_some_and(|i| i.id == id)) else {
            lua.permission_asks.pop_front();
            return;
        };
        let Some(info) = &plugin.info else { return };
        let asked = lua.stored.asked.get(&id).cloned().unwrap_or_default();
        let new: Vec<String> = info.permissions.iter().filter(|p| !asked.contains(*p)).cloned().collect();
        let name = plugin.locales.label(&lang, &info.name);
        let mut allowed = None;
        egui_glass::GlassWindow::new("lua_permissions", t(k::plugins::PERMISSION_TITLE)).size(440.0, 0.0).show(
            &self.ctx,
            &mut true,
            |ui: &mut Ui| {
                let p = Palette::get(ui.ctx());
                ui.label(tf(k::plugins::ASKS_FOR, &[("plugin", &name)]));
                for permission in &new {
                    ui.label(format!("  • {}", describe(permission)));
                }
                ui.add_space(4.0);
                ui.label(RichText::new(t(k::plugins::PERMISSION_HINT)).small().color(p.text3));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.add(Button::new(t(k::plugins::ALLOW)).primary()).clicked() {
                        allowed = Some(true);
                    }
                    if ui.add(Button::new(t(k::plugins::DENY))).clicked() {
                        allowed = Some(false);
                    }
                });
            },
        );
        if let Some(allow) = allowed {
            answer(&mut lua.stored, &lua.host, &id, &new, allow);
            lua.permission_asks.pop_front();
            self.save_lua();
        }
    }
}
