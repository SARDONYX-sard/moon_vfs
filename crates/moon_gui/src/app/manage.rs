//! Mod and profile management actions: what the context menu and the dialogs ask for.
//!
//! The model does the work (`Session`, `Instance`); this module reports the result and keeps
//! the GUI caches (rows, profile names) in step.

use moon_i18n::{k, t, tf};
use std::path::PathBuf;

use moon_core::{BackupKind, Disposal, ModId, ModKind, Side};

use super::App;
use super::mod_updates::UpdateRule;
use crate::plugin_api::Request;

/// A management request.
#[derive(Debug, Clone)]
pub(crate) enum Manage {
    CreateMod {
        name: String,
        near: Option<(ModId, Side)>,
        separator: bool,
    },
    Rename(ModId, String),
    Remove(Vec<ModId>, Disposal),
    SetColor(ModId, Option<[u8; 3]>),
    SetUpdateRule(Vec<ModId>, UpdateRule),
    /// Replace a mod's meta data (version, notes, ...) from the information window.
    SetMeta(ModId, Box<moon_core::ModMeta>),
    /// Regular mods targeted by the header checkbox at the time of the click.
    SetAllVisible(Vec<ModId>, bool),
    OpenPath(PathBuf),
    /// Show a file selected in the file manager.
    Reveal(PathBuf),
    RevealMany(Vec<PathBuf>),
    /// New options of a profile (profile INIs, saves).
    SetProfileSettings(String, Box<moon_core::instance::ProfileSettings>),
    CreateProfile(String),
    CopyProfile(String, String),
    RenameProfile(String, String),
    RemoveProfile(String),
    /// Reorder the open profile like another one, keeping the checks.
    OrderLike(String),
    /// Every other profile follows this one's mod order.
    AllFollow(String),
    /// MO2's "Send to": move mods to a place in the list.
    SendTo(Vec<ModId>, SendTo),
    MovePlugins(Vec<String>, usize),
    /// Sort mods by name among themselves (`true`: descending), in the places they hold.
    SortByName(Vec<ModId>, bool),
    /// Fold or unfold every separator group.
    SetAllCollapsed(bool),
    HideFiles(ModId, Vec<String>),
    /// See [`Request::MoveFile`].
    MoveFile(Option<ModId>, String, String),
    UnhideFiles(ModId, Vec<String>),
    /// Remove a file or folder of a mod (`None`: of the overwrite directory) from the disk.
    DeleteFile(Option<ModId>, String, Disposal),
    /// MO2's "Restore hidden files" of these mods.
    RestoreHidden(Vec<ModId>),
    Backup(BackupKind),
    RestoreBackup(BackupKind, String),
    RemoveBackup(BackupKind, String),
    /// MO2's overwrite row: make a mod of its content, move it into a mod, or clear it.
    ModFromOverwrite(String),
    /// `None`: all of it; else one file or folder.
    MoveOverwrite(ModId, Option<String>),
    ClearOverwrite(Disposal),
    /// Write the values of a JSON export into the store (Settings › Data).
    ImportStore(PathBuf),
}

/// Where "Send to" moves mods.
#[derive(Debug, Clone, Copy)]
pub(crate) enum SendTo {
    Top,
    Bottom,
    /// The priority typed in (clamped to the list).
    Priority(usize),
    /// The end of a separator's group.
    Separator(ModId),
    /// Before the lowest priority mod the selection shares a file with.
    FirstConflict,
    /// After the highest priority mod the selection shares a file with.
    LastConflict,
}

/// The message for files removed this way.
const fn files_gone(how: Disposal) -> moon_i18n::Key {
    match how {
        Disposal::RecycleBin => k::status::MOVED_FILES_TO_BIN,
        Disposal::Permanent => k::status::DELETED_FILES,
    }
}

