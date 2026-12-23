//! Transfer complete character saves directly between save directories.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use egui::Ui;
use egui_glass::{Button, Palette};
use moon_core::Session;
use moon_i18n::{k, t, tf};

pub(crate) fn refresh_id() -> egui::Id {
    egui::Id::unique("transferred_saves")
}

#[derive(Debug, Clone)]
pub(crate) struct Dialog {
    folders: Vec<(String, PathBuf)>,
    from: usize,
    to: usize,
    loaded: Option<usize>,
    groups: BTreeMap<String, Vec<PathBuf>>,
    selected: Option<String>,
    confirm_move: Option<bool>,
    replace: bool,
    error: Option<String>,
}

impl Dialog {
    pub(crate) fn new(session: &Session, profiles: &[String], selected: &str) -> Self {
        let instance = &session.instance;
        let mut folders = Vec::new();
        if let Some(shared) = instance.saves_dir() {
            folders.push((t(k::saves::SHARED_SAVES).to_owned(), shared));
        }
        let to = profiles.iter().position(|p| p == selected).map_or(0, |i| folders.len().saturating_add(i));
        for profile in profiles {
            folders.push((profile.clone(), instance.profiles_dir().join(profile).join("saves")));
        }
        let from = usize::from(to == 0 && folders.len() > 1);
        Self {
            folders,
            from,
            to,
            loaded: None,
            groups: BTreeMap::new(),
            selected: None,
            confirm_move: None,
            replace: false,
            error: None,
        }
    }

    fn read(&mut self, session: &Session) {
        self.groups.clear();
        self.error = None;
        self.selected = None;
        self.loaded = Some(self.from);
        let dir = &self.folders[self.from].1;
        let Ok(saves) = super::read_saves(dir, &session.instance.game) else {
            self.error = Some(t(k::game_form::INVALID_SAVE_GLOB).into());
            return;
        };
        for save in saves {
            let character = save.header.map(|h| h.player).filter(|s| !s.is_empty()).unwrap_or(save.name);
            if let Ok(rel) = save.path.strip_prefix(dir) {
                self.groups.entry(character).or_default().push(rel.to_owned());
            }
        }
        self.selected = self.groups.keys().next().cloned();
    }

    pub(crate) fn show(&mut self, ui: &mut Ui, session: &Session, busy: bool) -> Option<Plan> {
        if self.folders.len() < 2 {
            ui.label(t(k::saves::DIFFERENT_FOLDERS));
            return None;
        }
        let before = (self.from, self.to);
        ui.horizontal(|ui| {
            for (id, title, at) in
                [("from", k::saves::TRANSFER_FROM, &mut self.from), ("to", k::saves::TRANSFER_TO, &mut self.to)]
            {
                ui.label(t(title));
                egui::ComboBox::from_id_salt(id).width(174.0).selected_text(&self.folders[*at].0).show_ui(
                    ui,
                    egui_glass::frost::menu_contents(|ui| {
                        for (i, (label, dir)) in self.folders.iter().enumerate() {
                            ui.selectable_value(at, i, label).on_hover_text(dir.display().to_string());
                        }
                    }),
                );
            }
            if ui.add(Button::new(t(k::common::REFRESH)).small()).clicked() {
                self.loaded = None;
            }
        });
        if before != (self.from, self.to) || self.loaded.is_none() {
            self.confirm_move = None;
            self.replace = false;
        }
        if self.loaded != Some(self.from) {
            self.read(session);
        }
        let (from, source) = &self.folders[self.from];
        let (to, dest) = &self.folders[self.to];
        ui.small(t(k::saves::LOCAL_HINT));
        if self.from == self.to {
            ui.label(t(k::saves::DIFFERENT_FOLDERS));
            return None;
        }
        if let Some(error) = &self.error {
            ui.colored_label(Palette::get(ui.ctx()).danger, error);
            return None;
        }
        if self.groups.is_empty() {
            ui.label(tf(k::saves::NONE, &[("dir", &source.display().to_string())]));
            return None;
        }
        let height = (ui.available_height() - 130.0).max(90.0);
        ui.columns(2, |cols| {
            cols[0].strong(t(k::saves::CHARACTER));
            egui::ScrollArea::vertical().id_salt("characters").max_height(height).auto_shrink(false).show(
                &mut cols[0],
                |ui| {
                    for (name, files) in &self.groups {
                        if ui
                            .selectable_label(self.selected.as_ref() == Some(name), format!("{name} ({})", files.len()))
                            .clicked()
                        {
                            self.selected = Some(name.clone());
                            self.confirm_move = None;
                            self.replace = false;
                        }
                    }
                },
            );
            cols[1].strong(t(k::saves::FILE));
            egui::ScrollArea::both().id_salt("save_files").max_height(height).auto_shrink(false).show(
                &mut cols[1],
                |ui| {
                    if let Some(files) = self.selected.as_ref().and_then(|name| self.groups.get(name)) {
                        for file in files {
                            ui.add(egui::Label::new(file.display().to_string()).extend());
                        }
                    }
                },
            );
        });
        let name = self.selected.as_ref()?;
        let saves = self.groups.get(name)?;
        if ui.checkbox(&mut self.replace, t(k::saves::REPLACE_SAVES)).changed() {
            self.confirm_move = None;
        }
        if let Some(moving) = self.confirm_move {
            let action = t(if moving { k::saves::MOVE_SAVES } else { k::saves::COPY_SAVES });
            ui.label(tf(
                k::saves::TRANSFER_CONFIRM,
                &[("action", action), ("n", &saves.len().to_string()), ("character", name), ("from", from), ("to", to)],
            ));
            return ui
                .horizontal(|ui| {
                    if ui.add_enabled(!busy, Button::new(action).primary()).clicked() {
                        return Some(Plan {
                            source: source.clone(),
                            dest: dest.clone(),
                            saves: saves.clone(),
                            moving,
                            replace: self.replace,
                        });
                    }
                    if ui.add(Button::new(t(k::common::CANCEL))).clicked() {
                        self.confirm_move = None;
                    }
                    None
                })
                .inner;
        }
        ui.horizontal(|ui| {
            for (moving, label) in [(false, k::saves::COPY_SAVES), (true, k::saves::MOVE_SAVES)] {
                if ui.add_enabled(!busy, Button::new(t(label))).clicked() {
                    self.confirm_move = Some(moving);
                }
            }
        });
        None
    }
}

