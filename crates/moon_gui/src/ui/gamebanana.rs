// SPDX-License-Identifier: GPL-3.0-or-later

//! The mod site window (File › Download mods from GameBanana / CurseForge): a game's mods,
//! searched and listed on the left, the picked one previewed on the right (pictures, details,
//! files), as Reloaded-II's "Download Mods". A file's Download button fetches it into the
//! downloads folder; the install dialog follows.

use egui::{Align, Layout, RichText, ScrollArea, TextEdit, Ui, Vec2};
use egui_glass::{Button, Palette};
use moon_i18n::{k, t, tf};

use crate::app::{
    App,
    gamebanana::{Banana, Picture, lock},
    translate::Translation,
};

const THUMB: Vec2 = Vec2::new(88.0, 50.0);

impl App {
    pub(super) fn gamebanana_window(&mut self) {
        self.poll_gamebanana();
        let Some(banana) = &mut self.gamebanana else { return };
        if let Some(error) = banana.take_found() {
            self.status = None;
            self.error(error);
            return;
        }
        let target = crate::app::translate::target_of(&self.ui_lang());
        let Some(banana) = &mut self.gamebanana else { return };
        banana.target = target;
        let mut open = true;
        let ctx = self.ctx.clone();
        let title = match banana.site {
            crate::app::gamebanana::Site::GameBanana(_) => t(k::gamebanana::TITLE),
            crate::app::gamebanana::Site::CurseForge { .. } => t(k::gamebanana::TITLE_CURSEFORGE),
        };
        egui_glass::GlassWindow::new("gamebanana", title)
            .size(1100.0, 0.0)
            .tall()
            .show(&ctx, &mut open, |ui| window(ui, &ctx, banana));
        if !open {
            self.gamebanana = None;
        }
    }
}

fn window(ui: &mut Ui, ctx: &egui::Context, banana: &mut Banana) {
    let searching = lock(&banana.shared).searching;
    ui.horizontal(|ui| {
        let edit = TextEdit::singleline(&mut banana.query)
            .hint_text(t(k::gamebanana::SEARCH_HINT))
            .desired_width(ui.available_width() - 120.0);
        let response = ui.add(edit);
        let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if (ui.add_enabled(!searching, Button::new(t(k::gamebanana::SEARCH)).primary()).clicked() || enter)
            && !searching
        {
            banana.search(ctx, false);
        }
        if searching {
            ui.spinner();
        }
    });
    ui.add_space(6.0);
    downloads(ui, banana);
    let height = ui.available_height();
    ui.columns(2, |cols| {
        cols[0].set_min_height(height);
        list(&mut cols[0], ctx, banana, searching);
        if let Some(index) = banana.selected.filter(|&i| i < banana.mods.len()) {
            preview(&mut cols[1], ctx, banana, index);
        } else {
            cols[1].weak(t(k::gamebanana::PICK));
        }
    });
}

fn list(ui: &mut Ui, ctx: &egui::Context, banana: &mut Banana, searching: bool) {
    let p = Palette::get(ui.ctx());
    let mut picked = None;
    ScrollArea::vertical().id_salt("gb_list").auto_shrink([false, false]).show(ui, |ui| {
        if banana.mods.is_empty() && !searching {
            ui.weak(t(k::gamebanana::NOTHING));
        }
        for (i, m) in banana.mods.iter().enumerate() {
            let selected = banana.selected == Some(i);
            let response = ui
                .horizontal(|ui| {
                    thumbnail(ui, ctx, banana, m.images.first().map(|(thumb, _)| thumb.as_str()), THUMB);
                    ui.vertical(|ui| {
                        let name = RichText::new(&m.name).strong();
                        ui.add(egui::Label::new(if selected { name.color(p.accent) } else { name }).truncate());
                        ui.weak(format!("{}  ♥ {}  ⬇ {}", m.author, m.likes, m.downloads));
                    });
                })
                .response
                .interact(egui::Sense::click());
            if response.clicked() {
                picked = Some(i);
            }
            ui.separator();
        }
        if !banana.mods.is_empty() && ui.add_enabled(!searching, Button::new(t(k::gamebanana::MORE)).small()).clicked()
        {
            banana.search(ctx, true);
        }
    });
    if let Some(i) = picked {
        banana.selected = Some(i);
        banana.picture = 0;
    }
}

fn thumbnail(ui: &mut Ui, ctx: &egui::Context, banana: &Banana, url: Option<&str>, size: Vec2) {
    match url.map(|u| (u, banana.picture(ctx, u))) {
        Some((url, Picture::Ready)) => {
            ui.add(egui::Image::new(url.to_owned()).fit_to_exact_size(size).corner_radius(4.0));
        }
        Some((_, Picture::Loading)) => {
            ui.allocate_ui(size, |ui| ui.centered_and_justified(|ui| ui.spinner()));
        }
        _ => {
            ui.allocate_ui(size, |ui| ui.centered_and_justified(|ui| ui.weak(t(k::gamebanana::NO_PICTURE))));
        }
    }
}

