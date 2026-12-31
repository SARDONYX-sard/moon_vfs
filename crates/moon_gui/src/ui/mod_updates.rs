//! The list of mod updates to confirm: what goes in, and whether it replaces the old files or
//! goes over them. Mods whose file cannot be told get a link to their page instead.

use egui::{Align, Layout, RichText, ScrollArea, Ui};
use egui_glass::{Button, Palette, widgets};
use moon_i18n::{k, t, tf};
use moon_nexus::{Plan, Reason};

use crate::app::{
    App,
    mod_updates::{Planned, Plans, Update, files_url},
};

struct Row {
    picked: bool,
    version: String,
    update: Update,
}

struct ManualRow {
    name: String,
    nexus_id: u64,
    reason: Reason,
}

pub(crate) struct UpdateWindow {
    instance: String,
    game: String,
    rows: Vec<Row>,
    manual: Vec<ManualRow>,
    /// Downloads need no click on the site.
    premium: bool,
    /// This program opens the site's `nxm://` links.
    handler: bool,
}

impl std::fmt::Debug for UpdateWindow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UpdateWindow").field("instance", &self.instance).finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Stay,
    Start,
    Cancel,
    Register,
}

impl UpdateWindow {
    pub(crate) fn new(plans: Plans, premium: bool, handler: bool) -> Self {
        let (mut rows, mut manual) = (Vec::new(), Vec::new());
        for Planned { name, nexus_id, version, plan } in plans.mods {
            match plan {
                Plan::Current => {}
                Plan::File { file, merge } => {
                    rows.push(Row { picked: true, version, update: Update { name, nexus_id, file, merge } });
                }
                Plan::Manual(reason) => manual.push(ManualRow { name, nexus_id, reason }),
            }
        }
        Self { instance: plans.instance, game: plans.game, rows, manual, premium, handler }
    }

    fn ui(&mut self, ui: &mut Ui) -> Choice {
        let p = Palette::get(ui.ctx());
        let mut choice = Choice::Stay;
        let height = (ui.ctx().content_rect().height() * 0.5).max(160.0);
        ui.scope(|ui| {
            // A thin bar with room of its own: the floating one lies over the links at the right.
            let mut bar = egui::style::ScrollStyle::solid();
            bar.bar_width = 6.0;
            bar.bar_inner_margin = 8.0;
            ui.spacing_mut().scroll = bar;
            // Only up and down: long names are cut, so that the links are always in view.
            ScrollArea::vertical().id_salt("mod_updates").max_height(height).show(ui, |ui| {
                for (i, row) in self.rows.iter_mut().enumerate() {
                    row.ui(ui, i, &p);
                    ui.add_space(4.0);
                }
                if !self.manual.is_empty() {
                    widgets::section_label(ui, t(k::mod_updates::BY_HAND));
                    for row in &self.manual {
                        let link = files_url(&self.game, row.nexus_id, None);
                        line(
                            ui,
                            |ui| {
                                ui.hyperlink_to(t(k::mod_updates::OPEN_PAGE), link);
                                ui.label(RichText::new(reason(row.reason)).small().color(p.text3));
                            },
                            |ui| ui.label(&row.name),
                        );
                    }
                }
            });
        });

        ui.add_space(6.0);
        if !self.rows.is_empty() {
            ui.label(RichText::new(t(k::mod_updates::RECYCLE_NOTE)).small().color(p.text3));
            if !self.premium {
                ui.label(RichText::new(t(k::mod_updates::FREE_NOTE)).small().color(p.text2));
                if !self.handler {
                    ui.horizontal(|ui| {
                        let text = tf(k::mod_updates::NO_HANDLER, &[("app", crate::APP_NAME)]);
                        ui.label(RichText::new(text).small().color(p.warn));
                        if ui.add(Button::new(t(k::mod_updates::REGISTER)).small()).clicked() {
                            choice = Choice::Register;
                        }
                    });
                }
            }
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let count = self.rows.iter().filter(|r| r.picked).count();
            let label = tf(k::mod_updates::START, &[("n", &count.to_string())]);
            if !self.rows.is_empty() && ui.add_enabled(count > 0, Button::new(&label).primary()).clicked() {
                choice = Choice::Start;
            }
            if ui.add(Button::new(t(k::common::CANCEL)).ghost()).clicked() {
                choice = Choice::Cancel;
            }
        });
        choice
    }

    fn updates(self) -> Vec<Update> {
        self.rows.into_iter().filter(|r| r.picked).map(|r| r.update).collect()
    }
}

