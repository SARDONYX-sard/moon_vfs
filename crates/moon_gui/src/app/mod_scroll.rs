//! Where the mod list of each instance is scrolled to, kept with the settings, so that an
//! instance opens at the place it was left.
//!
//! By instance, not by profile: profiles order the same mods, and staying in place over a switch
//! lets them be compared.

use super::App;

impl App {
    /// Before the grid is drawn: go to the kept place if another instance is shown than before.
    pub(crate) fn restore_mod_scroll(&mut self) {
        let Some(name) = self.session.as_ref().map(|s| s.instance.name()) else { return };
        if self.scrolled_instance != name {
            name.clone_into(&mut self.scrolled_instance);
            self.rows.restore_scroll(self.settings.mod_scroll.get(name).copied().unwrap_or(0.0));
        }
    }

    /// After the grid is drawn: keep its place (written with the settings, on exit at the latest).
    pub(crate) fn track_mod_scroll(&mut self) {
        let offset = self.rows.scroll_offset();
        // Every frame: the name is only copied for a new instance.
        if let Some(kept) = self.settings.mod_scroll.get_mut(&self.scrolled_instance) {
            *kept = offset;
        } else if !self.scrolled_instance.is_empty() {
            self.settings.mod_scroll.insert(self.scrolled_instance.clone(), offset);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use eframe::App as _;
    use egui::{RawInput, Rect, vec2};
    use moon_core::{AppHome, GameRegistry, Instance, InstanceConfig};

    use super::*;
    use crate::settings::GuiSettings;

    fn start(root: &std::path::Path) -> App {
        let home = AppHome::open(root.join("home")).unwrap();
        let (settings, error) = GuiSettings::load(&home);
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        App::new(&cc, home, settings, Default::default(), error)
    }

    /// Draw until instance `name` is open and its list is at rest.
    fn settle(app: &mut App, name: &str) {
        let mut frame = eframe::Frame::_new_kittest();
        let mut at_rest = 0_u32;
        for _ in 0..1000 {
            let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1200.0, 700.0));
            let input = RawInput { screen_rect: Some(screen), ..Default::default() };
            let ctx = app.ctx.clone();
            ctx.run_ui(input, |ui| {
                app.logic(&ctx, &mut frame);
                app.ui(ui, &mut frame);
            })
            .drop_without_applying_deltas();
            if app.session.as_ref().is_some_and(|s| s.instance.name() == name) {
                at_rest = at_rest.saturating_add(1);
                if at_rest == 20 {
                    return;
                }
            } else {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        panic!("{name} does not open");
    }

    #[test]
    fn each_instance_opens_where_its_list_was_left() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join("home")).unwrap();
        for name in ["A", "B"] {
            let root = tmp.path().join(name);
            std::fs::create_dir_all(root.join("game/Data")).unwrap();
            let mut config = InstanceConfig::new("skyrimse", root.join("game"));
            config.base_dir = Some(root.join("base"));
            let instance = Instance::create(&home, &GameRegistry::default(), name, config).unwrap();
            for i in 0..200 {
                std::fs::create_dir_all(instance.mods_dir().join(format!("Mod {i:03}"))).unwrap();
            }
        }
        // The language is global: another one would change the texts other tests look for.
        let settings = GuiSettings { last_instance: Some("A".into()), language: "en".into(), ..Default::default() };
        settings.save(&home).unwrap();
        drop(home);

        let mut app = start(tmp.path());
        settle(&mut app, "A");
        app.rows.restore_scroll(1234.0);
        settle(&mut app, "A");
        assert_eq!(app.rows.scroll_offset(), 1234.0);

        app.open_instance("B");
        settle(&mut app, "B");
        assert_eq!(app.rows.scroll_offset(), 0.0);
        app.rows.restore_scroll(500.0);
        settle(&mut app, "B");

        app.open_instance("A");
        settle(&mut app, "A");
        assert_eq!(app.rows.scroll_offset(), 1234.0);
        app.on_exit(None);
        drop(app);

        let mut app = start(tmp.path());
        settle(&mut app, "A");
        assert_eq!(app.rows.scroll_offset(), 1234.0);

        // Mods were removed meanwhile: at the end, not below it.
        app.settings.mod_scroll.insert("B".into(), 1e6);
        app.open_instance("B");
        settle(&mut app, "B");
        let end = app.rows.scroll_offset();
        assert!(end > 1000.0 && end < 200.0 * crate::ui::grid::ROW_H, "{end}");
    }
}