fn preview(ui: &mut Ui, ctx: &egui::Context, banana: &mut Banana, index: usize) {
    let m = banana.mods[index].clone();
    ScrollArea::vertical().id_salt("gb_preview").auto_shrink([false, false]).show(ui, |ui| {
        let width = ui.available_width();
        let big = m.images.get(banana.picture).or(m.images.first()).map(|(_, full)| full.as_str());
        thumbnail(ui, ctx, banana, big, Vec2::new(width, width * 9.0 / 16.0));
        if m.images.len() > 1 {
            ScrollArea::horizontal().id_salt("gb_strip").show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (i, (thumb, _)) in m.images.iter().enumerate() {
                        let response = ui.scope(|ui| thumbnail(ui, ctx, banana, Some(thumb), THUMB)).response;
                        if response.interact(egui::Sense::click()).clicked() {
                            banana.picture = i;
                        }
                    }
                });
            });
        }
        ui.add_space(6.0);
        ui.heading(&m.name);
        ui.horizontal(|ui| {
            ui.weak(tf(k::gamebanana::BY, &[("author", &m.author)]));
            ui.weak(format!("♥ {}  ⬇ {}  👁 {}", m.likes, m.downloads, m.views));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !m.page.is_empty() && ui.add(Button::new(t(k::gamebanana::OPEN_PAGE)).small()).clicked() {
                    let _ = open::that_detached(&m.page);
                }
            });
        });
        ui.add_space(6.0);
        egui_glass::widgets::section_label(ui, t(k::gamebanana::FILES));
        for file in &m.files {
            ui.horizontal(|ui| {
                if ui.add(Button::new(t(k::gamebanana::DOWNLOAD)).small().primary()).clicked() {
                    banana.download(ctx, file);
                }
                ui.label(&file.name);
                if file.reloaded {
                    // A brand name: not translated.
                    ui.weak("Reloaded-II");
                }
                ui.weak(size_text(file.size));
                if !file.description.is_empty() {
                    ui.weak(&file.description);
                }
            });
        }
        ui.add_space(6.0);
        egui_glass::widgets::section_label(ui, t(k::gamebanana::DESCRIPTION));
        description(ui, ctx, banana, &m.text);
    });
}

/// A mod's description in the UI's language (asked for when shown), its original under a
/// button below.
fn description(ui: &mut Ui, ctx: &egui::Context, banana: &mut Banana, text: &str) {
    if text.trim().is_empty() {
        return;
    }
    let translation = banana.translator.get(text, &banana.target);
    match &translation {
        Some(Translation::Done(translated)) if translated.trim() != text.trim() => {
            ui.label(translated);
            ui.add_space(4.0);
            let label = if banana.show_original { k::gamebanana::HIDE_ORIGINAL } else { k::gamebanana::SHOW_ORIGINAL };
            if ui.add(Button::new(t(label)).small().ghost()).clicked() {
                banana.show_original = !banana.show_original;
            }
            if banana.show_original {
                ui.add_space(4.0);
                ui.label(text);
            }
            return;
        }
        // Already in the UI's language.
        Some(Translation::Done(_)) => {}
        None => {
            let ctx = ctx.clone();
            banana.translator.request(text, &banana.target, move || ctx.request_repaint());
            ui.weak(t(k::gamebanana::TRANSLATING));
        }
        Some(Translation::Pending) => {
            ui.weak(t(k::gamebanana::TRANSLATING));
        }
        Some(Translation::Failed(error)) => {
            ui.horizontal(|ui| {
                ui.weak(tf(k::gamebanana::TRANSLATE_FAILED, &[("error", error)]));
                if ui.add(Button::new(t(k::gamebanana::RETRY)).small()).clicked() {
                    let ctx = ctx.clone();
                    banana.translator.request(text, &banana.target, move || ctx.request_repaint());
                }
            });
        }
    }
    ui.label(text);
}

fn downloads(ui: &mut Ui, banana: &Banana) {
    let shared = lock(&banana.shared);
    let running: Vec<_> = shared.downloads.iter().filter(|d| d.result.as_ref().is_none_or(Result::is_err)).collect();
    for d in running {
        ui.horizontal(|ui| match &d.result {
            None => {
                let fraction = if d.total > 0 { d.done as f32 / d.total as f32 } else { 0.0 };
                ui.add(egui::ProgressBar::new(fraction.min(1.0)).desired_width(220.0).show_percentage());
                ui.label(tf(k::gamebanana::DOWNLOADING, &[("name", &d.name)]));
            }
            Some(Err(e)) => {
                ui.colored_label(Palette::get(ui.ctx()).warn, format!("{}: {e}", d.name));
            }
            Some(Ok(_)) => {}
        });
    }
}

fn size_text(bytes: u64) -> String {
    match bytes {
        0 => String::new(),
        b if b < 1024 * 1024 => format!("{:.0} KiB", b as f64 / 1024.0),
        b => format!("{:.1} MiB", b as f64 / (1024.0 * 1024.0)),
    }
}
