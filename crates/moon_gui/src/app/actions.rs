//! Everything the UI can ask for, and how it is carried out.

use crate::ui::log_window::Kind;
use egui_glass::widgets::ToastLevel;
use moon_core::{Instance, ModId, mo2};
use moon_deploy::LaunchSpec;
use moon_grid::DropTarget;
use moon_i18n::{k, t, tf};

use super::App;
use crate::jobs::{Done, Launch};

#[derive(Debug, Clone)]
pub(crate) enum Action {
    OpenInstance(String),
    /// Copy the MO2 profiles of the open instance's profiles folder again, then reopen.
    ImportMo2Profiles,
    /// Ask Nexus for the latest version of the mods with a Nexus id: these, or every one.
    CheckUpdates(Option<Vec<ModId>>),
    /// Update mods from Nexus: these, or every one the last check found an update for.
    UpdateMods(Option<Vec<ModId>>),
    CloseInstance,
    SwitchProfile(String),
    Rescan,
    SetEnabled(Vec<ModId>, bool),
    /// Flip the mods to the opposite of the clicked one's state (checkbox on a selection).
    Toggle(Vec<ModId>, ModId),
    ToggleCollapsed(ModId),
    Drop(Vec<ModId>, DropTarget),
    /// Run an executable of the instance by its index.
    Run(usize),
    SelectProgram(usize),
    /// List the supported games without an instance in the instance manager.
    DetectSupportedGames,
    /// Open the instance manager.
    InstanceManager,
    /// Create, rename or remove an instance.
    Instances(super::InstanceOp),
    ImportMo2,
    /// Read game definitions from MO2's game plugins.
    ImportMo2Games,
    /// Take the open game's mods out of Reloaded-II's mods folder.
    /// Take the open game's mods from its mod loader (Reloaded-II, Flagrum).
    ImportFromLoader,
    ExportMo2,
    SaveSettings,
    /// Run a Lua plugin's tool, by plugin id.
    LuaTool(String),
    RunLuaModCommand(String, String, ModId),
    /// Look a mod's archive up on Nexus by its MD5 (MO2's "Query info").
    QueryNexus(ModId),
    /// Select the overwrite row: the Files tab lists what games and tools wrote there.
    SelectOverwrite(bool),
    OverwriteInfo,
    /// Mod and profile management (see `manage`).
    Manage(super::Manage),
    /// Install an archive as a mod (after the install dialog): guessed or edited name, and what
    /// to do with a mod of that name.
    Install(std::path::PathBuf, moon_core::install::Guess, moon_core::install::OnExisting),
    ModTool(super::mod_tools::ModTool),
    /// Show a dialog.
    Open(crate::ui::dialogs::Dialog),
    /// Store the open instance's edited configuration (instance settings window).
    SaveInstance(Box<moon_core::InstanceConfig>),
    SaveAndImport(Box<moon_core::InstanceConfig>),
    /// Store an edited game definition (the settings' Game tab) as the user's own.
    SaveGame(Box<moon_core::GameDef>),
    /// Open the information window of a mod.
    ModInfo(ModId),
    HiddenFiles(ModId),
    /// Go to a plugin in the Plugins tab, by name.
    ShowPlugin(String),
    /// Go to a mod in the list.
    ShowMod(ModId),
    /// Drop plugins whose files are gone from the load order, by name.
    ForgetPlugins(Vec<String>),
    ReloadedSettings(ModId),
    /// Open the executables window with a program selected.
    EditExecutables(usize),
    /// Open the settings window at a tab (`ui::settings_window::tab`).
    OpenSettings(usize),
    /// Open the backup list of the mod list or load order.
    Backups(moon_core::BackupKind),
    /// Show (or stop showing) a program on the tool bar.
    PinExecutable(usize, Option<moon_core::instance::config::ToolbarSide>),
    /// Create a desktop or Start menu shortcut for a program.
    Shortcut(usize, super::shortcut::Place),
}

