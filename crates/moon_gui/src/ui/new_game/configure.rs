//! Step 2: what to virtualize and what to run.

use std::path::{Path, PathBuf};

use crate::ui::Switch;
use egui::{RichText, ScrollArea, Ui};
use egui_glass::{Button, Palette, widgets};
use moon_core::{
    GameDef,
    game::{ExecutableDef, author},
};
use moon_i18n::{k, t};

use crate::ui::game_form::GameForm;

#[derive(Debug)]
pub(super) struct Configure {
    original: GameDef,
    known: bool,
    game_dir: PathBuf,
    name: String,
    /// The data directory being browsed, as components below the game directory.
    data: Vec<String>,
    /// Subdirectories of `data`, read when `data` changes (not every frame).
    subdirs: Vec<String>,
    /// Programs found in the game directory and whether to add them.
    programs: Vec<(String, bool)>,
    /// Saves and documents folders, libraries to force load.
    more: GameForm,
    /// The MO2 instance being imported, if any: carried to the paths step.
    pub(super) mo2: Option<Mo2Source>,
}

/// An MO2 instance chosen as the starting point: its folder and what its INI says.
#[derive(Debug, Clone)]
pub(super) struct Mo2Source {
    pub(super) dir: PathBuf,
    pub(super) config: moon_core::InstanceConfig,
}

impl Configure {
    pub(super) fn new(def: GameDef, game_dir: PathBuf, known: bool, mo2: Option<Mo2Source>) -> Self {
        let data: Vec<String> = def.data_dir.split('/').filter(|c| !c.is_empty()).map(str::to_owned).collect();
        let listed: Vec<&str> = def.executables.iter().map(|e| e.binary.as_str()).collect();
        let mut programs: Vec<(String, bool)> =
            author::find_programs(&game_dir).into_iter().map(|p| (p.clone(), listed.contains(&p.as_str()))).collect();
        // Keep the definition's programs even when the search did not reach them.
        for exe in &def.executables {
            if !programs.iter().any(|(p, _)| *p == exe.binary) {
                programs.push((exe.binary.clone(), true));
            }
        }
        let more = GameForm::new(&def);
        let mut this = Self {
            name: def.name.clone(),
            original: def,
            known,
            game_dir,
            data,
            subdirs: Vec::new(),
            programs,
            more,
            mo2,
        };
        this.reload_subdirs();
        this
    }

    fn reload_subdirs(&mut self) {
        let dir = self.data.iter().fold(self.game_dir.clone(), |d, c| d.join(c));
        self.subdirs = author::subdirs(&dir);
    }

    pub(super) fn game_dir(&self) -> &Path {
        &self.game_dir
    }

    /// The definition as edited.
    pub(super) fn definition(&self) -> GameDef {
        let executables = self
            .programs
            .iter()
            .filter(|(_, on)| *on)
            .map(|(binary, _)| {
                let title = self.original.executables.iter().find(|e| e.binary == *binary).map_or_else(
                    || binary.rsplit('/').next().unwrap_or(binary).trim_end_matches(".exe").to_owned(),
                    |e| e.title.clone(),
                );
                ExecutableDef { title, binary: binary.clone() }
            })
            .collect();
        let mut def =
            GameDef { name: self.name.clone(), data_dir: self.data.join("/"), executables, ..self.original.clone() };
        self.more.apply(&mut def);
        def
    }

    /// Whether "Next" may be pressed.
    pub(super) fn can_continue(&self) -> bool {
        !self.name.trim().is_empty() && self.more.valid_save_glob()
    }

    pub(super) fn is_unchanged_known(&self) -> bool {
        self.known && self.definition() == self.original
    }

    pub(super) fn ui(&mut self, ui: &mut Ui) {
        let p = Palette::get(ui.ctx());
        ui.label(RichText::new(self.game_dir.display().to_string()).size(11.5).color(p.text3));
        ui.horizontal(|ui| {
            ui.label(t(k::new_game::GAME_NAME));
            ui.add(egui::TextEdit::singleline(&mut self.name));
        });

        widgets::section_label(ui, t(k::new_game::DIRECTORY_TO_VIRTUALIZE));
        ui.horizontal_wrapped(|ui| {
            let mut cut = None;
            if ui.add(Button::new(t(k::new_game::GAME_ROOT)).small().selected(self.data.is_empty())).clicked() {
                cut = Some(0);
            }
            for (i, part) in self.data.iter().enumerate() {
                ui.label(RichText::new("›").color(p.text3));
                if ui.add(Button::new(part.as_str()).small().selected(i.saturating_add(1) == self.data.len())).clicked()
                {
                    cut = Some(i.saturating_add(1));
                }
            }
            if let Some(len) = cut {
                self.data.truncate(len);
                self.reload_subdirs();
            }
        });
        let mut enter = None;
        ScrollArea::vertical().id_salt("subdirs").max_height(140.0).show(ui, |ui| {
            for dir in &self.subdirs {
                if widgets::nav_item(ui, false, &format!("📁 {dir}"), "", None).clicked() {
                    enter = Some(dir.clone());
                }
            }
        });
        if let Some(dir) = enter {
            self.data.push(dir);
            self.reload_subdirs();
        }

        widgets::section_label(ui, t(k::new_game::PROGRAMS_TO_START));
        ScrollArea::vertical().id_salt("programs").max_height(120.0).show(ui, |ui| {
            for (program, on) in &mut self.programs {
                ui.add(Switch::new(on, program.as_str()));
            }
        });

        // Most games need none of it: folded, and kept by the game's definition when known.
        let base = self.definition();
        egui::CollapsingHeader::new(t(k::game_form::MORE)).id_salt("more").show(ui, |ui| {
            if let Some(dir) = self.more.ui(ui, &base, &self.game_dir, None)
                && let Err(e) = open::that_detached(&dir)
            {
                ui.label(RichText::new(format!("{}: {e}", dir.display())).color(p.danger));
            }
        });
    }
}