impl App {
    pub(super) fn manage(&mut self, request: Manage) {
        #[cfg(windows)]
        if matches!(request, Manage::OpenPath(_) | Manage::Reveal(_) | Manage::RevealMany(_)) {
            // Releasing Alt is itself input and can revoke Explorer's foreground
            // permission before it finishes opening. Let that event wake the UI.
            if self.ctx.input(|i| i.focused && i.modifiers.alt) {
                self.actions.push(super::Action::Manage(request));
                return;
            }
            if matches!(request, Manage::Reveal(_) | Manage::RevealMany(_))
                || matches!(&request, Manage::OpenPath(path) if path.is_dir())
            {
                super::reveal::allow_shell_foreground();
            }
        }
        match &request {
            Manage::OpenPath(path) => {
                if let Err(e) = open::that_detached(path) {
                    self.error(format!("{}: {e}", path.display()));
                }
                return;
            }
            Manage::RevealMany(paths) => {
                if let Err(e) = super::reveal::reveal_many(paths) {
                    self.error(e.to_string());
                }
                return;
            }
            Manage::Reveal(path) => {
                if let Err(e) = super::reveal::reveal(path) {
                    self.error(format!("{}: {e}", path.display()));
                }
                return;
            }
            Manage::ImportStore(path) => {
                // What is open (settings, the session) was read before: a restart reads the rest.
                match std::fs::read_to_string(path)
                    .map_err(|e| e.to_string())
                    .and_then(|json| self.home.store().import_json(&json).map_err(|e| e.to_string()))
                {
                    Ok(n) => self.info(tf(k::settings::IMPORTED_DATA, &[("n", &n.to_string())])),
                    Err(e) => self.error(format!("{}: {e}", path.display())),
                }
                return;
            }
            _ => {}
        }
        let profiles_changed = matches!(
            request,
            Manage::SetProfileSettings(..)
                | Manage::AllFollow(_)
                | Manage::CreateProfile(_)
                | Manage::CopyProfile(..)
                | Manage::RenameProfile(..)
                | Manage::RemoveProfile(_)
        );
        // MO2 opens a profile as soon as it is created or copied.
        let open_profile = match &request {
            Manage::CreateProfile(name) | Manage::CopyProfile(_, name) => Some(name.trim().to_owned()),
            _ => None,
        };
        let result = match request {
            Manage::OpenPath(_) | Manage::Reveal(_) | Manage::RevealMany(_) | Manage::ImportStore(_) => {
                Ok(String::new())
            }
            Manage::SetProfileSettings(name, edited) => self.with_session(|s| {
                // Only the dialog's controls: the dialog's copy of the rest (folded
                // separators...) may be older than the store.
                let before = s.instance.profile_settings(&name)?;
                let settings = moon_core::instance::ProfileSettings {
                    local_inis: edited.local_inis,
                    local_saves: edited.local_saves,
                    archive_invalidation: edited.archive_invalidation,
                    sync_order: edited.sync_order,
                    order_from: edited.order_from.clone(),
                    ..before.clone()
                };
                s.instance.apply_profile_settings(&name, &settings)?;
                // Started following, or another source: the order comes now, not at the next
                // move in the source.
                if settings.follows().is_some() && settings.follows() != before.follows() {
                    s.follow_now(&name)?;
                }
                Ok(String::new())
            }),
            Manage::AllFollow(from) => self.with_session(|s| {
                s.all_follow(&from)?;
                Ok(tf(k::status::ALL_FOLLOW, &[("name", &from)]))
            }),
            Manage::OrderLike(name) => self.with_session(|s| {
                let moved = s.order_like_profile(&name)?;
                let key = if moved { k::status::ORDERED_LIKE } else { k::status::ALREADY_ORDERED_LIKE };
                Ok(tf(key, &[("name", &name)]))
            }),
            Manage::MovePlugins(names, index) => return self.edit_plugins(|list| list.move_to(&names, index)),
            Manage::SendTo(ids, to) => self.with_session(|s| {
                let bounds = s.conflict_bounds(&ids);
                s.edit(|list| match to {
                    SendTo::FirstConflict => {
                        bounds.is_some_and(|(first, _)| list.move_relative(&ids, first, Side::Before))
                    }
                    SendTo::LastConflict => bounds.is_some_and(|(_, last)| list.move_relative(&ids, last, Side::After)),
                    SendTo::Top => list.move_to(&ids, 0),
                    SendTo::Bottom | SendTo::Priority(usize::MAX) => list.move_to(&ids, usize::MAX),
                    SendTo::Priority(n) => list.move_to(&ids, n),
                    SendTo::Separator(sep) => {
                        // Before the next separator, or at the bottom when it is the last group.
                        let entries = list.entries();
                        let start =
                            entries.iter().position(|e| e.id == sep).map_or(entries.len(), |i| i.saturating_add(1));
                        let next = entries[start..]
                            .iter()
                            .find(|e| e.kind == ModKind::Separator && !ids.contains(&e.id))
                            .map(|e| e.id);
                        match next {
                            Some(next) => list.move_relative(&ids, next, Side::Before),
                            None => list.move_to(&ids, usize::MAX),
                        }
                    }
                });
                s.save().map(|()| String::new())
            }),
            Manage::SortByName(ids, descending) => self.with_session(|s| {
                s.edit(|list| list.sort_by_name(&ids, descending));
                s.save().map(|()| String::new())
            }),
            Manage::SetAllCollapsed(collapsed) => {
                let view = &mut self.settings.view;
                view.collapsed.clear();
                if collapsed && let Some(session) = &self.session {
                    view.collapsed
                        .extend(session.mods().entries().iter().filter(|e| e.kind == ModKind::Separator).map(|e| e.id));
                }
                self.save_collapsed();
                Ok(String::new())
            }
            Manage::HideFiles(id, rels) => self.with_session(|s| {
                let rels: Vec<&str> = rels.iter().map(String::as_str).collect();
                s.hide_files(id, &rels).map(|()| tf(k::status::HID_FILES, &[("n", &rels.len().to_string())]))
            }),
            Manage::UnhideFiles(id, rels) => self.with_session(|s| {
                let rels: Vec<&str> = rels.iter().map(String::as_str).collect();
                s.unhide_files(id, &rels).map(|()| tf(k::status::UNHID_FILES, &[("n", &rels.len().to_string())]))
            }),
            Manage::MoveFile(id, from, to) => self.with_session(|s| {
                let folder = if to.is_empty() { t(k::mod_files::TOP_FOLDER) } else { &to };
                s.move_file(id, &from, &to).map(|()| tf(k::status::MOVED_FILE, &[("name", &from), ("folder", folder)]))
            }),
            Manage::DeleteFile(id, rel, how) => self
                .with_session(|s| s.delete_file(id, &rel, how).map(|n| tf(files_gone(how), &[("n", &n.to_string())]))),
            Manage::RestoreHidden(ids) => self.with_session(|s| {
                s.restore_hidden(&ids).map(|n| tf(k::status::RESTORED_HIDDEN, &[("n", &n.to_string())]))
            }),
            Manage::Backup(kind) => {
                self.with_session(|s| s.create_backup(kind).map(|_| t(k::status::BACKUP_CREATED).to_owned()))
            }
            Manage::RestoreBackup(kind, key) => {
                let label = moon_core::backup_label(&key);
                self.with_session(|s| {
                    s.restore_backup(kind, &key).map(|()| tf(k::status::RESTORED_BACKUP, &[("label", &label)]))
                })
            }
            Manage::RemoveBackup(kind, key) => {
                let removed = self.with_session(|s| s.remove_backup(kind, &key).map(|()| String::new()));
                self.open_backups(kind);
                removed
            }
            Manage::CreateMod { name, near, separator } => self.with_session(|s| {
                let id = if separator { s.create_separator(&name, near) } else { s.create_mod(&name, near) };
                id.map(|_| tf(k::status::CREATED, &[("name", &name)]))
            }),
            Manage::Rename(id, name) => {
                self.with_session(|s| s.rename_mod(id, &name).map(|()| tf(k::status::RENAMED_TO, &[("name", &name)])))
            }
            Manage::Remove(ids, how) => {
                let result = self.with_session(|s| {
                    let done = match how {
                        Disposal::RecycleBin => k::status::MOVED_MODS_TO_BIN,
                        Disposal::Permanent => k::status::DELETED_MODS,
                    };
                    s.remove_mods(&ids, how).map(|n| tf(done, &[("n", &n.to_string())]))
                });
                if let Some(session) = &self.session {
                    self.selection.retain_existing(session.mods());
                }
                result
            }
            Manage::ModFromOverwrite(name) => self.with_session(|s| {
                s.create_mod_from_overwrite(&name).map(|_| tf(k::status::CREATED, &[("name", &name)]))
            }),
            Manage::MoveOverwrite(id, rel) => self.move_overwrite(id, rel.as_deref()),
            Manage::ClearOverwrite(how) => {
                self.with_session(|s| s.clear_overwrite(how).map(|n| tf(files_gone(how), &[("n", &n.to_string())])))
            }
            Manage::SetMeta(id, meta) => {
                self.with_session(|s| s.set_meta(id, *meta).map(|()| t(k::status::SAVED).to_owned()))
            }
            Manage::SetColor(id, color) => self.with_session(|s| {
                let mut meta = s.meta(id).cloned().unwrap_or_default();
                meta.color = color;
                s.set_meta(id, meta).map(|()| String::new())
            }),
            Manage::SetUpdateRule(ids, rule) => self.with_session(|s| {
                for id in ids {
                    let Some(mut meta) = s.meta(id).cloned() else { continue };
                    rule.apply(&mut meta);
                    if s.meta(id) != Some(&meta) {
                        s.set_meta(id, meta)?;
                    }
                }
                Ok(String::new())
            }),
            Manage::SetAllVisible(ids, enabled) => self.with_session(|s| {
                s.edit(|list| list.set_enabled(&ids, enabled));
                s.save().map(|()| String::new())
            }),
            Manage::CreateProfile(name) => {
                self.with_instance(|i| {
                    // `create_profile` replaces: a taken name would empty that profile.
                    if i.profile_names()?.contains(&name) {
                        return Err(moon_core::Error::Invalid(format!("profile `{name}` already exists")));
                    }
                    i.create_profile(&name, Default::default()).map(drop)
                })
            }
            Manage::CopyProfile(from, to) => self.with_instance(|i| i.copy_profile(&from, &to).map(drop)),
            Manage::RenameProfile(from, to) => {
                let renamed = self.with_instance(|i| i.rename_profile(&from, &to));
                // The open profile keeps its list; only its name and folder change.
                if renamed.is_ok()
                    && let Some(session) = &mut self.session
                    && session.profile.name == from
                {
                    to.trim().clone_into(&mut session.profile.name);
                    session.profile.dir = session.instance.profiles_dir().join(to.trim());
                }
                renamed
            }
            Manage::RemoveProfile(name) => {
                if self.session.as_ref().is_some_and(|s| s.profile.name == name) {
                    Err(t(k::profiles::OPEN_PROFILE_NOT_DELETABLE).to_owned())
                } else {
                    self.with_instance(|i| i.remove_profile(&name))
                }
            }
        };
        if profiles_changed {
            self.refresh_follows();
        }
        self.rows.invalidate();
        match result {
            Ok(message) if !message.is_empty() => self.info(message),
            Ok(_) => {
                if let Some(name) = open_profile {
                    self.apply(super::Action::SwitchProfile(name));
                }
            }
            Err(e) => self.error(e),
        }
    }

