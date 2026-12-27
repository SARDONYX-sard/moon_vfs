//! MO2's instance manager: every instance with its folders, rename, delete, switch, and the
//! ways to make a new one (a game, an MO2 instance, supported games found on the disk).
//!
//! Game detection only lists candidates; an instance is made when the user picks one.

use std::path::{Path, PathBuf};

use egui::{Grid, RichText, ScrollArea, Ui};
use egui_glass::{Button, MenuItem, Palette, widgets};
use moon_core::{
    Disposal, Instance, InstanceMode,
    instance::{DataFolder, GameCandidate, OwnFolder},
};
use moon_i18n::{k, t, tf};

use crate::{
    app::{Action, App, InstanceOp},
    ui::{
        exe_icons,
        icons::{self, Icon},
        new_game::NewGame,
        remove_dialog::{self, Answer},
    },
};

const LIST_WIDTH: f32 = 230.0;
/// Least width of the name and path fields of the details.
const FIELD_MIN_WIDTH: f32 = 300.0;
/// Kept free beside those fields for the labels and the buttons.
const FIELD_SIDES: f32 = 240.0;

/// What the window shows of the selected instance; read when the selection changes.
#[derive(Debug, Clone)]
struct Details {
    name: String,
    base: PathBuf,
    game: String,
    mode: InstanceMode,
    game_dir: PathBuf,
}

/// The question before an instance is deleted, from Delete… until its answer.
#[derive(Debug)]
struct Delete {
    /// The folders that may go with it, and whether the user picked them: none at first.
    folders: Vec<(OwnFolder, bool)>,
    /// The base folder is an MO2 instance's too: what goes here is gone there.
    mo2: bool,
}

#[derive(Debug, Default)]
pub(crate) struct InstanceManager {
    selected: Option<String>,
    details: Option<Details>,
    modes: rustc_hash::FxHashMap<String, &'static str>,
    filter: String,
    /// The name field, edited before Rename.
    rename: String,
    base_path: String,
    game_path: String,
    /// Supported games without an instance, after "Auto-detect supported games".
    pub(crate) candidates: Option<Vec<GameCandidate>>,
    delete: Option<Delete>,
}

impl InstanceManager {
    /// Opened on an instance (the open one, so its details show first).
    pub(crate) fn new(selected: Option<String>) -> Self {
        Self { selected, ..Self::default() }
    }

    /// Select an instance (after a rename or a create).
    pub(crate) fn select(&mut self, name: Option<String>) {
        self.modes.clear();
        self.selected = name;
        self.details = None;
        self.delete = None;
    }
}

impl App {
    pub(crate) fn instance_manager_window(&mut self) {
        // Keep the manager state while the add-game wizard owns the modal layer.
        if self.new_game.is_some() {
            return;
        }

        let Some(mut manager) = self.instance_manager.take() else { return };
        let mut open = true;
        // Switching closes the window from inside it: a flag apart from the title bar's.
        let mut keep = true;
        let ctx = self.ctx.clone();
        let window = egui_glass::GlassWindow::new("instance_manager", t(k::instances::MANAGER)).scroll().modal(0.8);
        window.show(&ctx, &mut open, |ui| self.manager_body(ui, &mut manager, &mut keep));

        if open && keep {
            self.instance_manager = Some(manager);
        }
    }

