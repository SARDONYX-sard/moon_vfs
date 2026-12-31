//! Ask once for each new plugin permission. The user can revise the decision in Settings.

use std::collections::BTreeSet;

use egui::{RichText, Ui};
use egui_glass::{Button, Palette};
use moon_i18n::{k, t, tf};
use moon_lua::{
    Reach,
    permission::{self, Verb},
};

use crate::app::{
    App,
    lua::{LuaPlugins, Stored},
};

/// What a permission allows, in the UI language.
pub(crate) fn describe(permission: &str) -> String {
    let Some((verb, scope)) = permission::split(permission) else { return permission.to_owned() };
    match (verb, scope) {
        (Verb::Read, scope) if scope == Reach::Installed.scope() => t(k::plugins::PERM_READ_INSTALLED).to_owned(),
        (Verb::Read, scope) if scope == Reach::All.scope() => t(k::plugins::PERM_READ_ALL).to_owned(),
        (Verb::Read, _) => t(k::plugins::PERM_READ).to_owned(),
        (Verb::Write, scope) if scope == Reach::Installed.scope() => t(k::plugins::PERM_WRITE_INSTALLED).to_owned(),
        (Verb::Write, scope) if scope == Reach::All.scope() => t(k::plugins::PERM_WRITE_ALL).to_owned(),
        (Verb::Write, _) => t(k::plugins::PERM_WRITE).to_owned(),
        (Verb::Redirect, path) => tf(k::plugins::PERM_REDIRECT, &[("path", path)]),
        (Verb::Launch, "args") => t(k::plugins::PERM_LAUNCH_ARGS).to_owned(),
        (Verb::Launch, "env") => t(k::plugins::PERM_LAUNCH_ENV).to_owned(),
        (Verb::Launch, _) => t(k::plugins::PERM_LAUNCH_CWD).to_owned(),
        (Verb::Load, path) => tf(k::plugins::PERM_LOAD, &[("path", path)]),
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
        if new.is_empty() {
            lua.permission_asks.pop_front();
            self.ctx.request_repaint();
            return;
        }
        if let Some(allow) = permission_prompt(&self.ctx, &id, &name, &new) {
            answer(&mut lua.stored, &lua.host, &id, &new, allow);
            lua.permission_asks.pop_front();
            self.save_lua();
        }
    }
}

fn permission_prompt(ctx: &egui::Context, plugin: &str, name: &str, permissions: &[String]) -> Option<bool> {
    // Settings itself is modal. Keep this prompt above it even when both open in one frame.
    let id = egui::Id::unique(("lua_permissions", plugin));
    let layer = egui::Modal::default_area(id).layer();
    ctx.move_to_top(layer);
    // egui compares modal layers using the previous pass's order map.
    if !ctx.memory(|m| m.areas().visible_last_frame(&layer)) {
        ctx.request_discard("Register the plugin prompt above the settings modal");
    }
    egui_glass::GlassWindow::prompt(ctx, id, |ui| {
        let p = Palette::get(ctx);
        ui.set_width(440.0_f32.min((ctx.content_rect().width() - 52.0).max(1.0)));
        ui.strong(t(k::plugins::PERMISSION_TITLE));
        ui.separator();
        ui.label(tf(k::plugins::ASKS_FOR, &[("plugin", name)]));
        for permission in permissions {
            ui.label(format!("  • {}", describe(permission)));
        }
        ui.add_space(4.0);
        ui.label(RichText::new(t(k::plugins::PERMISSION_HINT)).small().color(p.text3));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.add(Button::new(t(k::plugins::ALLOW)).primary()).clicked() {
                Some(true)
            } else if ui.add(Button::new(t(k::plugins::DENY))).clicked() {
                Some(false)
            } else {
                None
            }
        })
        .inner
    })
    .inner
}

#[test]
fn permission_prompt_takes_modal_focus_from_settings_and_returns_it() {
    let ctx = egui::Context::default();
    let frame = |ask: bool| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0))),
                ..Default::default()
            },
            |_| {
                egui_glass::GlassWindow::new("settings", "Settings").modal(0.8).show(&ctx, &mut true, |_| {});
                if ask {
                    assert_eq!(permission_prompt(&ctx, "test", "Test", &[permission::WRITE_TARGET_MOD.into()]), None);
                }
            },
        )
        .drop_without_applying_deltas();
        ctx.memory(|m| m.top_modal_layer()).unwrap()
    };
    let settings = frame(false);
    let prompt = egui::Modal::default_area(egui::Id::unique(("lua_permissions", "test"))).layer();
    for _ in 0..3 {
        assert_eq!(frame(true), prompt);
    }
    assert_eq!(ctx.layer_id_at(egui::pos2(450.0, 300.0)), Some(prompt));
    assert_eq!(frame(false), settings);
}
