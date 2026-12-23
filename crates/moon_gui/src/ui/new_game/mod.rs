//! "Add a game": the GUI replacement for MO2's per-game Python plugins.
//!
//! 1. **Pick** a Steam app (every installed one, not only known games), any folder, or an
//!    existing MO2 instance.
//! 2. **Configure**: the directory to virtualize (browsed as a folder tree) and the programs
//!    to start.
//! 3. **Paths**: the instance name and where its data lives (any drive), as MO2 asks when an
//!    instance is created; or an MO2 instance's paths, used in place.
//!
//! Finishing stores the game in the home (unless it is a built-in game used unchanged) and
//! creates the instance, so the next instance of that game needs no setup.

mod configure;
mod paths;
mod pick;
mod quick;

use std::path::PathBuf;

use egui_glass::Palette;
use moon_core::{GameDef, GameRegistry, Instance, mo2};
use moon_i18n::{k, t};

pub(super) use self::quick::pick_mo2_folder;

use self::{
    configure::{Configure, Mo2Source},
    paths::Paths,
    pick::Pick,
};
use crate::app::{Action, App};

#[derive(Debug)]
pub(crate) struct NewGame {
    step: Step,
    error: Option<String>,
}

#[derive(Debug)]
enum Step {
    Pick(Pick),
    Configure(Box<Configure>),
    Paths(Box<Paths>),
    /// Only while moving between steps.
    Moving,
}

/// What a step asks for after this frame.
pub(super) enum Next {
    Stay,
    /// Go on with a game at this directory: (definition, is it a known game unchanged).
    Configure(Box<GameDef>, PathBuf, bool),
    /// Use every one of these MO2 instances as it is (a whole MO2 setup moving over).
    Mo2All(Vec<moon_core::mo2::instances::FoundInstance>),
    /// Show a message on the current step.
    Error(String),
    /// Import the MO2 instance in this folder.
    Mo2Dir(PathBuf),
    /// Use the MO2 instance in this folder as it is (named `.1`), skipping the steps; an
    /// instance of that name already here is just opened.
    Mo2Open(PathBuf, String),
    Paths,
    Back,
    Create,
}

impl NewGame {
    pub(crate) fn start() -> Self {
        Self { step: Step::Pick(Pick::load()), error: None }
    }

    /// Show the MO2 instances in the first step.
    pub(crate) fn show_mo2(&mut self) {
        if let Step::Pick(pick) = &mut self.step {
            pick.source = 1;
        }
    }
}

/// The step for importing the MO2 instance in `dir`: the paths step for a known game; for a
/// game known only to the user's MO2 plugins, the configure step with a guessed definition,
/// so the directory to virtualize can be checked first.
fn mo2_dir_step(games: &GameRegistry, dir: PathBuf) -> Result<Step, String> {
    let (game_name, mut config) = mo2::read_raw(&dir).map_err(|e| e.to_string())?;
    let (def, known) = match games.by_mo2_name(&game_name) {
        Some(def) => (def.clone(), true),
        None => (GameDef::for_mo2(&game_name, &config.game_dir), false),
    };
    config.game.clone_from(&def.id);
    let game_dir = config.game_dir.clone();
    let configure = Box::new(Configure::new(def, game_dir, known, Some(Mo2Source { dir, config })));
    Ok(if known { Step::Paths(Box::new(Paths::new(configure))) } else { Step::Configure(configure) })
}

/// The wizard's size, the same for every step.
const WINDOW: f32 = 680.0;
/// Height kept for the buttons at the bottom.
const FOOTER: f32 = 44.0;

/// "1 Game › 2 Folders › 3 Paths", the current step highlighted.
fn steps_header(ui: &mut egui::Ui, step: &Step, p: &Palette) {
    let at = match step {
        Step::Pick(_) | Step::Moving => 0,
        Step::Configure(_) => 1,
        Step::Paths(_) => 2,
    };
    ui.horizontal(|ui| {
        for (i, title) in [t(k::new_game::STEP_GAME), t(k::new_game::STEP_FOLDERS), t(k::new_game::STEP_PATHS)]
            .into_iter()
            .enumerate()
        {
            if i > 0 {
                ui.label(egui::RichText::new("›").color(p.text3));
            }
            let (fill, text) = if i == at { (p.accent, p.on_accent()) } else { (p.fill2, p.text3) };
            let badge =
                egui::RichText::new(format!(" {} ", i.saturating_add(1))).color(text).background_color(fill).strong();
            ui.label(badge);
            ui.label(egui::RichText::new(title).color(if i == at { p.text } else { p.text3 }));
        }
    });
    ui.add_space(6.0);
}

