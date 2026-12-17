//! The theme editor, as xbolt's (after d-merge's): pick a theme to start from, change its
//! colors with a live preview, save it under a name in `<home>/themes`.
//!
//! ```text
//! ┌─ Edit theme ───────────────────────────────────┐
//! │  Preset:  [ocean           ▼] [Load] [⟳] [📁]  │
//! │  Save as: [my_ocean        ] [Save]             │
//! │  Status:  Saved "my_ocean".                     │
//! ├────────────────────────────────────────────────┤
//! │  ▼ Accents    accent [■] #0a84ff                │
//! │  ▶ Text                                         │
//! └────────────────────────────────────────────────┘
//! ```
//!
//! Closing without saving restores the selected theme.

use std::path::Path;

use crate::ui::Switch;
use egui::{RichText, Ui};
use egui_glass::{Backdrop, Button, PRESETS, Palette, chrome, palette};
use moon_i18n::{k, t, tf};

use crate::app::App;

/// Width of the editor's window, in points.
const EDITOR_W: f32 = 420.0;

pub(crate) struct ThemeEditor {
    /// Built-in and user themes.
    names: crate::ui::theme_list::Themes,
    selected: usize,
    editing: Palette,
    save_name: String,
    /// A message, and whether it is an error.
    status: (String, bool),
    /// Where the window opens: beside the main window (set once, so the user can move it).
    pos: Option<egui::Pos2>,
}

impl ThemeEditor {
    pub(crate) fn new(current: &str, palette: Palette, dir: &Path) -> Self {
        let names = names(dir);
        let selected = names.iter().position(|(n, _)| n == current).unwrap_or(0);
        let save_name = own_name(current);
        Self { names, selected, editing: palette, save_name, status: (String::new(), false), pos: None }
    }

    fn load(&mut self, ctx: &egui::Context, dir: &Path) {
        let Some((name, _)) = self.names.get(self.selected).cloned() else { return };
        match palette::load(&name, dir) {
            Ok((light, dark)) => {
                self.editing = if ctx.theme() == egui::Theme::Dark { dark } else { light };
                self.save_name = own_name(&name);
                self.status = (tf(k::theme_editor::LOADED, &[("name", &name)]), false);
            }
            Err(e) => self.status = (e, true),
        }
    }
}

fn names(dir: &Path) -> crate::ui::theme_list::Themes {
    crate::ui::theme_list::list(dir)
}

/// A built-in theme is saved as a copy (`my_ocean`); a user theme under its own name.
fn own_name(theme: &str) -> String {
    if PRESETS.contains(&theme) { format!("my_{theme}") } else { theme.to_owned() }
}

impl App {
    pub(crate) fn open_theme_editor(&mut self) {
        let palette = Palette::get(&self.ctx);
        let mut editor = ThemeEditor::new(&self.settings.theme, palette, &self.home.themes_dir());
        // Right of the main window if the screen has room there, else left of it.
        editor.pos = self.ctx.input(|i| {
            let main = i.viewport().outer_rect?;
            let screen = i.viewport().monitor_size?;
            let right = main.right() + 8.0;
            Some(if right + EDITOR_W <= screen.x {
                egui::pos2(right, main.top())
            } else {
                egui::pos2((main.left() - EDITOR_W - 8.0).max(0.0), main.top())
            })
        });
        self.theme_editor = Some(Box::new(editor));
    }

    /// The editor in a window of its own (an OS window where the platform has them): moved
    /// anywhere, beside the main window, while the preview shows in the main window.
    pub(super) fn theme_editor_window(&mut self, image: Option<(&egui::TextureHandle, f32)>) {
        let Some(mut ed) = self.theme_editor.take() else { return };
        let before = ed.editing;
        let mut open = true;
        let mut saved = None;
        let dir = self.home.themes_dir();
        let mut builder = egui::ViewportBuilder::default()
            .with_title(format!("{} — {}", crate::APP_NAME, t(k::theme_editor::TITLE)))
            .with_inner_size([EDITOR_W, 620.0])
            .with_min_inner_size([320.0, 360.0])
            .with_transparent(self.settings.transparent)
            .with_resizable(true);
        if let Some(pos) = ed.pos {
            builder = builder.with_position(pos);
        }
        let surface = chrome::Surface {
            // The OS backdrop belongs to the main window only.
            backdrop: if self.settings.backdrop.is_os() { Backdrop::Wallpaper } else { self.settings.backdrop },
            transparent: self.settings.transparent,
            custom_frame: false,
            image,
        };
        let id = egui::ViewportId::from_hash_of("theme_editor");
        self.ctx.clone().show_viewport_immediate(id, builder, |ui, _class| {
            let ctx = ui.ctx().clone();
            chrome::paint_window(&ctx, &surface);
            egui::CentralPanel::no_frame().show(ui, |ui| {
                egui::Frame::NONE.inner_margin(14).show(ui, |ui| saved = editor_ui(ui, &mut ed, &dir));
            });
            if ctx.input(|i| i.viewport().close_requested()) {
                open = false;
            }
        });
        if ed.editing != before {
            // Live preview.
            Palette::install(&self.ctx, ed.editing, ed.editing, self.settings.glass_opacity);
        }
        if let Some(name) = saved {
            // The editor stays open; the saved theme becomes the selected one.
            self.settings.theme = name;
            self.theme_names.clear();
            self.actions.push(crate::app::Action::SaveSettings);
        }
        if open {
            self.theme_editor = Some(ed);
        } else {
            // Back to the selected theme.
            self.reapply_theme();
        }
    }
}