    fn with_session(
        &mut self,
        f: impl FnOnce(&mut moon_core::Session) -> moon_core::Result<String>,
    ) -> Result<String, String> {
        let Some(session) = &mut self.session else { return Ok(String::new()) };
        f(session).map_err(|e| e.to_string())
    }

    /// Run a profile operation, then refresh the profile names.
    fn with_instance(
        &mut self,
        f: impl FnOnce(&mut moon_core::Instance) -> moon_core::Result<()>,
    ) -> Result<String, String> {
        let Some(session) = &mut self.session else { return Ok(String::new()) };
        f(&mut session.instance).map_err(|e| e.to_string())?;
        self.profiles = session.instance.profile_names().unwrap_or_default();
        Ok(String::new())
    }
}

impl App {
    /// Open the backup list of the open profile.
    pub(crate) fn open_backups(&mut self, kind: BackupKind) {
        let Some(session) = &self.session else { return };
        match session.backups(kind) {
            Ok(keys) => {
                self.dialog = Some(crate::ui::dialogs::Dialog::Backups { kind, keys, selected: None });
            }
            Err(e) => self.error(e.to_string()),
        }
    }

    /// Carry out a panel's request.
    pub(super) fn request(&mut self, request: Request) {
        match request {
            Request::Install(archive) => self.ask_install(archive),
            Request::AddExecutable(path) => self.add_data_executable(&path),
            Request::PreviewMember(path, name) => {
                self.preview = Some(crate::ui::preview::Preview::member(&self.ctx, path, name));
            }
            Request::Preview(path) => self.preview = Some(crate::ui::preview::Preview::open(&self.ctx, path)),
            Request::OpenPath(path) => self.manage(Manage::OpenPath(path)),
            Request::RevealMany(paths) => self.manage(Manage::RevealMany(paths)),
            Request::Reveal(path) => self.manage(Manage::Reveal(path)),
            Request::Trash(paths) => match trash::delete_all(&paths) {
                Ok(()) => self.info(tf(k::status::MOVED_FILES_TO_BIN, &[("n", &paths.len().to_string())])),
                Err(e) => self.error(e.to_string()),
            },
            Request::Rescan => self.actions.push(super::Action::Rescan),
            Request::EditorVim(vim) => {
                self.settings.editor_vim = vim;
                self.actions.push(super::Action::SaveSettings);
            }
            Request::QueryNexus(path) => self.query_nexus(super::NexusTarget::Download, path, false),
            Request::ModInfo(id) => self.actions.push(super::Action::ModInfo(id)),
            Request::Select(id) => {
                self.selection.click(id, false, false, &[]);
                self.rows.scroll_to(id);
            }
            Request::HideFiles(id, rels) => self.manage(Manage::HideFiles(id, rels)),
            Request::UnhideFiles(id, rels) => self.manage(Manage::UnhideFiles(id, rels)),
            Request::SendOverwrite(rel) => {
                if let Some(session) = &self.session {
                    self.dialog = Some(crate::ui::dialogs::Dialog::move_overwrite(session, &self.settings, Some(rel)));
                }
            }
            Request::DeleteFile(id, rel) => self.ask_delete_file(id, rel),
            Request::MoveFile(id, from, to) => self.manage(Manage::MoveFile(id, from, to)),
            Request::EnableMods(ids) => self.edit(|m| m.set_enabled(&ids, true)),
            Request::SetPluginsEnabled(names, enabled) => {
                self.edit_plugins(|list| list.set_enabled(&names, enabled));
            }
            Request::MovePlugins(names, index) => self.manage(Manage::MovePlugins(names, index)),
            Request::AskPluginPriority(names) => {
                use crate::ui::dialogs::{Dialog, Then};
                self.dialog = Some(Dialog::Prompt {
                    title: t(k::mods::SET_PRIORITY),
                    text: String::new(),
                    then: Then::PluginPriority(names),
                });
            }
            Request::SetPluginsLocked(names, locked) => {
                if let Some(session) = &mut self.session
                    && let Err(e) = session.set_plugins_locked(&names, locked)
                {
                    self.error(format!("Plugins: {e}"));
                }
            }
            Request::SortPlugins => self.loot_sort(),
            Request::BackupPlugins => self.manage(Manage::Backup(BackupKind::Plugins)),
            Request::RestorePlugins => self.open_backups(BackupKind::Plugins),
            Request::CancelDownload(id) => self.cancel_download(id),
            Request::WriteFile(path, bytes) => match std::fs::write(&path, bytes) {
                Ok(()) => self.info(tf(k::status::SAVED_PATH, &[("path", &path.display().to_string())])),
                Err(e) => self.error(format!("{}: {e}", path.display())),
            },
        }
    }

