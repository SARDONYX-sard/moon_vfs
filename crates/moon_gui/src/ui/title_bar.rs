//! The window's own title bar (traffic lights or caption buttons) and the toolbar below it.

use egui::{Align, Layout, Margin, RichText};
use egui_glass::{Palette, WindowControls, chrome};

use crate::app::App;

impl App {
    pub(super) fn title_bar(&mut self, ui: &mut egui::Ui) {
        let p = Palette::get(&self.ctx);
        let title_bottom = if self.settings.custom_title_bar {
            let mac = self.settings.window_controls == WindowControls::Mac;
            let title = egui::Panel::top("title_bar")
                .exact_size(34.0)
                .show_separator_line(false)
                .frame(egui::Frame::NONE.inner_margin(Margin { left: if mac { 14 } else { 12 }, ..Margin::ZERO }))
                .show(ui, |ui| {
                    let ui = &mut chrome::frame_ui(ui, ui.max_rect());
                    // Everything but the buttons moves the window: labels sense nothing.
                    chrome::drag_region(ui, ui.max_rect());
                    ui.horizontal_centered(|ui| {
                        if mac {
                            chrome::traffic_lights(ui);
                            ui.add_space(12.0);
                        }
                        // The program's icon (the executable's artwork) before its name.
                        let icon = egui::include_image!("../../../../assets/icon.png");
                        ui.add(egui::Image::new(icon).fit_to_exact_size(egui::vec2(16.0, 16.0)));
                        ui.add(egui::Label::new(RichText::new(crate::APP_NAME).strong().size(12.5)).selectable(false));
                        // The version where it is always seen, so bug reports carry it.
                        let version = concat!("v", env!("CARGO_PKG_VERSION"));
                        ui.add(egui::Label::new(RichText::new(version).size(10.5).color(p.text3)).selectable(false));
                        let sub = self.session.as_ref().map_or_else(String::new, |s| {
                            format!("{} · {} · {}", s.instance.name(), s.instance.game.name, s.profile.name)
                        });
                        ui.add(
                            egui::Label::new(RichText::new(sub).size(11.5).color(p.text2)).selectable(false).truncate(),
                        );
                        if !mac {
                            ui.with_layout(Layout::right_to_left(Align::Min), chrome::caption_buttons);
                        }
                    });
                });
            Some(title.response.rect.bottom())
        } else {
            None
        };
        chrome::set_client_area(&self.ctx, title_bottom);
        egui::Panel::top("menu_bar")
            .show_separator_line(false)
            .frame(egui::Frame::NONE.inner_margin(Margin::symmetric(8, 2)))
            .show(ui, |ui| self.menu_bar(ui));
        if !self.settings.show_toolbar {
            return;
        }
        egui::Panel::top("toolbar")
            .exact_size(46.0)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.inner_margin(Margin::symmetric(12, 0)))
            .show(ui, |ui| {
                chrome::drag_region(ui, ui.max_rect());
                ui.horizontal_centered(|ui| self.toolbar(ui));
            });
    }
}
