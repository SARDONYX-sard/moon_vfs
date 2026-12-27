//! While an instance opens (its mods are scanned on a job; a slow drive can take seconds),
//! the window shows its layout with grey placeholders instead of an empty or frozen one:
//!
//! ```text
//!  ◌ Opening Skyrim…                           │ ▭▭▭▭▭▭▭▭▭  ▭▭▭
//!  ▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭ │ ▭▭▭▭▭▭▭▭▭▭▭▭▭▭
//!  ▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭        ▭▭▭▭▭▭▭▭▭▭ │ ▭▭▭▭▭▭▭▭▭
//! ```

use egui::{Color32, CornerRadius, Margin, Ui, vec2};
use egui_glass::Palette;
use moon_i18n::{k, tf};

use crate::app::App;

/// Placeholder rows: enough to fill a tall window; the clip hides the rest.
const ROWS: usize = 40;

impl App {
    /// The side panel's placeholder, as wide as the panel was last drawn. A panel of its own:
    /// sharing the side panel's id, its first frames (the window not at its size yet) clamped
    /// and saved the user's width.
    pub(super) fn side_skeleton(&self, ui: &mut Ui) {
        let p = Palette::get(&self.ctx);
        let available = ui.available_width();
        let width = self.settings.side_width.unwrap_or(available * 0.38);
        egui::Panel::right("side_skeleton")
            .resizable(false)
            .exact_size(width.min(available * 0.6))
            .frame(egui::Frame::NONE.fill(p.fill).inner_margin(Margin::symmetric(10, 8)))
            .show(ui, |ui| {
                let shade = shade(ui, &p);
                for (i, width) in [0.7, 0.95, 0.6, 0.85, 0.5].into_iter().enumerate() {
                    bar(ui, shade, ui.available_width() * width, if i == 0 { 28.0 } else { 18.0 });
                }
            });
    }

    /// The mod pane's placeholder: what is opening, then rows shaped like the mod list's.
    pub(super) fn mod_pane_skeleton(&self, ui: &mut Ui, name: &str) {
        let p = Palette::get(&self.ctx);
        ui.horizontal(|ui| {
            // How far the scan is; nothing is known yet of what comes before it.
            if let Some((task, others)) = self.jobs.tasks.working() {
                super::task_line::show(ui, &task, others, ui.available_width());
            } else {
                ui.add(egui::Spinner::new());
                ui.label(egui::RichText::new(tf(k::status::SCANNING, &[("name", name)])).color(p.text2));
            }
        });
        ui.add_space(6.0);
        let shade = shade(ui, &p);
        let width = ui.available_width();
        for i in 0..ROWS {
            ui.horizontal(|ui| {
                // Uneven names, as a real list has; the same every frame.
                let name = 0.35 + 0.25 * (i.saturating_mul(7).rem_euclid(11) as f32 / 10.0);
                bar(ui, shade, 16.0, 16.0);
                bar(ui, shade, width * name, 16.0);
                ui.add_space(width * (0.55 - name).max(0.05));
                bar(ui, shade, width * 0.2, 16.0);
            });
        }
    }
}

/// The placeholder colour, pulsing slowly so the wait reads as work in progress.
fn shade(ui: &Ui, p: &Palette) -> Color32 {
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
    let time = ui.input(|i| i.time) as f32;
    let pulse = 0.5 + 0.5 * (time * 3.0).sin();
    p.text3.gamma_multiply(0.12 + 0.10 * pulse)
}

fn bar(ui: &mut Ui, color: Color32, width: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width.max(4.0), height), egui::Sense::hover());
    ui.painter().rect_filled(rect.shrink2(vec2(0.0, 2.0)), CornerRadius::same(4), color);
}
