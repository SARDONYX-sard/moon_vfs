//! The question before an archive is installed: under which name, and what happens to a mod of
//! that name. For a reinstall also from which archive: one the mod was installed from before, or
//! another file.
//!
//! ```text
//!  (•) SkyUI-12604-5-2SE.7z
//!  ( ) SkyUI patch.zip
//!  [Choose another archive…]
//!  Name     [SkyUI            ]
//!  Version  [5.2SE  ]
//!  A mod named "SkyUI" exists:  [Merge | Replace]
//!                          [Reinstall] [Cancel]
//! ```

use std::path::{Path, PathBuf};

use egui::{RichText, ScrollArea, Ui};
use egui_glass::{Button, Palette, widgets};
use moon_core::{
    ModId, Session,
    install::{Guess, OnExisting, guess, previous_archives},
};
use moon_i18n::{k, t, tf};

use super::dialogs::{Outcome, buttons};
use crate::app::Action;

/// Height of the archives' list: a mod merged from many files must not push the buttons away.
const ARCHIVES_HEIGHT: f32 = 120.0;

#[derive(Debug, Clone)]
pub(crate) struct Install {
    /// `None`: a reinstall whose archive is gone, until the user picks one.
    archive: Option<PathBuf>,
    /// The name (guessed from the file name) can be edited.
    guess: Guess,
    /// To tell, as the name is typed, whether a mod of that name exists.
    mods_dir: PathBuf,
    on: OnExisting,
    again: Option<Again>,
}

/// What a reinstall offers beside a plain install.
#[derive(Debug, Clone)]
struct Again {
    /// The archives to choose from; one picked by hand is added.
    archives: Vec<PathBuf>,
    /// Where the file dialog opens.
    downloads: PathBuf,
    /// Shown while there is no archive: which one is missing.
    missing: String,
}

impl Install {
    pub(crate) fn new(session: &Session, archive: PathBuf) -> Self {
        Self {
            guess: guess(&archive),
            archive: Some(archive),
            mods_dir: session.instance.mods_dir(),
            on: OnExisting::Refuse,
            again: None,
        }
    }

    /// Install mod `id` again. `None`: no such mod.
    pub(crate) fn again(session: &Session, id: ModId) -> Option<Self> {
        let entry = session.mods().get(id)?;
        let file = session.meta(id).map(|m| m.installation_file.as_str()).unwrap_or_default();
        let downloads = session.instance.downloads_dir();
        let archives = previous_archives(&downloads, &session.mod_dir(&entry.dir_name()), file);
        let shown = if file.is_empty() { t(k::mods::NONE_RECORDED) } else { file };
        let missing = tf(k::mods::ARCHIVE_MISSING, &[("mod", &entry.name), ("archive", shown)]);
        let first = archives.first().cloned();
        let mut install = Self {
            archive: None,
            guess: Guess { name: entry.name.clone(), ..Guess::default() },
            mods_dir: session.instance.mods_dir(),
            on: OnExisting::Replace,
            again: Some(Again { archives, downloads, missing }),
        };
        if let Some(archive) = first {
            install.choose(archive);
        }
        Some(install)
    }

    pub(super) fn title(&self) -> &'static str {
        t(if self.again.is_some() { k::mods::REINSTALL_MOD } else { k::dialog::INSTALL_MOD })
    }

    /// Take another archive for the same mod: the version is the archive's, the name stays.
    fn choose(&mut self, archive: PathBuf) {
        let name = std::mem::take(&mut self.guess.name);
        self.guess = Guess { name, ..guess(&archive) };
        if let Some(again) = &mut self.again
            && !again.archives.contains(&archive)
        {
            again.archives.push(archive.clone());
        }
        self.archive = Some(archive);
    }

    pub(super) fn ui(&mut self, ui: &mut Ui) -> Outcome {
        /// Room for the labels in front of the fields.
        const LABEL: f32 = 110.0;
        let p = Palette::get(ui.ctx());
        if let Some(again) = &self.again {
            if let Some(archive) = sources(ui, again, self.archive.as_deref(), &p) {
                self.choose(archive);
            }
        } else if let Some(archive) = &self.archive {
            ui.label(RichText::new(archive.display().to_string()).small().color(p.text3));
        }
        // As its least size: a grid cuts `desired_width` to what the column had before.
        let width = (ui.available_width() - LABEL).max(200.0);
        egui::Grid::new("install").num_columns(2).show(ui, |ui| {
            ui.label(t(k::common::NAME));
            ui.add(egui::TextEdit::singleline(&mut self.guess.name).min_size(egui::vec2(width, 0.0)));
            ui.end_row();
            ui.label(t(k::common::VERSION));
            ui.add(egui::TextEdit::singleline(&mut self.guess.version));
            ui.end_row();
        });
        // MO2's question for a taken name: merge, replace, or (a new name) install beside it.
        let name = self.guess.name.trim();
        if !name.is_empty() && self.mods_dir.join(name).exists() {
            existing(ui, name, &mut self.on, &p);
        }
        let label = if self.again.is_some() { k::downloads::REINSTALL } else { k::common::INSTALL };
        buttons(ui, !name.is_empty() && self.archive.is_some(), t(label), true)
    }

    pub(super) fn action(mut self) -> Option<Action> {
        self.guess.name = self.guess.name.trim().to_owned();
        Some(Action::Install(self.archive?, self.guess, self.on))
    }
}