pub(crate) struct Plan {
    source: PathBuf,
    dest: PathBuf,
    saves: Vec<PathBuf>,
    moving: bool,
    replace: bool,
}

impl Plan {
    pub(crate) fn run(self) -> Result<(usize, usize), String> {
        self.transfer().map_err(|e| format!("{} → {}: {e}", self.source.display(), self.dest.display()))
    }

    fn transfer(&self) -> io::Result<(usize, usize)> {
        let source = self.source.canonicalize()?;
        fs::create_dir_all(&self.dest)?;
        let dest = self.dest.canonicalize()?;
        if source.starts_with(&dest) || dest.starts_with(&source) {
            return Err(io::Error::other(t(k::saves::OVERLAP)));
        }
        let mut skipped = 0usize;
        for rel in &self.saves {
            if !rel.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
                return Err(io::Error::other(t(k::saves::OVERLAP)));
            }
            let original = source.join(rel);
            let mut files = vec![original.clone()];
            if original
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("ess") || ext.eq_ignore_ascii_case("fos"))
            {
                files.extend(
                    ["skse", "f4se", "nvse", "fose", "obse"]
                        .map(|ext| original.with_extension(ext))
                        .into_iter()
                        .filter(|p| p.is_file()),
                );
            }
            let folder = dest.join(rel.parent().unwrap_or(Path::new("")));
            fs::create_dir_all(&folder)?;
            if !folder.canonicalize()?.starts_with(&dest) {
                return Err(io::Error::other(t(k::saves::OVERLAP)));
            }
            // Keep companion files together. Stage the complete set before replacing anything.
            let targets: Vec<_> = files.iter().map(|p| folder.join(p.file_name().unwrap_or_default())).collect();
            if !self.replace && targets.iter().any(|p| p.exists()) {
                skipped = skipped.saturating_add(1);
                continue;
            }
            let mut staged = Vec::new();
            for (path, target) in files.iter().zip(targets) {
                if !path.canonicalize()?.starts_with(&source) || target.is_dir() {
                    return Err(io::Error::other(t(k::saves::OVERLAP)));
                }
                let mut input = fs::File::open(path)?;
                let before = input.metadata()?;
                let mut temp = tempfile::NamedTempFile::new_in(&folder)?;
                let copied = io::copy(&mut input, &mut temp)?;
                if copied != before.len() || before.modified()? != input.metadata()?.modified()? {
                    return Err(io::Error::other(path.display().to_string()));
                }
                temp.as_file().set_modified(before.modified()?)?;
                temp.as_file().sync_all()?;
                staged.push((temp, target));
            }
            for (temp, target) in staged {
                if self.replace {
                    temp.persist(target)?;
                } else {
                    temp.persist_noclobber(target)?;
                }
            }
            if self.moving {
                for path in files {
                    fs::remove_file(path)?;
                }
            }
        }
        Ok((self.saves.len().saturating_sub(skipped), skipped))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_and_move_keep_companions_and_skip_the_whole_set_on_collision() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("A/saves");
        let dest = tmp.path().join("B/saves");
        fs::create_dir_all(source.join("nested")).unwrap();
        let save = PathBuf::from("nested/Save 1.ess");
        let extra = save.with_extension("skse");
        fs::write(source.join(&save), "character").unwrap();
        fs::write(source.join(&extra), "cosave").unwrap();
        let mut plan = Plan { source, dest, saves: vec![save.clone()], moving: false, replace: false };
        assert_eq!(plan.transfer().unwrap(), (1, 0));
        assert_eq!(fs::read_to_string(plan.dest.join(&extra)).unwrap(), "cosave");
        assert!(plan.source.join(&save).exists());
        fs::remove_file(plan.dest.join(&save)).unwrap();
        fs::write(plan.dest.join(&extra), "existing").unwrap();
        plan.moving = true;
        assert_eq!(plan.transfer().unwrap(), (0, 1));
        assert!(!plan.dest.join(&save).exists());
        assert_eq!(fs::read_to_string(plan.dest.join(&extra)).unwrap(), "existing");
        assert!(plan.source.join(&save).exists() && plan.source.join(&extra).exists());
        plan.replace = true;
        assert_eq!(plan.transfer().unwrap(), (1, 0));
        assert_eq!(fs::read_to_string(plan.dest.join(&save)).unwrap(), "character");
        assert_eq!(fs::read_to_string(plan.dest.join(&extra)).unwrap(), "cosave");
        assert!(!plan.source.join(&save).exists() && !plan.source.join(&extra).exists());
    }

    #[test]
    fn cannot_move_a_save_onto_itself() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().to_owned();
        fs::write(source.join("a.fos"), "save").unwrap();
        let plan = Plan { dest: source.clone(), source, saves: vec!["a.fos".into()], moving: true, replace: true };
        assert!(plan.transfer().is_err());
        assert_eq!(fs::read_to_string(tmp.path().join("a.fos")).unwrap(), "save");
    }
}