impl App {
    pub(super) fn apply(&mut self, action: Action) {
        if self.mod_edit_is_running()
            && matches!(
                &action,
                Action::OpenInstance(_)
                    | Action::CloseInstance
                    | Action::SwitchProfile(_)
                    | Action::Run(_)
                    | Action::Rescan
                    | Action::Manage(_)
                    | Action::Install(..)
                    | Action::ModTool(_)
                    | Action::SaveInstance(_)
                    | Action::SaveAndImport(_)
                    | Action::ImportFromLoader
            )
        {
            return;
        }
        match action {
            Action::OpenInstance(name) => self.open_instance(&name),
            Action::ImportMo2Profiles => {
                let Some(session) = &self.session else { return };
                match session.instance.import_mo2_profiles() {
                    Ok(names) if names.is_empty() => {
                        let dir = session.instance.profiles_dir().display().to_string();
                        self.info(tf(k::status::NO_MO2_PROFILE, &[("dir", &dir)]));
                    }
                    Ok(names) => {
                        let name = session.instance.name().to_owned();
                        self.info(tf(k::status::IMPORTED_PROFILES, &[("names", &names.join(", "))]));
                        self.open_instance(&name);
                    }
                    Err(e) => self.error(e.to_string()),
                }
            }
            Action::SaveInstance(config) => self.save_instance(*config, false),
            Action::SaveAndImport(config) => self.save_instance(*config, true),
            Action::SaveGame(def) => self.save_game(*def),
            Action::Backups(kind) => self.open_backups(kind),
            Action::Shortcut(index, place) => {
                let Some(session) = &self.session else { return };
                let Some(exe) = session.instance.config.executables.get(index) else { return };
                let icon = session.instance.expand(&exe.binary);
                match super::shortcut::create(place, session.instance.name(), &exe.title, &icon) {
                    Ok(path) => self.info(format!("Created {}", path.display())),
                    Err(e) => self.error(format!("Shortcut: {e}")),
                }
            }
            Action::QueryNexus(id) => {
                let Some(session) = &self.session else { return };
                let Some(entry) = session.mods().get(id) else { return };
                let Some(archive) = super::nexus_info::mod_archive(session, id) else {
                    return self.error(tf(k::nexus::ARCHIVE_NOT_FOUND, &[("name", &entry.name)]));
                };
                let target = super::NexusTarget::Mod(entry.name.clone());
                self.query_nexus(target, archive, false);
            }
            Action::OverwriteInfo => self.overwrite_info = Some(Box::default()),
            Action::SelectOverwrite(show_files) => {
                self.selection.clear();
                self.overwrite_selected = true;
                if show_files && self.settings.side_tab != "files" {
                    "files".clone_into(&mut self.settings.side_tab);
                    self.actions.push(Action::SaveSettings);
                }
            }
            Action::PinExecutable(index, pin) => {
                if let Some(session) = &self.session {
                    let mut config = session.instance.config.clone();
                    if let Some(exe) = config.executables.get_mut(index) {
                        exe.toolbar = pin.is_some();
                        if let Some(side) = pin {
                            exe.toolbar_side = side;
                        }
                        self.save_instance(config, false);
                    }
                }
            }
            Action::EditExecutables(selected) => {
                if let Some(session) = &self.session {
                    match crate::ui::executables::ExecutablesWindow::new(session, selected) {
                        Ok(window) => self.executables = Some(window),
                        Err(e) => self.error(e.to_string()),
                    }
                }
            }
            Action::OpenSettings(tab) => self.open_settings(tab),
            Action::ReloadedSettings(id) => self.open_reloaded_settings(id),
            Action::ModInfo(id) | Action::HiddenFiles(id) => {
                if let Some(session) = &self.session {
                    let mut info = crate::ui::mod_info::ModInfo::new(session, id, self.rows.generation());
                    if matches!(action, Action::HiddenFiles(_)) {
                        info.show_hidden();
                    }
                    self.mod_info = Some(info);
                }
            }
            Action::CloseInstance => {
                self.session = None;
                self.settings.last_instance = None;
                self.selection.clear();
            }
            Action::SwitchProfile(profile) => self.switch_profile(&profile),
            Action::Rescan => {
                // On a job, as opening is: thousands of mods on a slow drive take seconds.
                if let Some(session) = self.session.take() {
                    self.opening = Some(session.instance.name().to_owned());
                    self.jobs.rescan(session);
                }
            }
            Action::SetEnabled(ids, enabled) => {
                self.edit(|m| m.set_enabled(&ids, enabled));
                self.toggled(&ids);
            }
            Action::Toggle(ids, clicked) => {
                self.edit(|m| {
                    let enabled = !m.get(clicked).is_some_and(|e| e.enabled);
                    m.set_enabled(&ids, enabled);
                });
                self.toggled(&ids);
            }
            Action::LuaTool(id) => self.run_lua_tool(id),
            Action::RunLuaModCommand(id, title, target) => self.run_lua_mod_action(id, title, target),
            Action::ShowPlugin(name) => self.show_plugin(&name),
            Action::ShowMod(id) => self.show_mod(id),
            Action::ForgetPlugins(names) => self.forget_plugins(&names),
            Action::ToggleCollapsed(id) => {
                self.settings.view.toggle_collapsed(id);
                self.save_collapsed();
            }
            Action::Drop(ids, target) => {
                // Split borrows: the view is read while the session is edited, without a clone.
                let view = &self.settings.view;
                let saved = self.session.as_mut().map(|session| {
                    session.edit(|m| {
                        target.apply(m, view, &ids);
                    });
                    session.save()
                });
                self.rows.invalidate();
                if let Some(Err(e)) = saved {
                    self.error(e.to_string());
                }
            }
            Action::Run(index) => self.run(index),
            Action::SelectProgram(index) => self.select_program(index),
            Action::DetectSupportedGames => self.detect_supported_games(),
            Action::InstanceManager => self.open_instance_manager(),
            Action::Instances(op) => self.instance_op(op),
            Action::ImportMo2 => self.import_mo2(),
            Action::ImportMo2Games => self.import_mo2_games(),
            Action::ImportFromLoader => {
                // On a job, as a rescan is: thousands of files are linked.
                if let Some(session) = self.session.take() {
                    self.scanning(session.instance.name());
                    self.jobs.import_from_loader(session);
                }
            }
            Action::ExportMo2 => self.export_mo2(),
            Action::Manage(request) => self.manage(request),
            Action::ModTool(tool) => self.mod_tool(tool),
            Action::CheckUpdates(only) => self.check_updates(only.as_deref()),
            Action::UpdateMods(only) => self.update_mods(only.as_deref()),
            Action::Open(dialog) => self.dialog = Some(dialog),
            Action::Install(archive, guess, on) => {
                if let Some(session) = &self.session {
                    let instance = &session.instance;
                    let data_dir = instance.target_dir();
                    let layout = crate::jobs::InstallLayout {
                        rules: moon_core::install::layout::rules(&self.home, &instance.game.id, &data_dir),
                        ask: data_dir == instance.config.game_dir,
                        data_dir,
                    };
                    let mods_dir = instance.mods_dir();
                    let lua = self.lua_call();
                    self.jobs.install(archive, mods_dir, guess, on, layout, lua);
                }
            }
            Action::SaveSettings => {
                if let Err(e) = self.settings.save(&self.home) {
                    self.error(e);
                }
            }
        }
    }