/// The step's buttons, pinned to the bottom right.
fn footer(ui: &mut egui::Ui, step: &Step) -> Option<Next> {
    use egui_glass::Button;
    let mut next = None;
    ui.separator();
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match step {
        Step::Configure(c) => {
            if ui.add_enabled(c.can_continue(), Button::new(t(k::common::NEXT_2)).primary()).clicked() {
                next = Some(Next::Paths);
            }
            if ui.add(Button::new(t(k::new_game::BACK_2)).ghost()).clicked() {
                next = Some(Next::Back);
            }
        }
        Step::Paths(paths) => {
            if ui.add_enabled(paths.ready(), Button::new(t(k::new_game::CREATE_INSTANCE)).primary()).clicked() {
                next = Some(Next::Create);
            }
            if ui.add(Button::new(t(k::new_game::BACK_2)).ghost()).clicked() {
                next = Some(Next::Back);
            }
        }
        Step::Pick(_) | Step::Moving => {
            let hint = t(k::new_game::CLICK_MO2_HINT);
            ui.label(egui::RichText::new(hint).small());
        }
    });
    next
}

impl App {
    pub(super) fn new_game_window(&mut self) {
        let Some(mut wizard) = self.new_game.take() else { return };
        let p = Palette::get(&self.ctx);
        let mut open = true;
        let mut next = Next::Stay;
        // A fixed size: the window must not jump while moving between steps or as lists fill.
        egui_glass::GlassWindow::new("new_game", t(k::new_game::ADD_A_GAME))
            .subtitle(t(k::new_game::A_STEAM_GAME_ANY_FOLDER_OR_AN_MO2_INSTANCE))
            .size(WINDOW, 0.0)
            .tall()
            .overlay()
            .show(&self.ctx, &mut open, |ui| {
                steps_header(ui, &wizard.step, &p);
                if let Some(error) = &wizard.error {
                    ui.colored_label(p.danger, error);
                }
                let body = egui::vec2(ui.available_width(), ui.available_height() - FOOTER);
                ui.allocate_ui_with_layout(body, egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_min_size(body);
                    match &mut wizard.step {
                        Step::Pick(pick) => {
                            let mut env =
                                pick::Env { games: &self.games, existing: &self.instances, icons: &mut self.exe_icons };
                            next = pick.ui(ui, &mut env);
                        }
                        Step::Configure(config) => {
                            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| config.ui(ui));
                        }
                        Step::Paths(paths) => {
                            egui::ScrollArea::vertical()
                                .auto_shrink(false)
                                .show(ui, |ui| paths.ui(ui, &self.home, &self.games));
                        }
                        Step::Moving => {}
                    }
                });
                if let Some(pressed) = footer(ui, &wizard.step) {
                    next = pressed;
                }
            });
        match next {
            Next::Stay => {}
            Next::Configure(def, dir, known) => {
                wizard.step = Step::Configure(Box::new(Configure::new(*def, dir, known, None)));
                wizard.error = None;
            }
            Next::Error(e) => wizard.error = Some(e),
            Next::Mo2All(found) => wizard.error = self.mo2_all(&found).err(),
            Next::Mo2Dir(dir) => match mo2_dir_step(&self.games, dir) {
                Ok(step) => (wizard.step, wizard.error) = (step, None),
                Err(e) => wizard.error = Some(e),
            },
            Next::Mo2Open(dir, name) => match self.open_mo2(&dir, &name) {
                Ok(()) => return, // closes the wizard
                Err(e) => wizard.error = Some(e),
            },
            Next::Paths => {
                if let Step::Configure(c) = std::mem::replace(&mut wizard.step, Step::Moving) {
                    wizard.step = Step::Paths(Box::new(Paths::new(c)));
                }
            }
            Next::Back => {
                wizard.step = match std::mem::replace(&mut wizard.step, Step::Moving) {
                    Step::Paths(paths) => Step::Configure(paths.configure),
                    _ => Step::Pick(Pick::load()),
                };
                wizard.error = None;
            }
            Next::Create => {
                if let Step::Paths(paths) = &wizard.step {
                    match self.create_instance(paths) {
                        Ok(name) => {
                            self.actions.push(Action::OpenInstance(name));
                            return; // closes the wizard
                        }
                        Err(e) => wizard.error = Some(e),
                    }
                }
            }
        }
        if open {
            self.new_game = Some(wizard);
        }
    }

    fn create_instance(&mut self, paths: &Paths) -> Result<String, String> {
        let c = &paths.configure;
        let def = c.definition();
        // A built-in game used as is needs no file; anything else is saved for next time.
        if !c.is_unchanged_known() {
            self.games.save_user_game(&self.home, def.clone()).map_err(|e| e.to_string())?;
        }
        let config = paths.config(&def.id, &def.executables);
        let name = paths.instance_name.trim();
        let instance = match c.mo2 {
            Some(_) => mo2::import_config(&self.home, &self.games, name, config),
            None => Instance::create(&self.home, &self.games, name, config),
        }
        .map_err(|e| e.to_string())?;
        self.instances = self.home.instance_names().unwrap_or_default();
        Ok(instance.name().to_owned())
    }
}
