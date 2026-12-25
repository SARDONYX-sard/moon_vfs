//! Applying the theme and the window backdrop when the settings change.
//!
//! Installing a style or a backdrop every frame would be wasteful (and backdrops flicker), so
//! the last applied values are remembered and compared first.

use egui_glass::{Backdrop, Palette, chrome, palette};

use super::App;

/// Translations of the user, below the home: `<language>.json`.
pub(crate) const LOCALES_DIR: &str = "locales";

#[derive(Debug, Default)]
pub(super) struct Applied {
    theme: Option<(String, u32)>,
    backdrop: Option<(Backdrop, bool)>,
    language: Option<String>,
}

impl App {
    /// Where translations are looked for: the user's first, then (in a debug build) the
    /// source tree's, so editing `locales/ja.json` shows in a running build.
    pub(crate) fn locale_dirs(&self) -> Vec<std::path::PathBuf> {
        let mut dirs = vec![self.home.root().join(LOCALES_DIR)];
        dirs.extend(moon_i18n::DEV_DIR.map(std::path::PathBuf::from));
        dirs
    }

    pub(super) fn apply_display(&mut self, frame: &eframe::Frame) {
        if self.applied.language.as_deref() != Some(self.settings.language.as_str()) {
            let lang = self.settings.language.clone();
            let code = if lang == "system" { moon_i18n::system_language() } else { lang.clone() };
            if let Err(e) = moon_i18n::load(&self.locale_dirs(), &code) {
                self.error(e);
            }
            self.applied.language = Some(lang);
        }
        // A translator's edit shows while the program runs.
        match moon_i18n::reload_if_changed() {
            Some(Err(e)) => self.error(e),
            Some(Ok(())) => self.ctx.request_repaint(),
            None => {}
        }
        if moon_i18n::watching() {
            self.ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
        // A zoom scales text, rows and buttons alike, so a layout made at 1.0 stays balanced.
        let scale = self.settings.ui_scale.clamp(0.75, 2.0);
        if self.ctx.zoom_factor() != scale {
            self.ctx.set_zoom_factor(scale);
        }
        crate::ui::list_style::set_stripe(&self.ctx, self.settings.list_stripe);
        let opacity = self.settings.glass_opacity.to_bits();
        // Compare by reference: no per-frame clone of the theme name.
        let changed = self.applied.theme.as_ref().is_none_or(|(t, o)| *t != self.settings.theme || *o != opacity);
        if changed {
            let theme = (self.settings.theme.clone(), opacity);
            let (light, dark) = match palette::load(&theme.0, &self.home.themes_dir()) {
                Ok(pair) => pair,
                Err(e) => {
                    self.error(e);
                    (Palette::light(), Palette::dark())
                }
            };
            Palette::install(&self.ctx, light, dark, self.settings.glass_opacity);
            self.applied.theme = Some(theme);
        }

        self.apply_backdrop(frame);
    }

    /// Install the selected theme again (after the theme editor's preview).
    pub(crate) fn reapply_theme(&mut self) {
        self.applied.theme = None;
    }

    /// The background picture, read when its path changed; `None` when there is none or it
    /// does not read (the error is shown once, and the path cleared).
    pub(crate) fn background_texture(&mut self) -> Option<egui::TextureHandle> {
        // Turned off: nothing drawn, the texture kept for turning it back on.
        if !self.settings.background_enabled {
            return None;
        }
        let path = self.settings.background_image.trim();
        if path.is_empty() {
            self.background = None;
            return None;
        }
        let p = Palette::get(&self.ctx);
        let strengths = [p.window_blur, p.panel_blur, p.menu_blur].map(|v| v.clamp(0.0, 32.0));
        let key = strengths.map(f32::to_bits);
        if self.background.as_ref().is_none_or(|(p, k, ..)| p != path || *k != key) {
            let path = path.to_owned();
            match image::open(&path) {
                Ok(img) => {
                    let preview = img.thumbnail(640, 640);
                    let make_blur = |strength: f32| {
                        let rgba = preview.blur(strength).to_rgba8();
                        let image = egui::ColorImage::from_rgba_unmultiplied(
                            [rgba.width() as usize, rgba.height() as usize],
                            rgba.as_raw(),
                        );
                        self.ctx.load_texture("background_frost", image, egui::TextureOptions::LINEAR)
                    };
                    let window = make_blur(strengths[0]);
                    let panel = make_blur(strengths[1]);
                    let menu = make_blur(strengths[2]);
                    let img = img.to_rgba8();
                    let size = [img.width() as usize, img.height() as usize];
                    let image = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
                    let texture = self.ctx.load_texture("background", image, egui::TextureOptions::LINEAR);
                    self.background = Some((path, key, texture, window, panel, menu));
                }
                Err(e) => {
                    self.error(format!("{path}: {e}"));
                    self.settings.background_image.clear();
                    return None;
                }
            }
        }
        self.background.as_ref().map(|(_, _, t, ..)| t.clone())
    }

    fn apply_backdrop(&mut self, frame: &eframe::Frame) {
        let p = Palette::get(&self.ctx);
        let want = (self.settings.backdrop, p.dark);
        if self.applied.backdrop == Some(want) {
            return;
        }
        let was_os = self.applied.backdrop.is_some_and(|(b, _)| b.is_os());
        self.applied.backdrop = Some(want);
        if !want.0.is_os() && !was_os {
            return;
        }
        if want.0.is_os() && !self.settings.transparent {
            self.error("OS backdrops need a transparent window (Settings), then a restart.");
            return;
        }
        if let Err(e) = chrome::apply_backdrop(frame, want.0, &p) {
            self.error(format!("backdrop {}: {e}", want.0.label()));
        }
    }
}
