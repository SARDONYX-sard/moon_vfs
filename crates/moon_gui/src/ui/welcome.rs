//! The screen without an open instance: pick one, or create one in the ways a user may start
//! (a Steam game, an MO2 instance, any game folder). MO2 users find their instances here
//! directly: moving from MO2 is the first thing most of them do.

use std::path::PathBuf;

use egui::{Id, RichText, Ui};
use egui_glass::{Button, Palette, widgets};
use moon_core::{Instance, mo2::instances::FoundInstance};
use moon_i18n::{k, t, tf};

use crate::{
    app::{Action, App},
    ui::{
        exe_icons,
        new_game::{NewGame, Next, pick_mo2_folder},
    },
};

const COLUMN: f32 = 560.0;
/// The MO2 list's height before it scrolls: about six instances.
const MO2_LIST: f32 = 240.0;

impl App {
    pub(super) fn welcome(&mut self, ui: &mut Ui, p: &Palette) {
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.welcome_column(ui, p));
    }

    /// A centered column of [`COLUMN`] width.
    fn welcome_column(&mut self, ui: &mut Ui, p: &Palette) {
        let margin = ((ui.available_width() - COLUMN) / 2.0).max(0.0);
        ui.add_space(ui.available_height() * 0.06);
        ui.horizontal_top(|ui| {
            ui.add_space(margin);
            ui.vertical(|ui| {
                ui.set_width(COLUMN.min(ui.available_width()));
                title(ui);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(t(k::instances::PICK_AN_INSTANCE_OR_ADD_A_GAME)).color(p.text2));
                });
                ui.add_space(18.0);
                widgets::card(ui, |ui| {
                    widgets::section_label(ui, t(k::instances::INSTANCES));
                    if self.instances.is_empty() {
                        ui.label(RichText::new(t(k::instances::NONE_YET)).color(p.text3));
                    }
                    for name in self.instances.clone() {
                        let icon = self.instance_icon(ui.ctx(), &name);
                        if widgets::nav_item_icon(ui, false, icon, &name, "", None).clicked() {
                            self.actions.push(Action::OpenInstance(name));
                        }
                    }
                });
                ui.add_space(10.0);
                self.mo2_card(ui, p);
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.add(Button::new(t(k::instances::ADD_GAME)).primary()).clicked() {
                        self.new_game = Some(NewGame::start());
                    }
                    if ui.add(Button::new(t(k::common::DETECT_SUPPORTED_GAMES))).clicked() {
                        self.actions.push(Action::DetectSupportedGames);
                    }
                    if ui.add(Button::new(t(k::instances::IMPORT_MO2_GAME_PLUGINS))).clicked() {
                        self.actions.push(Action::ImportMo2Games);
                    }
                });
            });
        });
    }

    /// MO2's instances not imported yet, each opened as it is in one click, and the whole
    /// setup at once.
    fn mo2_card(&mut self, ui: &mut Ui, p: &Palette) {
        // Read once and kept: listing reads every instance's ini.
        let found: Vec<FoundInstance> = ui.data_mut(|d| {
            d.get_temp_mut_or_insert_with(Id::unique("welcome_mo2"), moon_core::mo2::instances::known_instances).clone()
        });
        let missing: Vec<&FoundInstance> =
            found.iter().filter(|f| !self.instances.iter().any(|i| i.eq_ignore_ascii_case(&f.name))).collect();
        let mut next: Option<Next> = None;
        widgets::card(ui, |ui| {
            widgets::section_label(ui, t(k::instances::MOVE_FROM_MOD_ORGANIZER_2));
            let note = "Mods, downloads and overwrite are used in place (nothing copied); profiles, \
                        backups and settings are imported.";
            ui.label(RichText::new(note).small().color(p.text3));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let all =
                    Button::new(tf(k::instances::IMPORT_ALL_MO2_N, &[("n", &missing.len().to_string())])).primary();
                if ui.add_enabled(!missing.is_empty(), all).clicked() {
                    next = Some(Next::Mo2All(missing.iter().map(|f| (*f).clone()).collect()));
                }
                let hover = t(k::instances::A_PORTABLE_MO2_INSTANCE_ITS_DATA_FOLDER_OR_A_FOL);
                if ui.add(Button::new(t(k::common::OTHER_MO2_FOLDER))).on_hover_text(hover).clicked() {
                    next = pick_mo2_folder();
                }
            });
            ui.add_space(4.0);
            // A long list scrolls on its own, keeping the buttons below in view.
            egui::ScrollArea::vertical().id_salt("welcome_mo2").max_height(MO2_LIST).show(ui, |ui| {
                for f in &missing {
                    let sub = f.base.display().to_string();
                    let icon = self.mo2_icon(ui.ctx(), f);
                    if widgets::nav_item_icon(ui, false, icon, &f.name, &sub, None).clicked() {
                        next = Some(Next::Mo2Open(f.dir.clone(), f.name.clone()));
                    }
                }
            });
        });
        if let Some(next) = next
            && let Some(error) = self.run_mo2(next)
        {
            self.error(error);
        }
    }
}

impl App {
    /// The icon of an instance's game program. The program is read from the store once and
    /// kept: the list is drawn every frame.
    pub(crate) fn instance_icon(&mut self, ctx: &egui::Context, name: &str) -> Option<egui::Image<'static>> {
        let program =
            cached(ctx, Id::unique(("welcome_program", name)), || Instance::program_of(&self.home, &self.games, name));
        let texture = self.exe_icons.get(ctx, &program?);
        exe_icons::image(texture.as_ref(), 16.0)
    }

    /// The icon of an MO2 instance's game: its known program, or a guess for a game we do
    /// not know.
    fn mo2_icon(&mut self, ctx: &egui::Context, found: &FoundInstance) -> Option<egui::Image<'static>> {
        let program =
            cached(ctx, Id::unique(("welcome_mo2_program", &found.dir)), || exe_icons::mo2_program(&self.games, found));
        let texture = self.exe_icons.get(ctx, &program?);
        exe_icons::image(texture.as_ref(), 24.0)
    }
}

/// `compute`, run once per `key`: the lists are drawn every frame and finding a program reads
/// the store or the disk.
fn cached(ctx: &egui::Context, key: Id, compute: impl FnOnce() -> Option<PathBuf>) -> Option<PathBuf> {
    if let Some(program) = ctx.data(|d| d.get_temp::<Option<PathBuf>>(key)) {
        return program;
    }
    let program = compute();
    ctx.data_mut(|d| d.insert_temp(key, program.clone()));
    program
}

/// The app icon beside the name, centered as one.
fn title(ui: &mut Ui) {
    const LOGO: f32 = 40.0;
    let name = egui::WidgetText::from(RichText::new(crate::APP_NAME).size(28.0).strong()).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    ui.horizontal(|ui| {
        let gap = ui.spacing().item_spacing.x;
        ui.add_space(((ui.available_width() - LOGO - gap - name.size().x) / 2.0 - gap).max(0.0));
        let logo = egui::Image::new(egui::include_image!("../../../../assets/icon.svg"));
        ui.add(logo.fit_to_exact_size(egui::vec2(LOGO, LOGO)));
        ui.label(name);
    });
}
