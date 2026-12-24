//! Step 1: choose the game from the installed Steam apps, any folder, or an MO2 instance.

use std::path::{Path, PathBuf};

use egui::{RichText, ScrollArea, Ui};
use egui_glass::{Button, Palette, widgets};
use moon_core::{GameDef, GameRegistry, mo2::instances::FoundInstance};
use moon_i18n::{k, t, tf};
use moon_steam::{AppInstall, Steam};
use rustc_hash::FxHashMap;

use super::Next;
use crate::ui::exe_icons::{self, ExeIcons};

/// The height of a `nav_item` with a subtitle: `show_rows` must know the real row height, or
/// the scroll range changes while scrolling and the list shakes.
const ROW_H: f32 = 38.0;

#[derive(Debug)]
pub(super) struct Pick {
    /// Read once when the step opens: listing every library is disk work.
    apps: Vec<AppInstall>,
    steam_found: bool,
    /// MO2's global instances (`%LOCALAPPDATA%/ModOrganizer`), read once.
    mo2: Vec<FoundInstance>,
    /// 0: Steam games, 1: MO2 instances.
    pub(super) source: usize,
    filter: String,
    /// Each game folder's program (for its icon), found on first show: finding it may list
    /// the folder.
    programs: FxHashMap<PathBuf, Option<PathBuf>>,
}

/// What the lists need besides the pick itself.
pub(super) struct Env<'a> {
    pub(super) games: &'a GameRegistry,
    /// Instances already made (MO2 ones are marked imported).
    pub(super) existing: &'a [String],
    pub(super) icons: &'a mut ExeIcons,
}

impl Pick {
    pub(super) fn load() -> Self {
        let steam = Steam::locate();
        let mo2 = moon_core::mo2::instances::known_instances();
        Self {
            steam_found: steam.is_some(),
            apps: steam.map(|s| s.installed_apps()).unwrap_or_default(),
            // MO2 users mostly want their instances: show them first when there are any.
            source: usize::from(!mo2.is_empty()),
            mo2,
            filter: String::new(),
            programs: FxHashMap::default(),
        }
    }