/// The editor's contents. Returns the name of a theme just saved.
fn editor_ui(ui: &mut Ui, ed: &mut ThemeEditor, dir: &Path) -> Option<String> {
    let p = Palette::get(ui.ctx());
    let mut saved = None;
    egui::Grid::new("theme_editor_head").num_columns(2).spacing([8.0, 8.0]).show(ui, |ui| {
        ui.label(t(k::theme_editor::PRESET));
        ui.horizontal(|ui| {
            let mut sel = ed.selected;
            egui::ComboBox::from_id_salt("theme_editor_preset")
                .width(160.0)
                .selected_text(
                    ed.names.get(sel).map_or_else(String::new, |(n, _)| crate::ui::theme_list::label(&ed.names, n)),
                )
                .show_ui(
                    ui,
                    egui_glass::frost::menu_contents(|ui| {
                        let current = ed.names.get(sel).map_or("", |(n, _)| n.as_str()).to_owned();
                        if let Some(name) = crate::ui::theme_list::entries(ui, &ed.names, &current) {
                            sel = ed.names.iter().position(|(n, _)| *n == name).unwrap_or(sel);
                        }
                    }),
                );
            let changed = sel != ed.selected;
            ed.selected = sel;
            if changed || ui.add(Button::new(t(k::theme_editor::LOAD)).small()).clicked() {
                ed.load(ui.ctx(), dir);
            }
            if ui.add(Button::new("⟳").small().ghost()).on_hover_text(t(k::theme_editor::RELOAD)).clicked() {
                let current = ed.names.get(ed.selected).map(|(n, _)| n.clone());
                ed.names = names(dir);
                ed.selected = current.and_then(|c| ed.names.iter().position(|(n, _)| *n == c)).unwrap_or(0);
            }
            let folder = crate::ui::icons::small(crate::ui::icons::Icon::Folder);
            if ui.add(folder).on_hover_text(dir.display().to_string()).clicked()
                && let Err(e) = std::fs::create_dir_all(dir).and_then(|()| open::that_detached(dir))
            {
                ed.status = (e.to_string(), true);
            }
        });
        ui.end_row();

        ui.label(t(k::theme_editor::SAVE_AS));
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut ed.save_name).desired_width(160.0));
            if ui.add(Button::new(t(k::theme_editor::SAVE)).small().primary()).clicked() {
                saved = save(ed, dir);
            }
        });
        ui.end_row();

        ui.label(t(k::theme_editor::STATUS));
        let color = if ed.status.1 { p.danger } else { p.ok };
        ui.label(RichText::new(&ed.status.0).color(color));
        ui.end_row();
    });
    ui.separator();
    // Fills the window: its height is the user's, not the content's.
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.add(Switch::new(&mut ed.editing.dark, t(k::theme_editor::DARK)));
        ui.add_space(4.0);
        egui::CollapsingHeader::new("Glass material").default_open(true).show(ui, |ui| {
            ui.add(egui::Slider::new(&mut ed.editing.panel_blur, 0.0..=32.0).text("Panel blur"));
            ui.add(egui::Slider::new(&mut ed.editing.window_blur, 0.0..=32.0).text("Window blur"));
            ui.add(egui::Slider::new(&mut ed.editing.panel_opacity, 0.0..=1.0).text("Panel opacity"));
            ui.add(egui::Slider::new(&mut ed.editing.menu_blur, 0.0..=32.0).text("Menu blur"));
            ui.add(egui::Slider::new(&mut ed.editing.menu_opacity, 0.0..=1.0).text("Menu opacity"));
            ui.add(egui::Slider::new(&mut ed.editing.menu_radius, 0..=18).text("Menu radius"));
        });
        let mut colors = ed.editing.colors_mut();
        for (at, (title, fields)) in Palette::GROUPS.iter().enumerate() {
            egui::CollapsingHeader::new(*title).default_open(at == 0).show(ui, |ui| {
                egui::Grid::new(("theme_group", at)).num_columns(3).spacing([12.0, 4.0]).show(ui, |ui| {
                    for (name, doc, c) in colors.iter_mut().filter(|(n, _, _)| fields.contains(n)) {
                        ui.label(*name).on_hover_text(*doc);
                        ui.color_edit_button_srgba(c);
                        ui.label(RichText::new(Palette::hex(**c)).monospace().size(11.5).color(p.text2));
                        ui.end_row();
                    }
                });
            });
            ui.add_space(2.0);
        }
    });
    saved
}

/// Save under the typed name; the name of the saved theme.
fn save(ed: &mut ThemeEditor, dir: &Path) -> Option<String> {
    let name = ed.save_name.trim().to_owned();
    if name.is_empty() || PRESETS.contains(&name.as_str()) || name == "system" {
        ed.status = (t(k::theme_editor::NAME_TAKEN).to_owned(), true);
        return None;
    }
    match palette::save(&ed.editing, dir, &name) {
        Ok(_) => {
            ed.names = names(dir);
            ed.selected = ed.names.iter().position(|(n, _)| *n == name).unwrap_or(0);
            ed.status = (tf(k::theme_editor::SAVED, &[("name", &name)]), false);
            Some(name)
        }
        Err(e) => {
            ed.status = (e, true);
            None
        }
    }
}