    /// Edit the mod list, re-resolve and save. Saving after each edit means a crash or a
    /// killed process never loses an ordering the user spent time on.
    /// `mod_toggled` for the plugins: the regular mods of `ids`, by their new state.
    fn toggled(&mut self, ids: &[ModId]) {
        let Some(session) = &self.session else { return };
        let entries =
            ids.iter().filter_map(|&id| session.mods().get(id)).filter(|e| e.kind == moon_core::ModKind::Regular);
        let (on, off): (Vec<_>, Vec<_>) = entries.partition(|e| e.enabled);
        let names = |list: Vec<&moon_core::ModEntry>| list.into_iter().map(|e| e.name.clone()).collect::<Vec<_>>();
        let (on, off) = (names(on), names(off));
        for (names, enabled) in [(on, true), (off, false)] {
            if !names.is_empty() {
                self.lua_event(moon_lua::Event::ModToggled { names, enabled });
            }
        }
    }

    pub(super) fn edit(&mut self, edit: impl FnOnce(&mut moon_core::ModList)) {
        let Some(session) = &mut self.session else { return };
        session.edit(edit);
        let saved = session.save();
        self.rows.invalidate();
        if let Err(e) = saved {
            self.error(e.to_string());
        }
    }

    pub(super) fn on_done(&mut self, done: Done) {
        if let Done::Exited { title, tune_error: Some(e), .. } = &done {
            self.error(format!("{title}: CPU affinity / priority not set: {e}"));
        }
        if let Done::Exited { title, notes, .. } = &done
            && !notes.is_empty()
        {
            self.error(format!("{title}: not built: {}", notes.join("; ")));
        }
        if let Done::Exited { result, .. } = &done {
            self.running = None;
            // Managed mods may create their settings on first launch.
            if self.session.as_ref().is_some_and(|s| s.instance.game.reloaded) {
                self.rows.invalidate();
            }
            if std::mem::take(&mut self.close_after_run) && result.is_ok() {
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        match done {
            Done::Opened(Ok(session), import) => {
                self.opening = None;
                // Found on the job (the Steam library may be on a slow drive): kept for next time.
                if let Err(e) = self.games.remember_steam_ids(&self.home, &session.instance.game) {
                    self.error(e.to_string());
                }
                self.info(tf(
                    k::status::OPENED,
                    &[
                        ("instance", session.instance.name()),
                        ("mods", &session.mods().len().to_string()),
                        ("files", &session.overlay().len().to_string()),
                    ],
                ));
                self.settings.last_instance = Some(session.instance.name().to_owned());
                self.selection.retain_existing(session.mods());
                self.profiles = session.instance.profile_names().unwrap_or_default();
                self.rows.invalidate();
                self.exe_icons.refresh();
                // A new instance whose data folders were never chosen: ask for them, as MO2
                // does when an instance is created, instead of using a default silently.
                if !import && !session.instance.mods_dir().exists() && session.mods().is_empty() {
                    self.paths_first_run = true;
                    self.actions.push(Action::OpenSettings(crate::ui::settings_window::tab::PATHS));
                }
                self.run_index = session.instance.config.selected_program_index();
                self.session = Some(*session);
                self.refresh_follows();
                self.restore_collapsed();
                self.lua_opened();
                self.downloads.opening = None;
                self.nxm_after_login();
                if import {
                    self.apply(Action::ImportFromLoader);
                }
                // Started from a shortcut: run its program now that the instance is open.
                if let Some(title) = self.pending_run.take() {
                    let exes = self.session.as_ref().map(|s| &s.instance.config.executables);
                    match exes.and_then(|e| e.iter().position(|x| x.title == title)) {
                        Some(index) => {
                            self.actions.push(Action::SelectProgram(index));
                            self.actions.push(Action::Run(index));
                        }
                        None => self.error(tf(k::status::NO_PROGRAM_NAMED, &[("title", &title)])),
                    }
                }
            }
            Done::LoaderImported(session, result) => {
                let n = match result {
                    Ok(n) => n,
                    Err(e) => return self.on_done(Done::Rescanned(session, Some(e))),
                };
                let key = if session.instance.game.flagrum {
                    k::status::IMPORTED_FLAGRUM
                } else {
                    k::status::IMPORTED_RELOADED
                };
                self.on_done(Done::Rescanned(session, None));
                self.info(tf(key, &[("n", &n.to_string())]));
            }
            Done::Rescanned(session, error) => {
                self.opening = None;
                self.info(tf(
                    k::status::OPENED,
                    &[
                        ("instance", session.instance.name()),
                        ("mods", &session.mods().len().to_string()),
                        ("files", &session.overlay().len().to_string()),
                    ],
                ));
                self.selection.retain_existing(session.mods());
                self.rows.invalidate();
                self.run_index = session.instance.config.selected_program_index();
                self.session = Some(*session);
                if let Some(e) = error {
                    self.error(e);
                }
            }
            Done::Opened(Err(e), _) => {
                self.opening = None;
                self.error(e);
                // Links waiting for this instance report why they cannot go anywhere.
                self.downloads.opening = None;
                self.nxm_after_login();
            }
            Done::Installed(Ok(installed)) => {
                let name = installed.name;
                if let Some(session) = &mut self.session {
                    match session.add_installed(&name) {
                        Ok(id) => {
                            self.selection.click(id, false, false, &[]);
                            self.info(format!("Installed {name}"));
                            self.place_installed(id);
                            self.reveal_installed(id);
                            // A download by hand names no Nexus id: Nexus knows the file.
                            let unknown =
                                self.session.as_ref().is_some_and(|s| s.meta(id).is_none_or(|m| m.nexus_id.is_none()));
                            self.lua_installed(id, name.clone());
                            if let Some(archive) = installed.archive.filter(|_| unknown) {
                                self.query_nexus(super::NexusTarget::Mod(name), archive, true);
                            }
                        }
                        Err(e) => self.error(e.to_string()),
                    }
                    self.rows.invalidate();
                }
            }
            Done::Installed(Err(e)) => {
                self.install_near = None;
                self.install_chain = 0;
                self.error(e);
            }
            Done::Exited { title, backend, result: Ok((code, false)), .. } => {
                self.info(format!("{title} exited ({}) · mods shown by {backend}", code.unwrap_or(-1)));
            }
            Done::Exited { title, result: Ok((code, true)), .. } => self.error(format!(
                "{title} exited ({}). The profile's own INIs and saves were not used: they need \
                 the usvfs backend (Settings › Workarounds)",
                code.unwrap_or(-1)
            )),
            Done::Exited { title, result: Err(e), .. } => self.error(format!("{title}: {e}")),
            Done::SavesTransferred(result) => {
                self.ctx.data_mut(|d| d.insert_temp(crate::builtin::saves::transfer::refresh_id(), true));
                match result {
                    Ok((count, skipped)) => self.info(tf(
                        k::saves::TRANSFER_DONE,
                        &[("n", &count.to_string()), ("skipped", &skipped.to_string())],
                    )),
                    Err(e) => self.error(e),
                }
            }
            Done::InstanceFoldersRemoved(name, result) => match result {
                Ok(()) => self.info(tf(k::instances::REMOVED_FOLDERS, &[("name", &name)])),
                Err(e) => self.error(e),
            },
            Done::Sorted(result) => self.loot_done(result),
            Done::Nexus(login) => self.nexus_done(login),
            Done::Downloaded { id, result } => self.downloaded(id, result),
            Done::NexusPage { game, id, result } => {
                if let Some(info) = &mut self.mod_info {
                    info.nexus.complete(&game, id, result);
                }
            }
            Done::Updates(result) => self.updates_done(result),
            Done::UpdatePlans(result) => self.plans_done(result),
            Done::Lua(message) => self.lua_message(message),
            Done::LuaModEdited(token, result) => self.lua_mod_edited(token, result),
            Done::LuaModsEdited(edited) => self.lua_mods_edited(edited),
            Done::Stage(task) => self.log.push_task(Kind::Busy, task, self.settings.log_level),
            Done::Failed(e) => self.error(e),
            Done::NexusFound { target, archive, game, quiet, result } => {
                self.nexus_found((target, archive, game, quiet), result);
            }
            Done::Fomod(ready) => self.fomod_opened(*ready),
            Done::AskPlace(ask) => self.place_asked(*ask),
        }
    }

    /// Store an edited game definition; the open instance uses it at once (saves folder,
    /// force loads of the next run).
    fn save_game(&mut self, def: moon_core::GameDef) {
        if let Err(e) = self.games.save_user_game(&self.home, def.clone()) {
            self.error(e.to_string());
            return;
        }
        let name = def.name.clone();
        if let Some(session) = &mut self.session
            && session.instance.game.id == def.id
        {
            session.instance.update_game(def);
        }
        self.game_form = None;
        self.info(tf(k::game_form::SAVED, &[("name", &name)]));
    }

    /// Persist a run-pane selection without reopening the instance.
    fn select_program(&mut self, index: usize) {
        let Some(session) = &mut self.session else { return };
        let config = &mut session.instance.config;
        let Some(exe) = config.executables.get(index).filter(|exe| !exe.hidden) else { return };
        self.run_index = index;
        let title = Some(exe.title.clone());
        if config.selected_program == title {
            return;
        }
        let previous = std::mem::replace(&mut config.selected_program, title);
        if let Err(e) = session.instance.save() {
            session.instance.config.selected_program = previous;
            self.error(e.to_string());
        }
    }

    /// Store the instance configuration; reopen the instance when its paths changed.
    fn save_instance(&mut self, config: moon_core::InstanceConfig, import: bool) {
        let Some(session) = &mut self.session else { return };
        let mut same_paths = session.instance.config.clone();
        same_paths.executables.clone_from(&config.executables);
        same_paths.selected_program.clone_from(&config.selected_program);
        let reopen = same_paths != config;
        let old_profiles = session.instance.profiles_dir();
        session.instance.config = config;
        self.run_index = session.instance.config.selected_program_index();
        // A profiles folder chosen after creation (the first-run paths step) is often an MO2
        // one: its profiles are imported as at creation, not left unseen behind `Default`.
        let mut imported = None;
        if session.instance.profiles_dir() != old_profiles {
            match session.instance.adopt_mo2_profiles() {
                Ok(names) => imported = Some(names),
                Err(e) => {
                    // The error names the file that failed.
                    self.error(e.to_string());
                    return;
                }
            }
        }
        if let Err(e) = session.instance.save() {
            self.error(e.to_string());
            return;
        }
        let name = session.instance.name().to_owned();
        if let Some(names) = imported.filter(|n| !n.is_empty()) {
            self.info(tf(k::status::IMPORTED_PROFILES, &[("names", &names.join(", "))]));
        }
        self.exe_icons.refresh();
        if reopen {
            self.open_instance_with_import(&name, import);
        } else if import {
            self.apply(Action::ImportFromLoader);
        } else {
            self.info(format!("Saved {name}"));
        }
    }

    /// Show another profile of the open instance. Not on a job, as an edit of the list is not:
    /// no mod is read, so the window does not have to go blank meanwhile.
    fn switch_profile(&mut self, name: &str) {
        let Some(session) = self.session.as_mut().filter(|s| s.profile.name != name) else { return };
        if let Err(e) = session.switch_profile(name) {
            return self.error(e.to_string());
        }
        name.clone_into(&mut session.instance.config.selected_profile);
        let saved = session.instance.save();
        self.selection.retain_existing(session.mods());
        self.profiles = session.instance.profile_names().unwrap_or_default();
        self.rows.invalidate();
        self.refresh_follows();
        self.restore_collapsed();
        self.lua_opened();
        if let Err(e) = saved {
            self.error(e.to_string());
        }
    }

    /// Instance `name` is being scanned: a spinner in the status bar, placeholders in the
    /// panes, until the job is done.
    fn scanning(&mut self, name: &str) {
        self.notify(ToastLevel::Busy, tf(k::status::SCANNING, &[("name", name)]));
        self.opening = Some(name.to_owned());
    }

    pub(super) fn open_instance(&mut self, name: &str) {
        self.open_instance_with_import(name, false);
    }

    fn open_instance_with_import(&mut self, name: &str, import: bool) {
        match Instance::open(&self.home, &self.games, name) {
            Ok(mut instance) => {
                // A Steam game moved to another library: follow it, or nothing can be mounted.
                if !instance.config.game_dir.is_dir()
                    && let Some(steam) = moon_steam::Steam::locate()
                    && let Some((old, new)) = instance.relocate_steam_game(&steam)
                {
                    match instance.save() {
                        Ok(()) => self.info(format!("{name}: game moved {} → {}", old.display(), new.display())),
                        Err(e) => self.error(e.to_string()),
                    }
                }
                // A game guessed with no data folder from an Unreal executable's folder: no
                // mod would apply; repaired before the scan (see `repair_data_dir`).
                match self.games.repair_data_dir(&self.home, &instance.game.id, &instance.config.game_dir) {
                    Ok(Some(def)) => {
                        instance.update_game(def);
                        let to = instance.target_dir();
                        self.info(format!("{}: mods now go to {}", instance.game.name, to.display()));
                    }
                    Ok(None) => {}
                    Err(e) => self.error(e.to_string()),
                }
                let profile = instance.config.selected_profile.clone();
                self.opening = Some(name.to_owned());
                self.jobs.open(instance, profile, import);
            }
            Err(e) if self.wait_for_plugin_games(name, &e) => {}
            Err(e) => {
                self.settings.last_instance = None;
                self.error(e.to_string());
                // Links waiting for it would wait forever.
                if self.downloads.opening.take().is_some() {
                    self.nxm_after_login();
                }
            }
        }
    }

    fn run(&mut self, index: usize) {
        let Some(session) = &self.session else { return };
        // usvfs fails on a missing target with a bare "path not found" naming the first mod:
        // name the folder that is actually missing.
        let target = session.instance.target_dir();
        if let Some(problem) = session.parless_problem().or_else(|| session.reloaded_problem()) {
            self.error(problem);
            return;
        }
        // Reloaded-II's mods folder may be new (Reloaded-II never ran with a mod).
        if session.instance.game.reloaded
            && let Err(e) = std::fs::create_dir_all(&target)
        {
            self.error(format!("{}: {e}", target.display()));
            return;
        }
        // Not fatal: the loader reports them itself, and the other mods still load.
        let warnings = session.reloaded_warnings();
        if !warnings.is_empty() {
            self.error(warnings.join("; "));
        }
        let Some(session) = &self.session else { return };
        // A Parless game's overlay folder is a folder of its own below the mods folder: made
        // (empty) so usvfs has a folder to show the mods in.
        if session.instance.game.parless
            && let Err(e) = std::fs::create_dir_all(&target)
        {
            self.error(format!("{}: {e}", target.display()));
            return;
        }
        let unpacked = session.parless_unpacked();
        if !unpacked.is_empty() {
            // Not fatal: the rest of the mods apply.
            self.error(format!(
                "Not applied: these folders need PAR repacking, not supported yet: {}",
                unpacked.join(", ")
            ));
        }
        let Some(session) = &self.session else { return };
        let Some(exe) = session.instance.config.executables.get(index) else { return };
        if !target.is_dir() {
            let name = session.instance.name().to_owned();
            self.error(format!(
                "{name}: the game folder {} does not exist; set the game folder in the instance settings",
                target.display()
            ));
            return;
        }
        // A program in a mod's `%GAME_DIR%/` folder runs from the game folder, where it is placed.
        // Through components: later steps compare it with paths that have no doubled separator.
        let program: std::path::PathBuf =
            session.in_game_folder(&session.instance.expand(&exe.binary)).components().collect();
        let cwd =
            (!exe.working_dir.is_empty()).then(|| session.in_game_folder(&session.instance.expand(&exe.working_dir)));
        let cwd = session.start_dir(&program, cwd);
        // Without it, a Steam game started outside Steam asks Steam to start it again: that
        // copy is not hooked (no mods) and Steam warns of "custom arguments". MO2 sets it too.
        let app_id = Some(exe.steam_app_id.trim().to_owned())
            .filter(|id| !id.is_empty())
            .or_else(|| session.instance.game.steam_ids.first().map(u32::to_string));
        // Both, as Steam itself sets them for a game it starts.
        let env = app_id
            .map(|id| vec![("SteamAppId".into(), id.clone().into()), ("SteamGameId".into(), id.into())])
            .unwrap_or_default();
        let plan = session.plan_for(exe);
        let root_save = moon_core::Session::root_save_dir(&plan)
            .unwrap_or_else(|| session.instance.overwrite_dir().join(moon_core::session::root::DIR_NAME));
        let root = (session.root_files(&plan), root_save);
        // Said here: usvfs only reports a missing program or folder as a Win32 error (267).
        let game_dir = &session.instance.config.game_dir;
        let placed = |path: &std::path::Path| root.0.iter().any(|f| same_path(&game_dir.join(&f.rel), path));
        // A mod's program in the data folder is virtual until the run mounts it.
        if !program.is_file() && !placed(&program) && session.provided_file(&program).is_none() {
            self.error(tf(k::executables::NOT_FOUND, &[("path", &program.display().to_string())]));
            return;
        }
        if let Some(cwd) = cwd.as_ref().filter(|c| {
            !c.is_dir() && !root.0.iter().any(|f| game_dir.join(&f.rel).starts_with(c)) && !session.provides_dir(c)
        }) {
            self.error(tf(k::executables::NOT_FOUND, &[("path", &cwd.display().to_string())]));
            return;
        }
        let launch = Launch {
            backend: exe.backend.unwrap_or(self.settings.backend),
            #[cfg(windows)]
            steam_app: primary_steam_app(&session.instance.game, game_dir, &program),
            title: exe.title.clone(),
            spec: LaunchSpec { program, args: split_args(&exe.arguments), cwd, env },
            plan,
            overlay: session.overlay().clone(),
            state_dir: session.instance.dir().to_path_buf(),
            load_order: session.load_order_files(),
            file_times: session.file_time_order(),
            tuning: (exe.cpu_affinity, exe.priority.map(priority)),
            lua: self.lua_call(),
            force_load: match session.force_load_for(&exe.title) {
                Ok(rules) => rules,
                Err(e) => {
                    self.error(e.to_string());
                    return;
                }
            },
            game_dir: session.instance.config.game_dir.clone(),
            root,
            flagrum: session.flagrum_run(),
        };
        self.run_window = super::RunWindow::new(exe.minimize_while_running);
        self.info(format!("Starting {}…", launch.title));
        let launched = std::sync::Arc::new(crate::jobs::Launched::default());
        self.running = Some((launch.title.clone(), launched.clone()));
        self.jobs.launch(&self.settings, launch, launched, self.log.usvfs_sink());
    }

    fn import_mo2_games(&mut self) {
        let Some(dir) = rfd::FileDialog::new().set_title("MO2 folder (or its plugins folder)").pick_folder() else {
            return;
        };
        let games = mo2::game_plugins::scan(&dir);
        let count = games.len();
        match self.games.save_user_games(&self.home, games) {
            Ok(()) if count == 0 => {
                self.error(tf(k::status::NO_GAME_PLUGINS_IN, &[("dir", &dir.display().to_string())]));
            }
            Ok(()) => self.info(tf(k::status::IMPORTED_GAMES, &[("n", &count.to_string())])),
            Err(e) => self.error(e.to_string()),
        }
    }

    /// Import an MO2 instance through the wizard: its MO2 tab lists the instances found, and
    /// the paths step shows what will be used before anything is created.
    fn import_mo2(&mut self) {
        let mut wizard = crate::ui::new_game::NewGame::start();
        wizard.show_mo2();
        self.new_game = Some(wizard);
    }

    fn export_mo2(&mut self) {
        let Some(session) = &self.session else { return };
        let Some(dir) = rfd::FileDialog::new().set_title(t(k::status::FOLDER_FOR_MO2_INI)).pick_folder() else {
            return;
        };
        match mo2::export(&session.instance, &dir) {
            Ok(path) => self.info(format!("Wrote {}", path.display())),
            Err(e) => self.error(e.to_string()),
        }
    }
}

/// Split an argument string like a shell would for simple cases: whitespace separates, double
/// quotes group. Enough for game launch options (`-skipintro "-path C:\x y"`).
fn split_args(args: &str) -> Vec<std::ffi::OsString> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for c in args.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current).into());
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        out.push(current.into());
    }
    out
}

