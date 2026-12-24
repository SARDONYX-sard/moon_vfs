//! The instance manager's commands: game candidates, create, rename, remove.

use moon_core::instance::GameCandidate;
use moon_i18n::{k, tf};

use super::App;
use crate::ui::instance_manager::InstanceManager;

#[derive(Debug, Clone)]
pub(crate) enum InstanceOp {
    /// Make an instance of a supported game the manager listed.
    Create(Box<GameCandidate>),
    Rename(String, String),
    SetPath(String, bool, std::path::PathBuf),
    /// Forget an instance; its folders stay, except the mods folder given (moved to the
    /// recycle bin; only one `AppHome::own_mods_dir` allows).
    Remove(String, Option<std::path::PathBuf>),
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
            InstanceOp::Remove(name, mods) => {
                if self.session.as_ref().is_some_and(|s| s.instance.name() == name) {
                    self.apply(super::Action::CloseInstance);
                }
                self.home.remove_instance(&name).and_then(|()| {
                    // After the rows are gone: a failed move leaves files, never a half instance.
                    if let Some(dir) = mods {
                        trash::delete(&dir)
                            .map_err(|e| moon_core::Error::Invalid(format!("{}: {e}", dir.display())))?;
                    }
                    Ok(tf(k::instances::REMOVED, &[("name", &name)]))
                })
            }
        };
        self.instances = self.home.instance_names().unwrap_or_default();
        match result {
            Ok(message) => self.info(message),
            Err(e) => self.error(e.to_string()),
        }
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