impl Row {
    fn ui(&mut self, ui: &mut Ui, index: usize, p: &Palette) {
        let Update { name, file, merge, .. } = &mut self.update;
        line(
            ui,
            |ui| {
                let mut chosen = usize::from(*merge);
                let labels = [t(k::dialog::REPLACE), t(k::dialog::MERGE)];
                if widgets::segmented(ui, &format!("mod_update_{index}"), &mut chosen, &labels, true).changed() {
                    *merge = chosen == 1;
                }
            },
            |ui| widgets::checkbox(ui, &mut self.picked, name.as_str()).on_hover_text(name.as_str()),
        );
        let size = file.size_kb as f64 / 1024.0;
        let detail = format!("{} → {} · {} ({size:.1} MB)", self.version, file.version, file.name);
        ui.add(egui::Label::new(RichText::new(detail).small().color(p.text2)).truncate());
    }
}

/// A line of the list: `right` at the right edge (its first widget outermost), and `name` cut to
/// the room left.
fn line(ui: &mut Ui, right: impl FnOnce(&mut Ui), name: impl FnOnce(&mut Ui) -> egui::Response) {
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            right(ui);
            ui.add_space(8.0);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                name(ui);
            });
        });
    });
}

fn reason(reason: Reason) -> &'static str {
    t(match reason {
        Reason::SeveralFiles => k::mod_updates::SEVERAL_FILES,
        Reason::UnknownFile => k::mod_updates::UNKNOWN_FILE,
        Reason::NoSuccessor => k::mod_updates::NO_SUCCESSOR,
        Reason::NoPage => k::mod_updates::NO_PAGE,
    })
}

impl App {
    pub(super) fn mod_updates_window(&mut self) {
        let Some(mut window) = self.updates.window.take() else { return };
        // The list is about the mods of the instance it was made for.
        if self.session.as_ref().is_none_or(|s| s.instance.name() != window.instance) {
            return;
        }
        let mut open = true;
        let choice = egui_glass::GlassWindow::new("mod_updates", t(k::mod_updates::TITLE))
            .size(820.0, 0.0)
            .show(&self.ctx, &mut open, |ui| window.ui(ui))
            .unwrap_or(Choice::Stay);
        match choice {
            Choice::Start => {
                let (instance, game) = (window.instance.clone(), window.game.clone());
                self.start_updates(&instance, &game, window.updates());
                return;
            }
            Choice::Cancel => return,
            Choice::Register => {
                self.register_nxm_handler();
                self.nexus.handler = None;
                window.handler = std::env::current_exe().is_ok_and(|exe| moon_nexus::handler::is_registered(&exe));
            }
            Choice::Stay => {}
        }
        if open {
            self.updates.window = Some(window);
        }
    }
}

#[cfg(test)]
mod tests {
    use moon_nexus::FileInfo;

    use super::*;

    #[test]
    fn only_picked_updates_start_and_the_list_draws() {
        let mods = [
            ("A", Plan::File { file: Box::new(FileInfo { file_id: 1, ..FileInfo::default() }), merge: false }),
            ("B", Plan::File { file: Box::new(FileInfo { file_id: 2, ..FileInfo::default() }), merge: true }),
            ("C", Plan::Current),
            ("D", Plan::Manual(Reason::NoSuccessor)),
        ];
        let mods = mods.map(|(name, plan)| Planned { name: name.into(), nexus_id: 1, version: "1".into(), plan });
        let plans = Plans { instance: "I".into(), game: "skyrim".into(), mods: mods.into() };
        let mut window = UpdateWindow::new(plans, false, false);
        assert_eq!((window.rows.len(), window.manual.len()), (2, 1));

        let ctx = egui::Context::default();
        for _ in 0..2 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                assert!(window.ui(ui) == Choice::Stay);
            });
            output.textures_delta.clear();
        }

        // Long names are cut: nothing is wider than the window, the links least of all.
        let long = "とても長い Mod の名前 ".repeat(20);
        window.rows[0].update.name.clone_from(&long);
        window.manual[0].name = long;
        let ctx = egui::Context::default();
        let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(820.0, 600.0)));
        for _ in 0..3 {
            let output = ctx.run_ui(egui::RawInput { screen_rect, ..Default::default() }, |ui| {
                window.ui(ui);
            });
            let mut link = false;
            for shape in &output.shapes {
                if let egui::Shape::Text(text) = &shape.shape {
                    let right = text.visual_bounding_rect().right();
                    assert!(right <= 820.0, "{right}: {}", text.galley.text());
                    link |= text.galley.text() == t(k::mod_updates::OPEN_PAGE);
                }
            }
            assert!(link);
            output.drop_without_applying_deltas();
        }

        window.rows[0].picked = false;
        let updates = window.updates();
        assert_eq!(updates.len(), 1);
        assert!(updates[0].name == "B" && updates[0].merge);
    }
}
