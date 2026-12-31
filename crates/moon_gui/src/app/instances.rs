//! The instance manager's commands: game candidates, create, rename, remove.

use moon_core::{
    Disposal,
    instance::{DataFolder, GameCandidate},
};
use moon_i18n::{k, t, tf};

use super::App;
use crate::ui::instance_manager::InstanceManager;

#[derive(Debug, Clone)]
pub(crate) enum InstanceOp {
    /// Make an instance of a supported game the manager listed.
    Create(Box<GameCandidate>),
    Rename(String, String),
    SetPath(String, bool, std::path::PathBuf),
    /// Forget an instance and delete the folders given; the others stay on the disk.
    Remove(String, Vec<DataFolder>, Disposal),
}

impl App {
    /// Open the instance manager on the open instance.
    pub(super) fn open_instance_manager(&mut self) {
        if self.instance_manager.is_none() {
            let current = self.session.as_ref().map(|s| s.instance.name().to_owned());
            self.instance_manager = Some(InstanceManager::new(current));
        }
    }

    /// List the supported games without an instance in the manager; nothing is created.
    pub(super) fn detect_supported_games(&mut self) {
        match moon_core::instance::supported_candidates(&self.home, &self.games) {
            Ok(found) => {
                self.open_instance_manager();
                if let Some(manager) = &mut self.instance_manager {
                    manager.candidates = Some(found);
                }
            }
            Err(e) => self.error(e.to_string()),
        }
    }

    pub(super) fn instance_op(&mut self, op: InstanceOp) {
        let result = match op {
            InstanceOp::Create(candidate) => candidate.create(&self.home, &self.games).map(|instance| {
                let name = instance.name().to_owned();
                if let Some(m) = &mut self.instance_manager {
                    if let Some(found) = m.candidates.as_mut() {
                        found.retain(|c| c.game.id != candidate.game.id);
                    }
                    m.select(Some(name.clone()));
                }
                tf(k::instances::CREATED, &[("name", &name)])
            }),
            InstanceOp::Rename(from, to) => self.rename_instance(&from, &to),
            InstanceOp::SetPath(name, game, path) => self.set_instance_path(&name, game, path),
            InstanceOp::Remove(name, folders, how) => self.remove_instance(&name, &folders, how),
        };
        self.instances = self.home.instance_names().unwrap_or_default();
        match result {
            Ok(message) if message.is_empty() => {}
            Ok(message) => self.info(message),
            Err(e) => self.error(e.to_string()),
        }
    }

    fn remove_instance(&mut self, name: &str, folders: &[DataFolder], how: Disposal) -> moon_core::Result<String> {
        // Looked up again, not taken from the window: an instance made since may share a folder.
        let mut paths = Vec::with_capacity(folders.len());
        if !folders.is_empty() {
            if !self.instance_paths_editable() {
                return Err(moon_core::Error::Invalid(t(k::instances::BUSY).to_owned()));
            }
            let own = self.home.own_folders(name)?;
            paths.extend(own.into_iter().filter(|f| folders.contains(&f.folder)).map(|f| f.path));
        }

        if self.session.as_ref().is_some_and(|s| s.instance.name() == name) {
            self.apply(super::Action::CloseInstance);
        }
        self.home.remove_instance(name)?;
        self.settings.mod_scroll.remove(name);
        self.settings.overwrite_mod.remove(name);

        // After the rows are gone: a failed delete leaves files, never a half instance.
        if paths.is_empty() {
            return Ok(tf(k::instances::REMOVED, &[("name", name)]));
        }
        self.jobs.remove_instance_folders(name.to_owned(), self.home.instance_dir(name), paths, how);
        // The task line tells what happens from here.
        Ok(String::new())
    }

    pub(crate) fn instance_paths_editable(&self) -> bool {
        self.running.is_none()
            && !self.jobs.is_busy()
            && !self.downloading()
            && !self.mod_edit_is_running()
            && !self.sorting
            && self.fomod.is_none()
            && self.place_ask.is_none()
    }

    fn set_instance_path(&mut self, name: &str, game: bool, path: std::path::PathBuf) -> moon_core::Result<String> {
        if let Some(manager) = &mut self.instance_manager {
            manager.select(Some(name.to_owned()));
        }
        if !self.instance_paths_editable() || !path.is_absolute() || !path.is_dir() {
            return Err(moon_core::Error::Invalid(format!("Cannot change instance path: {}", path.display())));
        }

        let mut instance = moon_core::Instance::open(&self.home, &self.games, name)?;
        if game {
            instance.config.game_dir = path;
        } else {
            instance.config.base_dir = if path == instance.dir() { None } else { Some(path) };
        }
        instance.save()?;
        self.exe_icons.refresh();

        if self.session.as_ref().is_some_and(|s| s.instance.name() == name) {
            self.open_instance(name);
        }
        Ok(format!("Saved {name}"))
    }

    /// Rename, closing the instance first when it is the open one and opening it again after.
    fn rename_instance(&mut self, from: &str, to: &str) -> moon_core::Result<String> {
        let reopen = self.session.as_ref().is_some_and(|s| s.instance.name() == from);
        if reopen {
            self.apply(super::Action::CloseInstance);
        }
        let renamed = self.home.rename_instance(from, to);
        let to = to.trim();
        if renamed.is_ok()
            && let Some(offset) = self.settings.mod_scroll.remove(from)
        {
            self.settings.mod_scroll.insert(to.to_owned(), offset);
        }
        if renamed.is_ok()
            && let Some(name) = self.settings.overwrite_mod.remove(from)
        {
            self.settings.overwrite_mod.insert(to.to_owned(), name);
        }
        let open = if renamed.is_ok() { to } else { from };
        if reopen {
            self.open_instance(open);
        }
        renamed?;
        if let Some(m) = &mut self.instance_manager {
            m.select(Some(to.to_owned()));
        }
        Ok(tf(k::instances::RENAMED, &[("from", from), ("to", to)]))
    }
}