    fn manager_body(&mut self, ui: &mut Ui, m: &mut InstanceManager, open: &mut bool) {
        let p = Palette::get(ui.ctx());
        ui.horizontal(|ui| {
            let new = ui.add(Button::new(t(k::instances::NEW_INSTANCE)).primary());
            egui::Popup::menu(&new).show(egui_glass::frost::menu_contents(|ui| self.new_instance_menu(ui)));
            if ui.add(Button::new(t(k::common::DETECT_SUPPORTED_GAMES))).clicked() {
                self.actions.push(Action::DetectSupportedGames);
            }
        });
        // Deleting an instance's folders can take minutes, and this window covers the status bar.
        if let Some((task, others)) = self.jobs.tasks.working() {
            ui.horizontal(|ui| super::task_line::show(ui, &task, others, ui.available_width()));
        }
        if let Some(candidates) = &m.candidates {
            self.candidates_card(ui, candidates, &p);
        }
        ui.add_space(6.0);
        if m.details.as_ref().map(|d| &d.name) != m.selected.as_ref() {
            m.details = m.selected.as_deref().and_then(|name| self.details(name));
            m.rename = m.details.as_ref().map(|d| d.name.clone()).unwrap_or_default();
            m.base_path = m.details.as_ref().map(|d| d.base.display().to_string()).unwrap_or_default();
            m.game_path = m.details.as_ref().map(|d| d.game_dir.display().to_string()).unwrap_or_default();
        }
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(LIST_WIDTH);
                crate::ui::search::field(ui, &mut m.filter, t(k::common::FILTER), LIST_WIDTH);
                let filter = crate::ui::search::filter(ui.ctx(), &m.filter);
                ScrollArea::vertical().id_salt("instances").max_height(ui.available_height()).show(ui, |ui| {
                    for name in self.instances.clone() {
                        if !filter.matches(&name) {
                            continue;
                        }
                        let icon = self.instance_icon(ui.ctx(), &name);
                        let active = m.selected.as_ref() == Some(&name);
                        let mode = m.modes.entry(name.clone()).or_insert_with(|| {
                            Instance::open(&self.home, &self.games, &name)
                                .map_or("", |instance| instance.mode().label())
                        });
                        let row = widgets::nav_item_icon(ui, active, icon, &name, mode, None);
                        let current = self.session.as_ref().is_some_and(|s| s.instance.name() == name);
                        // A second click on the picked one (or a double click) switches to it.
                        if (row.clicked() && active || row.double_clicked()) && !current {
                            self.actions.push(Action::OpenInstance(name));
                            *open = false;
                        } else if row.clicked() {
                            m.select(Some(name));
                        }
                    }
                });
            });
            ui.separator();
            ui.vertical(|ui| match m.details.clone() {
                Some(d) => self.details_ui(ui, m, &d, open),
                None => {
                    ui.label(RichText::new(t(k::instances::PICK_ONE)).color(p.text3));
                }
            });
        });
    }

    fn new_instance_menu(&mut self, ui: &mut Ui) {
        if ui.add(MenuItem::new(t(k::instances::ADD_GAME))).clicked() {
            self.new_game = Some(NewGame::start());
            ui.close();
        }
        if ui.add(MenuItem::new(t(k::toolbar::IMPORT_MO2_INSTANCE))).clicked() {
            self.actions.push(Action::ImportMo2);
            ui.close();
        }
        ui.separator();
        if ui.add(MenuItem::new(t(k::instances::IMPORT_MO2_GAME_PLUGINS))).clicked() {
            self.actions.push(Action::ImportMo2Games);
            ui.close();
        }
    }

    /// Supported games without an instance: each made into one on a click, none unasked.
    fn candidates_card(&mut self, ui: &mut Ui, candidates: &[GameCandidate], p: &Palette) {
        ui.add_space(6.0);
        widgets::card(ui, |ui| {
            egui::CollapsingHeader::new(t(k::instances::GAME_CANDIDATES))
                .id_salt("game_candidates_header")
                .default_open(true)
                .show(ui, |ui| {
                    if candidates.is_empty() {
                        ui.label(RichText::new(t(k::status::NO_NEW_SUPPORTED_GAME)).color(p.text3));
                    }
                    ScrollArea::vertical().id_salt("game_candidates").max_height(150.0).show(ui, |ui| {
                        for c in candidates {
                            ui.horizontal(|ui| {
                                let texture =
                                    c.game.program(&c.path).and_then(|exe| self.exe_icons.get(ui.ctx(), &exe));
                                if let Some(image) = exe_icons::image(texture.as_ref(), 16.0) {
                                    ui.add(image);
                                }
                                ui.label(&c.game.name);
                                ui.label(
                                    RichText::new(InstanceMode::for_game(&c.game).label()).small().color(p.accent),
                                );
                                ui.label(RichText::new(c.path.display().to_string()).small().color(p.text3));
                                if ui.add(Button::new(t(k::instances::CREATE)).small()).clicked() {
                                    self.actions.push(Action::Instances(InstanceOp::Create(Box::new(c.clone()))));
                                }
                            });
                        }
                    });
                });
        });
    }

    fn details(&self, name: &str) -> Option<Details> {
        let instance = Instance::open(&self.home, &self.games, name).ok()?;
        Some(Details {
            name: name.to_owned(),
            base: instance.config.base_dir.clone().unwrap_or_else(|| instance.dir().to_path_buf()),
            mode: instance.mode(),
            game: instance.game.name.clone(),
            game_dir: instance.config.game_dir.clone(),
        })
    }

    fn details_ui(&mut self, ui: &mut Ui, m: &mut InstanceManager, d: &Details, open: &mut bool) {
        let editable = self.instance_paths_editable();
        // Paths are long: the fields take the width the window has.
        let width = (ui.available_width() - FIELD_SIDES).max(FIELD_MIN_WIDTH);
        Grid::new("instance_details").num_columns(3).spacing([8.0, 6.0]).show(ui, |ui| {
            ui.label(t(k::common::NAME));
            ui.add(field(&mut m.rename, width));
            let changed = m.rename.trim() != d.name && !m.rename.trim().is_empty();
            if ui.add_enabled(changed, Button::new(t(k::instances::RENAME)).small()).clicked() {
                let op = InstanceOp::Rename(d.name.clone(), m.rename.trim().to_owned());
                self.actions.push(Action::Instances(op));
            }
            ui.end_row();
            if let Some(path) = edit_path_row(
                ui,
                &mut self.actions,
                t(k::instances::BASE_FOLDER),
                &mut m.base_path,
                &d.base,
                width,
                editable,
            ) {
                self.actions.push(Action::Instances(InstanceOp::SetPath(d.name.clone(), false, path)));
            }
            ui.label(t(k::instances::GAME));
            ui.label(&d.game);
            ui.end_row();
            ui.label(t(k::instances::MODE));
            ui.label(d.mode.label());
            ui.end_row();
            if let Some(path) = edit_path_row(
                ui,
                &mut self.actions,
                t(k::instances::GAME_LOCATION),
                &mut m.game_path,
                &d.game_dir,
                width,
                editable,
            ) {
                self.actions.push(Action::Instances(InstanceOp::SetPath(d.name.clone(), true, path)));
            }
        });
        ui.add_space(8.0);
        match m.delete.as_mut().map(|delete| delete.ui(ui, d, editable)) {
            Some(DeleteAnswer::Stay) => {}
            Some(DeleteAnswer::Cancel) => m.delete = None,
            Some(DeleteAnswer::Delete(op)) => {
                self.actions.push(Action::Instances(op));
                m.select(None);
            }
            None => {
                if ui.add(Button::new(t(k::instances::DELETE_ELLIPSIS)).ghost()).clicked() {
                    let folders = self.home.own_folders(&d.name).unwrap_or_default();
                    m.delete = Some(Delete {
                        folders: folders.into_iter().map(|folder| (folder, false)).collect(),
                        mo2: d.base.join("ModOrganizer.ini").is_file(),
                    });
                }
            }
        }
        ui.add_space(12.0);
        let current = self.session.as_ref().is_some_and(|s| s.instance.name() == d.name);
        if ui.add_enabled(!current, Button::new(t(k::instances::SWITCH)).primary()).clicked() {
            self.actions.push(Action::OpenInstance(d.name.clone()));
            *open = false;
        }
    }
}