/// The archives to install from again; returns the one just chosen.
fn sources(ui: &mut Ui, again: &Again, current: Option<&Path>, p: &Palette) -> Option<PathBuf> {
    let mut chosen = None;
    if again.archives.is_empty() {
        ui.label(RichText::new(&again.missing).color(p.warn));
    }
    ScrollArea::vertical().id_salt("install_sources").max_height(ARCHIVES_HEIGHT).show(ui, |ui| {
        for archive in &again.archives {
            let name = archive.file_name().unwrap_or(archive.as_os_str()).to_string_lossy();
            let row = ui.radio(current == Some(archive.as_path()), name.as_ref());
            if row.on_hover_text(archive.display().to_string()).clicked() {
                chosen = Some(archive.clone());
            }
        }
    });
    if ui.add(Button::new(t(k::dialog::OTHER_ARCHIVE)).small()).clicked() {
        chosen = super::mod_menu::pick_archive_in(&again.downloads).or(chosen);
    }
    ui.add_space(6.0);
    chosen
}

fn existing(ui: &mut Ui, name: &str, on: &mut OnExisting, p: &Palette) {
    ui.add_space(4.0);
    ui.label(RichText::new(tf(k::dialog::MOD_EXISTS, &[("name", name)])).color(p.warn));
    // Merge first and chosen at first: it deletes nothing.
    const CHOICES: [OnExisting; 2] = [OnExisting::Merge, OnExisting::Replace];
    if *on == OnExisting::Refuse {
        *on = OnExisting::Merge;
    }
    let mut index = CHOICES.iter().position(|c| c == on).unwrap_or(0);
    let labels = [t(k::dialog::MERGE), t(k::dialog::REPLACE)];
    if widgets::segmented(ui, "install_existing", &mut index, &labels, true).changed() {
        *on = CHOICES[index];
    }
    ui.label(RichText::new(t(k::dialog::RENAME_HINT)).small().color(p.text3));
}

#[cfg(test)]
mod tests {
    use moon_core::{AppHome, GameRegistry, Instance, InstanceConfig};

    use super::*;

    #[test]
    fn a_reinstall_takes_the_old_archive_or_a_picked_one_under_the_mods_name() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join("home")).unwrap();
        let config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
        let instance = Instance::create(&home, &GameRegistry::default(), "I", config).unwrap();
        let downloads = instance.downloads_dir();
        std::fs::create_dir_all(&downloads).unwrap();
        for (name, archive) in [("Mine", "old.zip"), ("Lost", "gone.zip")] {
            let dir = instance.mods_dir().join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("meta.ini"), format!("[General]\ninstallationFile={archive}\n")).unwrap();
        }
        let old = downloads.join("old.zip");
        std::fs::write(&old, "").unwrap();
        let session = Session::open(instance, "Default").unwrap();
        let again = |name| Install::again(&session, session.mods().find(name).unwrap().id).unwrap();

        let mut install = again("Mine");
        assert_eq!(install.archive.as_ref(), Some(&old));
        let new = tmp.path().join("new.zip");
        install.choose(new.clone());
        assert_eq!(install.again.as_ref().unwrap().archives, [old, new.clone()]);
        let Some(Action::Install(archive, guess, on)) = install.action() else { panic!("nothing to install") };
        assert_eq!((archive, guess.name.as_str(), on), (new, "Mine", OnExisting::Replace));

        // Its archive is gone: nothing is installed until one is picked.
        assert!(again("Lost").action().is_none());

        // What the window shows of both.
        let texts = |mut install: Install| {
            let out = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
                install.ui(ui);
            });
            let mut texts = Vec::new();
            for shape in &out.shapes {
                if let egui::Shape::Text(text) = &shape.shape {
                    texts.push(text.galley.text().to_owned());
                }
            }
            out.drop_without_applying_deltas();
            texts.join("\n")
        };
        let shown = texts(again("Mine"));
        for text in ["old.zip", t(k::dialog::OTHER_ARCHIVE), t(k::dialog::MERGE), t(k::dialog::REPLACE)] {
            assert!(shown.contains(text), "{text} in {shown}");
        }
        assert!(texts(again("Lost")).contains("gone.zip"));
    }
}