    /// Move the overwrite's content, or `rel` of it, into a mod, and remember that mod.
    fn move_overwrite(&mut self, id: ModId, rel: Option<&str>) -> Result<String, String> {
        let Some(session) = &self.session else { return Ok(String::new()) };
        let Some(name) = session.mods().get(id).map(|e| e.name.clone()) else { return Ok(String::new()) };
        let instance = session.instance.name().to_owned();
        let moved = self.with_session(|s| match rel {
            Some(rel) => s
                .move_overwrite_path_to(id, rel)
                .map(|()| tf(k::status::MOVED_FILE, &[("name", rel), ("folder", &name)])),
            None => s.move_overwrite_to(id).map(|()| tf(k::status::OVERWRITE_MOVED, &[("name", &name)])),
        })?;
        self.settings.overwrite_mod.insert(instance, name);
        self.actions.push(super::Action::SaveSettings);
        Ok(moved)
    }

    /// Ask before a file or folder leaves the disk; a folder's files are listed.
    fn ask_delete_file(&mut self, id: Option<ModId>, rel: String) {
        use crate::ui::{
            dialogs::Dialog,
            remove_dialog::{Removal, Remove},
        };
        let Some(session) = &self.session else { return };
        let files = session.files_at(id, &rel);
        let names = if files == [rel.as_str()] { Vec::new() } else { files.into_iter().map(str::to_owned).collect() };
        let title = t(k::mod_files::DELETE_TITLE);
        self.dialog = Some(Dialog::Remove(Remove::new(title, rel.clone(), names, Removal::File(id, rel))));
    }