    pub(super) fn ui(&mut self, ui: &mut Ui, env: &mut Env<'_>) -> Next {
        let games = env.games;
        let p = Palette::get(ui.ctx());
        let mut next = Next::Stay;
        let titles = [
            tf(k::new_game::STEAM_GAMES_N, &[("n", &self.apps.len().to_string())]),
            tf(k::new_game::MO2_INSTANCES_N, &[("n", &self.mo2.len().to_string())]),
        ];
        widgets::segmented(ui, "pick_source", &mut self.source, &titles, false);
        ui.add_space(6.0);
        if self.source == 1 {
            return self.mo2_ui(ui, env);
        }
        ui.horizontal(|ui| {
            crate::ui::search::field(ui, &mut self.filter, t(k::new_game::FILTER_STEAM_GAMES), 260.0);
            if ui.add(Button::new(t(k::new_game::OTHER_FOLDER))).clicked()
                && let Some(dir) = rfd::FileDialog::new().set_title(t(k::common::GAME_FOLDER)).pick_folder()
            {
                let name = dir.file_name().map_or_else(|| "Game".to_owned(), |n| n.to_string_lossy().into_owned());
                next = Next::Configure(Box::new(GameDef::guess(&name, None, &dir)), dir, false);
            }
        });
        if !self.steam_found {
            ui.label(RichText::new(t(k::new_game::STEAM_WAS_NOT_FOUND_USE_OTHER_FOLDER)).color(p.text3));
        }
        ui.add_space(6.0);

        let filter = crate::ui::search::filter(ui.ctx(), &self.filter);
        let shown: Vec<&AppInstall> = self.apps.iter().filter(|a| filter.matches(&a.name)).collect();
        ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW_H, shown.len(), |ui, range| {
            for app in &shown[range] {
                let known = games.by_steam_id(app.app_id);
                let sub = known.map_or_else(|| format!("app {}", app.app_id), |g| format!("supported · {}", g.name));
                let find = || exe_icons::game_program(known, &app.path, &app.name);
                let icon = icon(&mut self.programs, ui.ctx(), env.icons, &app.path, find);
                if widgets::nav_item_icon(ui, false, icon, &app.name, &sub, None).clicked() {
                    next = match known {
                        Some(def) => Next::Configure(Box::new(def.clone()), app.path.clone(), true),
                        None => Next::Configure(
                            Box::new(GameDef::guess(&app.name, Some(app.app_id), &app.path)),
                            app.path.clone(),
                            false,
                        ),
                    };
                }
            }
        });
        next
    }

    /// MO2's global instances: one click imports one (its paths are kept).
    fn mo2_ui(&mut self, ui: &mut Ui, env: &mut Env<'_>) -> Next {
        let (games, existing) = (env.games, env.existing);
        let p = Palette::get(ui.ctx());
        let mut next = Next::Stay;
        ui.horizontal(|ui| {
            crate::ui::search::field(ui, &mut self.filter, t(k::new_game::FILTER_MO2_INSTANCES), 260.0);
            let missing: Vec<FoundInstance> = self
                .mo2
                .iter()
                .filter(|f| !existing.iter().any(|e| e.eq_ignore_ascii_case(&f.name)))
                .cloned()
                .collect();
            let all = Button::new(tf(k::new_game::IMPORT_ALL_N, &[("n", &missing.len().to_string())])).primary();
            let hover = "Move the whole MO2 setup over: every instance used as it is, profiles, backups \
                         and settings imported, nothing copied";
            if ui.add_enabled(!missing.is_empty(), all).on_hover_text(hover).clicked() {
                next = Next::Mo2All(missing);
            }
            let hover = "A portable MO2 instance, or the data folder of an instance (mods, profiles…): \
                         the instance using it is found and opened as it is";
            if ui.add(Button::new(t(k::common::OTHER_MO2_FOLDER))).on_hover_text(hover).clicked()
                && let Some(picked) = super::pick_mo2_folder()
            {
                next = picked;
            }
        });
        if self.mo2.is_empty() {
            ui.label(RichText::new(t(k::new_game::NO_MO2_INSTANCE_IN_LOCALAPPDATA_MODORGANIZER_USE)).color(p.text3));
        }
        ui.add_space(6.0);
        let filter = crate::ui::search::filter(ui.ctx(), &self.filter);
        let shown: Vec<&FoundInstance> =
            self.mo2.iter().filter(|f| filter.matches(&f.name) || filter.matches(&f.game)).collect();
        ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW_H, shown.len(), |ui, range| {
            for found in &shown[range] {
                let known = if games.by_mo2_name(&found.game).is_some() { "" } else { " · new game" };
                let imported =
                    if existing.iter().any(|e| e.eq_ignore_ascii_case(&found.name)) { " · imported" } else { "" };
                let sub = format!("{}{known}{imported} · {}", found.game, found.base.display());
                // Exactly one row high: a bare right-to-left layout would take the whole height.
                let row = egui::vec2(ui.available_width(), ROW_H);
                ui.allocate_ui_with_layout(row, egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let review = Button::new("⚙").ghost().min_size(egui::vec2(30.0, 30.0));
                    if ui
                        .add(review)
                        .on_hover_text(t(k::new_game::REVIEW_THE_PATHS_BEFORE_CREATING_THE_INSTANCE))
                        .clicked()
                    {
                        next = Next::Mo2Dir(found.dir.clone());
                    }
                    let hover = "Use this MO2 instance as it is: mods, downloads and overwrite are used in \
                                 place (no copy), profiles are imported. Paths can be changed later in Settings.";
                    let icon = icon(&mut self.programs, ui.ctx(), env.icons, &found.dir, || {
                        exe_icons::mo2_program(games, found)
                    });
                    if widgets::nav_item_icon(ui, false, icon, &found.name, &sub, None).on_hover_text(hover).clicked() {
                        next = Next::Mo2Open(found.dir.clone(), found.name.clone());
                    }
                });
            }
        });
        next
    }
}

/// The icon of the game in `dir`, its program found once.
fn icon(
    programs: &mut FxHashMap<PathBuf, Option<PathBuf>>,
    ctx: &egui::Context,
    icons: &mut ExeIcons,
    dir: &Path,
    find: impl FnOnce() -> Option<PathBuf>,
) -> Option<egui::Image<'static>> {
    let program = programs.entry(dir.to_path_buf()).or_insert_with(find).clone()?;
    exe_icons::image(icons.get(ctx, &program).as_ref(), 24.0)
}
