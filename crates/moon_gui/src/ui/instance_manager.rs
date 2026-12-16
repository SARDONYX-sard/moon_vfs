//! MO2's instance manager: every instance with its folders, rename, delete, switch, and the
//! ways to make a new one (a game, an MO2 instance, supported games found on the disk).
//!
//! Game detection only lists candidates; an instance is made when the user picks one.

use std::path::{Path, PathBuf};

use egui::{Grid, RichText, ScrollArea, Ui};
use egui_glass::{Button, MenuItem, Palette, widgets};
use moon_core::{Instance, InstanceMode, instance::GameCandidate};
use moon_i18n::{k, t, tf};

use crate::{
    app::{Action, App, InstanceOp},
    ui::{
        exe_icons,
        icons::{self, Icon},
        new_game::NewGame,
    },
};

const LIST_WIDTH: f32 = 230.0;
/// Width of the path column of the details.
const PATH_WIDTH: f32 = 300.0;

/// What the window shows of the selected instance; read when the selection changes.
#[derive(Debug, Clone)]
struct Details {
    name: String,
    location: PathBuf,
    base: PathBuf,
    game: String,
    mode: InstanceMode,
    game_dir: PathBuf,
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
    confirm_delete: bool,
    /// The mods folder the delete may also throw away (read when Delete… is pressed); `None`
    /// when it is shared or missing.
    own_mods: Option<std::path::PathBuf>,
    /// Throw the mods folder away with the instance.
    trash_mods: bool,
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
        self.confirm_delete = false;
        self.trash_mods = false;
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
                widgets::search_field(ui, &mut m.filter, t(k::common::FILTER), LIST_WIDTH);
                let needle = m.filter.to_lowercase();
                ScrollArea::vertical().id_salt("instances").max_height(ui.available_height()).show(ui, |ui| {
                    for name in self.instances.clone() {
                        if !needle.is_empty() && !name.to_lowercase().contains(&needle) {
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
            location: instance.dir().to_path_buf(),
            base: instance.config.base_dir.clone().unwrap_or_else(|| instance.dir().to_path_buf()),
            mode: instance.mode(),
            game: instance.game.name.clone(),
            game_dir: instance.config.game_dir.clone(),
        })
    }

    fn details_ui(&mut self, ui: &mut Ui, m: &mut InstanceManager, d: &Details, open: &mut bool) {
        let p = Palette::get(ui.ctx());
        let editable = self.instance_paths_editable();
        Grid::new("instance_details").num_columns(3).spacing([8.0, 6.0]).show(ui, |ui| {
            ui.label(t(k::common::NAME));
            ui.add(egui::TextEdit::singleline(&mut m.rename).desired_width(PATH_WIDTH));
            let changed = m.rename.trim() != d.name && !m.rename.trim().is_empty();
            if ui.add_enabled(changed, Button::new(t(k::instances::RENAME)).small()).clicked() {
                let op = InstanceOp::Rename(d.name.clone(), m.rename.trim().to_owned());
                self.actions.push(Action::Instances(op));
            }
            ui.end_row();
            self.path_row(ui, t(k::instances::LOCATION), &d.location);
            if let Some(path) =
                edit_path_row(ui, &mut self.actions, t(k::instances::BASE_FOLDER), &mut m.base_path, &d.base, editable)
            {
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
                editable,
            ) {
                self.actions.push(Action::Instances(InstanceOp::SetPath(d.name.clone(), true, path)));
            }
        });
        ui.add_space(8.0);
        if m.confirm_delete {
            ui.label(RichText::new(tf(k::instances::DELETE_Q, &[("name", &d.name)])).color(p.warn));
            match &m.own_mods {
                Some(dir) => {
                    egui_glass::widgets::checkbox(ui, &mut m.trash_mods, t(k::instances::TRASH_MODS));
                    ui.label(RichText::new(dir.display().to_string()).small().color(p.text3));
                }
                None => {
                    ui.label(RichText::new(t(k::instances::MODS_STAY)).small().color(p.text3));
                }
            }
            ui.horizontal(|ui| {
                if ui.add(Button::new(t(k::instances::DELETE)).danger()).clicked() {
                    let mods = m.own_mods.clone().filter(|_| m.trash_mods);
                    self.actions.push(Action::Instances(InstanceOp::Remove(d.name.clone(), mods)));
                    m.select(None);
                }
                if ui.add(Button::new(t(k::common::CANCEL)).ghost()).clicked() {
                    m.confirm_delete = false;
                }
            });
        } else if ui.add(Button::new(t(k::instances::DELETE_ELLIPSIS)).ghost()).clicked() {
            m.confirm_delete = true;
            m.trash_mods = false;
            m.own_mods = self.home.own_mods_dir(&d.name).ok().flatten();
        }
        ui.add_space(12.0);
        let current = self.session.as_ref().is_some_and(|s| s.instance.name() == d.name);
        if ui.add_enabled(!current, Button::new(t(k::instances::SWITCH)).primary()).clicked() {
            self.actions.push(Action::OpenInstance(d.name.clone()));
            *open = false;
        }
    }

    fn path_row(&mut self, ui: &mut Ui, label: &str, path: &Path) {
        ui.label(label);
        // Cut to the column, whole on hover: long paths pushed the buttons out of the window.
        let text = path.display().to_string();
        let label = egui::Label::new(RichText::new(&text).small()).truncate();
        ui.add_sized([PATH_WIDTH, 18.0], label).on_hover_text(&text);
        open_folder_button(ui, &mut self.actions, path);
        ui.end_row();
    }
}

fn edit_path_row(
    ui: &mut Ui,
    actions: &mut Vec<Action>,
    label: &str,
    text: &mut String,
    current: &Path,
    enabled: bool,
) -> Option<PathBuf> {
    ui.label(label);
    let response = ui.add_enabled(enabled, egui::TextEdit::singleline(text).desired_width(PATH_WIDTH));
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