/// The deploy crate's priority for the configured one (the config does not depend on it).
const fn priority(p: moon_core::instance::ProcessPriority) -> moon_deploy::Priority {
    use moon_core::instance::ProcessPriority as P;
    match p {
        P::Idle => moon_deploy::Priority::Idle,
        P::BelowNormal => moon_deploy::Priority::BelowNormal,
        P::Normal => moon_deploy::Priority::Normal,
        P::AboveNormal => moon_deploy::Priority::AboveNormal,
        P::High => moon_deploy::Priority::High,
    }
}

/// Steam starts its own default executable. Only delegate a launch when the
/// selected program is the primary one for this game, never an alternate tool.
#[cfg(windows)]
fn primary_steam_app(game: &moon_core::GameDef, dir: &std::path::Path, program: &std::path::Path) -> Option<u32> {
    let main = game.program(dir)?;
    same_path(&main, program).then(|| game.steam_ids.first().copied()).flatten()
}

/// Whether two paths name the same file (case and separators aside on Windows).
fn same_path(a: &std::path::Path, b: &std::path::Path) -> bool {
    let norm = |p: &std::path::Path| {
        let s = p.to_string_lossy().replace('\\', "/");
        if cfg!(windows) { s.to_lowercase() } else { s }
    };
    norm(a) == norm(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn client_only_for_selected_game_executable() {
        let games = moon_core::GameRegistry::default();
        let game = games.get("skyrimse").unwrap();
        let dir = std::path::Path::new("game");
        assert_eq!(primary_steam_app(game, dir, &dir.join("skyrimse.EXE")), Some(489_830));
        assert_eq!(primary_steam_app(game, dir, &dir.join("skse64_loader.exe")), None);
        assert_eq!(primary_steam_app(game, dir, &dir.join("tools/SkyrimSE.exe")), None);
    }

    #[test]
    fn splits_quoted_arguments() {
        let args: Vec<_> = split_args(r#"-a  "b c" d"#).into_iter().map(|a| a.into_string().unwrap()).collect();
        assert_eq!(args, ["-a", "b c", "d"]);
    }
}