    /// Change the load order and store it; a failure goes to the status line.
    fn edit_plugins(&mut self, edit: impl FnOnce(&mut moon_core::plugins::PluginList)) {
        let Some(session) = &mut self.session else { return };
        if let Err(e) = session.edit_plugins(edit) {
            self.error(format!("Plugins: {e}"));
        }
    }

    /// Open the install dialog for an archive, with the name guessed from the file name.
    pub(crate) fn ask_install(&mut self, archive: PathBuf) {
        // A plain install goes where installs go; "Install mod above" sets this again after.
        self.install_near = None;
        let Some(session) = &self.session else { return };
        let install = crate::ui::install_dialog::Install::new(session, archive);
        self.dialog = Some(crate::ui::dialogs::Dialog::Install(Box::new(install)));
    }

    /// Archives dropped onto the window are installed, as in MO2. One archive opens the
    /// install dialog; several are installed under their guessed names.
    pub(super) fn take_dropped_files(&mut self) {
        let dropped: Vec<PathBuf> = self.ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path())
                .filter(|p| moon_archive::is_archive(p) || moon_core::moon_flagrum::fmod::is_package(p) || p.is_dir())
                .map(PathBuf::from)
                .collect()
        });
        if self.session.is_none() || dropped.is_empty() {
            return;
        }
        // Dropped on a row: the mods go there (the first one, and each next after it).
        let near = self.rows.take_file_target().map(|t| (t.row, t.list_side(&self.settings.view)));
        match dropped.as_slice() {
            [] => {}
            [one] => {
                self.ask_install(one.clone());
                self.install_near = near;
            }
            many => {
                self.install_near = near;
                self.install_chain = if near.is_some() { many.len().saturating_sub(1) } else { 0 };
                for archive in many {
                    let guess = moon_core::install::guess(archive);
                    self.actions.push(super::Action::Install(
                        archive.clone(),
                        guess,
                        moon_core::install::OnExisting::Refuse,
                    ));
                }
            }
        }
    }
}