enum DeleteAnswer {
    Stay,
    Cancel,
    Delete(InstanceOp),
}

impl Delete {
    /// `enabled`: nothing runs that uses the folders.
    fn ui(&mut self, ui: &mut Ui, d: &Details, enabled: bool) -> DeleteAnswer {
        let p = Palette::get(ui.ctx());
        ui.label(RichText::new(tf(k::instances::DELETE_Q, &[("name", &d.name)])).color(p.warn));

        if self.folders.len() > 1 {
            let mut all = self.folders.iter().all(|(_, picked)| *picked);
            if widgets::checkbox(ui, &mut all, t(k::instances::ALL_FOLDERS)).changed() {
                self.folders.iter_mut().for_each(|(_, picked)| *picked = all);
            }
        }
        for (own, picked) in &mut self.folders {
            widgets::checkbox(ui, picked, folder_label(own.folder));
            ui.label(RichText::new(own.path.display().to_string()).small().color(p.text3));
        }
        if self.folders.len() < DataFolder::ALL.len() {
            ui.label(RichText::new(t(k::instances::FOLDERS_STAY)).small().color(p.text3));
        }

        let picked: Vec<DataFolder> =
            self.folders.iter().filter(|(_, picked)| *picked).map(|(own, _)| own.folder).collect();
        if self.mo2 && !picked.is_empty() {
            ui.label(RichText::new(t(k::instances::MO2_USES_THEM)).color(p.warn));
        }
        ui.add_space(4.0);
        let answer = ui
            .horizontal(|ui| {
                // Where files go is a question only when some go.
                if !picked.is_empty() {
                    return remove_dialog::buttons(ui, enabled);
                }
                if remove_dialog::danger_button(ui, enabled, t(k::instances::DELETE)).clicked() {
                    return Answer::Remove(Disposal::RecycleBin);
                }
                if ui.add(Button::new(t(k::common::CANCEL)).ghost()).clicked() { Answer::Cancel } else { Answer::Stay }
            })
            .inner;
        match answer {
            Answer::Stay => DeleteAnswer::Stay,
            Answer::Cancel => DeleteAnswer::Cancel,
            Answer::Remove(how) => DeleteAnswer::Delete(InstanceOp::Remove(d.name.clone(), picked, how)),
        }
    }
}

fn folder_label(folder: DataFolder) -> &'static str {
    t(match folder {
        DataFolder::Mods => k::mods::MODS_FOLDER,
        DataFolder::Profiles => k::instances::PROFILES_FOLDER,
        DataFolder::Overwrite => k::mods::OVERWRITE_FOLDER,
        DataFolder::Downloads => k::mods::DOWNLOADS_FOLDER,
    })
}

/// A one-line field `width` wide. As its least size: a grid cuts `desired_width` to what the
/// other cells of the column need.
fn field(text: &mut String, width: f32) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(text).min_size(egui::vec2(width, 0.0))
}

fn edit_path_row(
    ui: &mut Ui,
    actions: &mut Vec<Action>,
    label: &str,
    text: &mut String,
    current: &Path,
    width: f32,
    enabled: bool,
) -> Option<PathBuf> {
    ui.label(label);
    let response = ui.add_enabled(enabled, field(text, width));
    let commit = response.lost_focus() || (response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));

    let picked = ui
        .horizontal(|ui| {
            let picked = if ui.add_enabled(enabled, Button::new("…").small().ghost()).clicked() {
                rfd::FileDialog::new().set_title(label).set_directory(current).pick_folder()
            } else {
                None
            };
            let path = picked.clone().unwrap_or_else(|| PathBuf::from(text.trim()));
            open_folder_button(ui, actions, &path);
            picked
        })
        .inner;
    ui.end_row();

    if let Some(path) = picked {
        *text = path.display().to_string();
        return (path != current).then_some(path);
    }
    if enabled && commit && text.as_str() != current.to_string_lossy().as_ref() {
        return Some(PathBuf::from(text.trim()));
    }
    None
}

fn open_folder_button(ui: &mut Ui, actions: &mut Vec<Action>, path: &Path) {
    let response = ui.add_enabled(path.is_dir(), icons::small(Icon::Folder));
    if response
        .on_hover_ui(egui_glass::frost::tooltip_contents(|ui| {
            ui.label(t(k::common::OPEN_FOLDER));
        }))
        .clicked()
    {
        actions.push(Action::Manage(crate::app::Manage::OpenPath(path.to_path_buf())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grid_does_not_cut_the_fields() {
        let ctx = egui::Context::default();
        let mut width = 0.0;
        // The second frame has the column widths of the first.
        for _ in 0..2 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                Grid::new("fields").num_columns(3).show(ui, |ui| {
                    ui.label("Base folder");
                    width = ui.add(field(&mut String::new(), 600.0)).rect.width();
                    ui.label("…");
                    ui.end_row();
                });
            });
            output.textures_delta.clear();
        }
        assert!(width >= 600.0, "{width}");
    }
}
