//! Work that must not freeze the window: scanning an instance, running a game.
//!
//! Each job runs on its own thread and reports back through a channel that the frame loop
//! drains with [`Jobs::poll`]. The UI keeps drawing (and animating) meanwhile; the egui context
//! is woken when a result arrives, so an idle window does not spin.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering},
};

use crossbeam_channel::{Receiver, Sender};
use moon_core::{Disposal, Instance, Session};
use moon_deploy::{Backend, LaunchSpec, link::LinkBackend};
use moon_i18n::{k, tf};
use moon_overlay::{MountPlan, Overlay};

fn resume_cleanup(dir: &Path) -> moon_deploy::Result<()> {
    LinkBackend::resume_cleanup(dir)?;
    LinkBackend::resume_cleanup(&dir.join("early"))?;
    LinkBackend::resume_cleanup(&dir.join("root"))
}

mod backend;
mod dotnet;
mod early;
mod install;
mod loader;
mod path_redirect;
#[cfg(windows)]
mod steam;
mod task;

pub(crate) use install::{FomodReady, InstallLayout, PlaceAsk};
pub(crate) use task::{Running, Task, Tasks, Unit};

use crate::settings::GuiSettings;

/// A finished job.
#[derive(Debug)]
pub(crate) enum Done {
    Opened(Result<Box<Session>, String>, bool),
    /// The open instance's mods were scanned again (Refresh), and why the mod list could not
    /// be brought in line with the mods directory, if it could not.
    Rescanned(Box<Session>, Option<String>),
    /// The open game's mods were taken from its mod loader: how many, or why it stopped.
    LoaderImported(Box<Session>, Result<usize, String>),
    /// A mod was installed into the mods directory, or the error.
    Installed(Result<moon_core::install::Installed, String>),
    /// A launched program exited: its title and (exit code, whether the profile's own INIs
    /// and saves were skipped by the backend), or the error.
    Exited {
        title: String,
        /// The backend that showed the mods (`usvfs`, `link`, `steam`): Automatic falls back to links
        /// when the usvfs DLL is missing, and that must not go unnoticed.
        backend: &'static str,
        result: Result<(Option<i32>, bool), String>,
        /// The CPU affinity or priority could not be set: the program ran without them.
        tune_error: Option<String>,
        /// Not fatal: what the run left out (Flagrum mod files that cannot be built).
        notes: Vec<String>,
    },
    SavesTransferred(Result<(usize, usize), String>),
    /// The folders of a deleted instance (its name) are gone, or why some are not.
    InstanceFoldersRemoved(String, Result<(), String>),
    /// LOOT sorted the load order: the plugin names in their new order, or the error.
    Sorted(Result<Vec<String>, String>),
    Nexus(NexusLogin),
    /// An archive with a FOMOD installer, extracted: the wizard decides what to install.
    Fomod(Box<FomodReady>),
    /// An extracted archive with loose files no rule places: the user says where they go.
    AskPlace(Box<PlaceAsk>),
    /// A Nexus download ended: the archive, or the error.
    Downloaded {
        id: u64,
        result: Result<PathBuf, String>,
    },
    /// Read-only Nexus details requested from the mod information window.
    NexusPage {
        game: String,
        id: u64,
        result: Result<Box<moon_nexus::ModInfo>, String>,
    },
    /// An update check ended: the latest version of each Nexus mod id, or the error.
    Updates(Result<Vec<(u64, String)>, String>),
    /// Which file updates which mod, or the error.
    UpdatePlans(Result<crate::app::mod_updates::Plans, String>),
    /// The Lua plugin thread: plugins loaded, or a call's effects.
    Lua(moon_lua::Message),
    LuaModEdited(u64, Result<String, String>),
    /// A Nexus lookup by MD5 ended (see `app::nexus_info`).
    NexusFound {
        target: crate::app::NexusTarget,
        archive: PathBuf,
        game: String,
        quiet: bool,
        result: Result<Option<Box<moon_nexus::Md5Match>>, String>,
    },
    /// A running job came to its next stage: a line for the log.
    Stage(Arc<Task>),
    /// Background work that only reports a failure (nothing to do when it went well).
    Failed(String),
}

impl Done {
    /// Network work in the background: it must not hold back Run (busy jobs do), or a slow
    /// connection at start would keep the game from launching for half a minute.
    const fn is_quiet(&self) -> bool {
        matches!(
            self,
            Self::Nexus(_)
                | Self::Downloaded { .. }
                | Self::NexusPage { .. }
                | Self::Updates(_)
                | Self::UpdatePlans(_)
                | Self::NexusFound { .. }
                | Self::Lua(_)
                | Self::LuaModEdited(..)
                | Self::Stage(_)
                | Self::Failed(_)
        )
    }
}

/// Where a Nexus login gets its key.
#[derive(Debug)]
pub(crate) enum KeySource {
    /// Ours, saved at the last login.
    Saved,
    /// Pasted in Settings.
    Typed(String),
    /// The one MO2 saved.
    Mo2,
}

/// The end of a Nexus login.
#[derive(Debug)]
pub(crate) struct NexusLogin {
    /// The user asked for it (not the saved key read at start): report the result.
    pub typed: bool,
    /// The client and its user; `None`: no key saved.
    pub result: Result<Option<(moon_nexus::Client, moon_nexus::User)>, String>,
}

/// What a launch needs; built on the UI thread from the current session.
#[derive(Debug)]
pub(crate) struct Launch {
    pub backend: crate::settings::BackendChoice,
    /// Only the game definition's primary executable may use Steam's default launch.
    #[cfg(windows)]
    pub steam_app: Option<u32>,
    pub title: String,
    pub spec: LaunchSpec,
    pub plan: MountPlan,
    pub overlay: Overlay,
    /// State directory for the link backend (the instance directory).
    pub state_dir: PathBuf,
    /// `plugins.txt` / `loadorder.txt` (or `Morrowind.ini`) to put in place while the game
    /// runs.
    pub load_order: Vec<(PathBuf, Vec<u8>)>,
    /// Plugin files to give increasing times, for games that order plugins by them.
    pub file_times: Vec<PathBuf>,
    /// CPU affinity mask and priority of the program, set right after it starts.
    pub tuning: (Option<u64>, Option<moon_deploy::Priority>),
    /// The Lua plugins (`before_run`, `after_run`) and their snapshot; `None` when none is on.
    pub lua: Option<(moon_lua::Host, moon_lua::Snapshot)>,
    /// The game definition's libraries to load once hooked, and the game folder they are
    /// relative to.
    pub force_load: Vec<moon_core::game::ForceLoad>,
    pub game_dir: PathBuf,
    /// Mods' `%GAME_DIR%/` files, placed in the game folder for the run, and where what the game
    /// writes there is kept (see `moon_deploy::root`).
    pub root: (Vec<moon_overlay::PlannedFile>, PathBuf),
    /// A Flagrum game's mods to build before mounting (see `loader::build_flagrum`).
    pub flagrum: Option<moon_core::session::FlagrumRun>,
}

/// A program started by Run, shared with the job waiting for it: what is running, and the
/// user's Stop.
#[derive(Debug, Default)]
pub(crate) struct Launched {
    pids: std::sync::Mutex<Vec<u32>>,
    // Steam can report a running app even if its process is inaccessible to the shell.
    started: std::sync::atomic::AtomicBool,
    cleaning: std::sync::atomic::AtomicBool,
    stop: std::sync::atomic::AtomicBool,
}

impl Launched {
    fn set(&self, pids: Vec<u32>) {
        if !pids.is_empty() {
            self.started.store(true, Ordering::Relaxed);
        }
        *self.pids.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = pids;
    }

    /// The backend has successfully launched the program.
    pub(crate) fn started(&self) -> bool {
        self.started.load(Ordering::Relaxed)
    }

    pub(crate) fn cleaning(&self) -> bool {
        self.cleaning.load(Ordering::Relaxed)
    }

    fn stopped(&self) -> bool {
        self.stop.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// End the program and whatever it started (MO2's lock window "Kill").
    pub(crate) fn kill(&self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let pids = self.pids.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        pids.into_iter().for_each(moon_deploy::terminate_tree);
    }
}

/// Files replaced for the duration of a launch, restored afterwards.
struct Replaced(Vec<(PathBuf, Option<Vec<u8>>)>);

impl Replaced {
    /// Write `files`, remembering what was there. The game reads its load order from the
    /// user's AppData, outside any virtualized directory, so the profile's order is written
    /// there and the user's own file comes back when the game exits (as MO2 does).
    fn write(files: Vec<(PathBuf, Vec<u8>)>) -> Result<Self, String> {
        let mut replaced = Self(Vec::with_capacity(files.len()));
        for (path, text) in files {
            replaced.0.push((path.clone(), std::fs::read(&path).ok()));
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            }
            std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Ok(replaced)
    }
}

impl Drop for Replaced {
    fn drop(&mut self) {
        for (path, before) in self.0.drain(..) {
            let _ = match before {
                Some(bytes) => std::fs::write(&path, bytes),
                None => std::fs::remove_file(&path),
            };
        }
    }
}

#[derive(Debug)]
pub(crate) struct Jobs {
    tx: Sender<Done>,
    rx: Receiver<Done>,
    ctx: egui::Context,
    running: usize,
    importing: Arc<std::sync::Mutex<Option<moon_core::session::ImportProgress>>>,
    /// What runs now, for the status bar.
    pub tasks: Tasks,
}

impl Jobs {
    pub(crate) fn new(ctx: egui::Context) -> Self {
        let (tx, rx) = crossbeam_channel::unbounded();
        Self { tx, rx, ctx, running: 0, importing: Arc::default(), tasks: Tasks::default() }
    }

    /// Send results from a thread the jobs did not start (the Lua plugin thread).
    pub(crate) fn sender(&self) -> impl Fn(Done) + Send + 'static {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        move |done| {
            let _ = tx.send(done);
            ctx.request_repaint();
        }
    }

    pub(crate) const fn is_busy(&self) -> bool {
        self.running > 0
    }

    /// Results that arrived since the last frame.
    pub(crate) fn poll(&mut self) -> Vec<Done> {
        let done: Vec<Done> = self.rx.try_iter().collect();
        if done.iter().any(|d| matches!(d, Done::LoaderImported(..))) {
            *self.importing.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        }
        let counted = done.iter().filter(|d| !d.is_quiet()).count();
        self.running = self.running.saturating_sub(counted);
        done
    }

    /// The stages of a job about to start.
    fn stages(&self) -> task::Stages<impl Fn(Done) + Send + 'static> {
        task::Stages::new(self.tasks.clone(), self.sender())
    }

    fn spawn(&mut self, name: &str, work: impl FnOnce() -> Done + Send + 'static) {
        self.running = self.running.saturating_add(1);
        if !self.spawn_quiet(name, work) {
            self.running = self.running.saturating_sub(1);
        }
    }

    pub(crate) fn transfer_saves(&mut self, plan: crate::builtin::saves::transfer::Plan) {
        self.spawn("transfer_saves", move || Done::SavesTransferred(plan.run()));
    }

    /// Delete `paths`, the data folders of an instance that is gone from the store: a mods folder
    /// can hold several 100,000 files, which takes minutes. `dir`, the instance's own folder in
    /// the home, goes too when nothing is left in it.
    pub(crate) fn remove_instance_folders(&mut self, name: String, dir: PathBuf, paths: Vec<PathBuf>, how: Disposal) {
        let mut stages = self.stages();
        stages.next(tf(k::instances::REMOVING_FOLDERS, &[("name", &name)]));
        self.spawn("remove_instance_folders", move || {
            let result = how.remove_all_with(&paths, stages.progress()).map_err(|e| e.to_string());
            // Fails when the folder is not empty, which is what keeps the rest of it.
            let _ = std::fs::remove_dir(&dir);
            Done::InstanceFoldersRemoved(name, result)
        });
    }

    /// A job that does not count as busy (see [`Done::is_quiet`]); whether it started.
    pub(crate) fn spawn_quiet(&self, name: &str, work: impl FnOnce() -> Done + Send + 'static) -> bool {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let _ = tx.send(work());
                ctx.request_repaint();
            })
            .is_ok()
    }

    /// Sort the load order with LOOT: it reads every plugin whole, seconds for a big list.
    pub(crate) fn loot_sort(&mut self, request: moon_loot::Request) {
        self.spawn("loot", move || Done::Sorted(moon_loot::sort(&request).map_err(|e| e.to_string())));
    }

    /// Log in to Nexus with a key from `source`; a new key is saved in the credential store
    /// once it works. Reading a store can block on a locked keyring, hence the thread.
    /// Whether it started.
    pub(crate) fn nexus_login(&self, source: KeySource) -> bool {
        self.spawn_quiet("nexus", move || {
            let typed = !matches!(source, KeySource::Saved);
            let result = (|| {
                let key = match source {
                    KeySource::Typed(key) => Some(key),
                    KeySource::Saved => moon_nexus::key::load().map_err(|e| e.to_string())?,
                    KeySource::Mo2 => Some(
                        moon_nexus::key::load_mo2()
                            .map_err(|e| e.to_string())?
                            .ok_or("MO2 has no saved Nexus key (connect in MO2 first, or paste one)")?,
                    ),
                };
                let Some(key) = key else { return Ok(None) };
                let client = crate::app::nexus::client(&key);
                let user = client.validate().map_err(|e| e.to_string())?;
                if typed {
                    moon_nexus::key::save(&key).map_err(|e| format!("the key works but was not saved: {e}"))?;
                }
                Ok(Some((client, user)))
            })();
            Done::Nexus(NexusLogin { typed, result })
        })
    }

    /// Open a profile: scanning every mod is the slow part (parallel inside).
    pub(crate) fn open(&mut self, instance: Instance, profile: String, import: bool) {
        let mut stages = self.stages();
        stages.next_counting(tf(k::status::SCANNING, &[("name", instance.name())]), Unit::Mods);
        self.spawn("open", move || {
            let mut instance = instance;
            if let Err(e) = resume_cleanup(instance.dir()) {
                return Done::Opened(Err(e.to_string()), import);
            }
            // Fill missing IDs and prefer the installed edition for games with several IDs.
            // The same first ID drives the launch environment and the save directory.
            if instance.game.steam_ids.len() != 1
                && let Some(app) = moon_steam::app_at(&instance.config.game_dir)
            {
                let ids = &mut instance.game.steam_ids;
                if ids.is_empty() {
                    ids.push(app.app_id);
                } else if let Some(at) = ids.iter().position(|id| *id == app.app_id) {
                    ids.swap(0, at);
                }
            }
            moon_core::install::clean_stale(&instance.mods_dir());
            let session = Session::open_with(instance, &profile, &stages.progress());
            Done::Opened(session.map(Box::new).map_err(|e| e.to_string()), import)
        });
    }

    /// Scan every mod of the open instance again.
    pub(crate) fn rescan(&mut self, mut session: Session) {
        let mut stages = self.stages();
        stages.next_counting(tf(k::status::SCANNING, &[("name", session.instance.name())]), Unit::Mods);
        self.spawn("rescan", move || {
            // Folders put in (or taken out of) the mods directory by hand join the list.
            let error = match session.sync_installed() {
                Ok(true) => session.save().err().map(|e| e.to_string()),
                Ok(false) => None,
                Err(e) => Some(e.to_string()),
            };
            session.rescan_all_with(&stages.progress());
            Done::Rescanned(Box::new(session), error)
        });
    }

    /// Mount, run the program until it exits, unmount.
    ///
    /// The backend lives entirely on the job thread: usvfs keeps the VFS alive only while its
    /// controller is connected, and the link backend must clean the game directory only after
    /// the game has closed.
    pub(crate) fn launch(
        &mut self,
        settings: &GuiSettings,
        launch: Launch,
        launched: std::sync::Arc<Launched>,
        sink: crate::ui::log_window::LogSink,
    ) {
        let log_level = settings.log_level;
        let (link_mode, dll) = (settings.link_mode, settings.usvfs_dll.clone());
        let ctx = self.ctx.clone();
        self.spawn("launch", move || {
            let Launch {
                backend: choice,
                #[cfg(windows)]
                steam_app,
                title,
                mut spec,
                mut plan,
                overlay,
                state_dir,
                load_order,
                file_times,
                tuning,
                lua,
                force_load,
                game_dir,
                root: (root_files, root_save),
                flagrum,
            } = launch;
            let mut notes = Vec::new();
            let mut backend_name = "";
            let mut tune_error = None;
            let mut exit = None;
            let result = (|| {
                let mut redirects = Vec::new();
                // First, so a plugin that cancels leaves nothing mounted or written.
                if let Some((host, snap)) = &lua {
                    let run = host.before_run(lua_run(&spec), snap.clone()).ok_or("cancelled by a plugin")?;
                    redirects = path_redirect::links(snap, &run.path_redirects, &plan.extra)?;
                    apply_run(&mut spec, run);
                }
                #[cfg(windows)]
                let steam = steam::ClientLaunch::detect(
                    steam_app,
                    &spec,
                    &game_dir,
                    choice,
                    plan.extra.is_empty() && force_load.is_empty() && redirects.is_empty(),
                )?;
                resume_cleanup(&state_dir).map_err(|e| e.to_string())?;
                let mut backend = backend::make(choice, link_mode, dll, &state_dir, log_level, sink)?;
                backend_name = if choice == crate::settings::BackendChoice::Steam { "steam" } else { backend.name() };
                if !redirects.is_empty() {
                    if backend_name != "usvfs" {
                        return Err("Path redirects require usvfs. Select usvfs or disable the plugin requesting them.".into());
                    }
                    path_redirect::prepare(&redirects)?;
                    plan.extra.extend(redirects);
                }
                // Reloaded-II's loader runs on .NET: installed first when missing.
                let libraries: Vec<String> = force_load.iter().flat_map(|r| r.libraries.iter().cloned()).collect();
                if let Some(installed) = dotnet::ensure(&libraries)? {
                    notes.push(format!("Installed {installed} for Reloaded-II's loader"));
                }
                // Restored when this closure returns, also on errors.
                let _load_order = Replaced::write(load_order)?;
                moon_core::plugins::set_file_times(&file_times).map_err(|e| e.to_string())?;
                // Real files in the game folder for the run (ENB, the SKSE loader), before the
                // program is looked at; taken away when this closure returns, also on errors.
                // Copies when the mods must stay as they are: a write through a link reaches them.
                let placed_mode = if plan.keep_mods { moon_deploy::link::LinkMode::Copy } else { link_mode };
                let mut root = moon_deploy::root::RootDeploy::new(state_dir.join("root"), placed_mode);
                root.mount(&game_dir, root_files, root_save, &plan.target).map_err(|e| e.to_string())?;
                // The link backend leaves the documents folder alone: say so, the game would
                // otherwise read other INIs than MO2 gives it, silently.
                let skipped = backend.name() == "link" && !plan.extra.is_empty();
                let overlay = loader::build_flagrum(flagrum.as_ref(), overlay, &mut notes)?;
                // Hooks come too late for the proxy DLLs the loader reads at start: usvfs loads
                // them once hooked; a DLL that cannot makes them real files for the run (left
                // over ones of a crashed run go first).
                let mut early = LinkBackend::new(state_dir.join("early"), placed_mode);
                early.unmount().map_err(|e| e.to_string())?;
                if let Err(e) = backend.mount(&plan, &overlay) {
                    if matches!(e, moon_deploy::Error::Partial(..)) {
                        backend.unmount().map_err(|e| e.to_string())?;
                    }
                    return Err(e.to_string());
                }
                // Reloaded-II's loader comes in only by being loaded into the game once hooked,
                // which the link backend cannot do: the game would run without mods, silently.
                let injects = |r: &moon_core::game::ForceLoad| {
                    r.libraries.iter().any(|l| moon_core::moon_reloaded::bootstrap::is_bootstrapper(Path::new(l)))
                };
                if backend.name() == "link" && force_load.iter().any(injects) {
                    let _ = backend.unmount();
                    return Err("Reloaded-II's loader needs the usvfs backend (or Reloaded-II's ASI loader deployed in the game folder)".into());
                }
                let files = if backend.name() == "link" {
                    Vec::new()
                } else {
                    // The initial executable and its working directory must exist before
                    // Windows can start the hooked process. Use the same temporary deployment
                    // as early DLLs, keeping the executable at its virtual destination.
                    let mut files = early::launch_files(&plan, &overlay, &spec);
                    files.extend(early::load(
                        backend.as_mut(),
                        (&plan, &overlay),
                        &spec.program,
                        &force_load,
                        &game_dir,
                    ));
                    files.sort_unstable_by(|a, b| a.rel.cmp(&b.rel));
                    files.dedup_by(|a, b| a.rel == b.rel);
                    files
                };
                if !files.is_empty()
                    && let Err(e) = early.mount_files(&plan.target, &files)
                {
                    let _ = early.unmount();
                    let _ = backend.unmount();
                    return Err(e.to_string());
                }
                // Each program of the run once, for the plugins' `started`.
                let mut seen = std::collections::BTreeSet::new();
                let mut started = |pid: u32| {
                    if let Some((host, snap)) = &lua
                        && seen.insert(pid)
                    {
                        host.event(moon_lua::Event::Started { run: lua_run(&spec), pid }, snap.clone());
                    }
                };
                let mut on_start = |pid| {
                    started(pid);
                    if let Err(e) = moon_deploy::tune(pid, tuning.0, tuning.1) {
                        tune_error = Some(e.to_string());
                    }
                };
                let mut descendants = None;
                let mut direct = |on_start: &mut dyn FnMut(u32)| {
                    let mut running = backend.launch(&spec)?;
                    launched.set(vec![running.pid()]);
                    on_start(running.pid());
                    let code = running.wait();
                    descendants = Some(moon_deploy::Descendants::new(running, &game_dir));
                    code
                };
                #[cfg(windows)]
                let run = match steam {
                    Some(client) => client.run(&launched, &mut on_start),
                    None => direct(&mut on_start),
                };
                #[cfg(not(windows))]
                let run = direct(&mut on_start);
                // A launcher exits once it has started the game, hooked as its child: the
                // overlay stays while any hooked process runs (MO2 waits the same way), or the
                // game that is not hooked yet.
                while run.is_ok() && !launched.stopped() {
                    let hooked = backend.hooked_processes();
                    let pids = match &mut descendants {
                        Some(descendants) => descendants.running(&hooked),
                        None => hooked,
                    };
                    if pids.is_empty() {
                        break;
                    }
                    launched.set(pids.clone());
                    pids.iter().for_each(|&pid| started(pid));
                    moon_deploy::wait_any(&pids, std::time::Duration::from_millis(500));
                }
                launched.set(Vec::new());
                launched.cleaning.store(true, Ordering::Relaxed);
                ctx.request_repaint();
                let unmounted = backend.unmount().and(early.unmount()).and(root.unmount().map(drop));
                let code = run.map_err(|e| e.to_string())?;
                exit = Some(code);
                unmounted.map_err(|e| e.to_string())?;
                Ok((code, skipped))
            })();
            if let (Some((host, snap)), Some(exit_code)) = (lua, exit) {
                host.event(moon_lua::Event::AfterRun { run: lua_run(&spec), exit_code }, snap);
            }
            Done::Exited { title, backend: backend_name, result, tune_error, notes }
        });
    }
}

/// A launch as the plugins see it.
fn lua_run(spec: &LaunchSpec) -> moon_lua::Run {
    let text = |s: &std::ffi::OsStr| s.to_string_lossy().into_owned();
    moon_lua::Run {
        path_redirects: Default::default(),
        program: text(spec.program.as_os_str()),
        args: spec.args.iter().map(|a| text(a)).collect(),
        env: spec.env.iter().map(|(k, v)| (text(k), text(v))).collect(),
        cwd: spec.cwd.as_ref().map(|c| text(c.as_os_str())).unwrap_or_default(),
    }
}

/// Take what `before_run` changed: the arguments, the environment and the folder.
fn apply_run(spec: &mut LaunchSpec, run: moon_lua::Run) {
    spec.args = run.args.into_iter().map(Into::into).collect();
    spec.env = run.env.into_iter().map(|(k, v)| (k.into(), v.into())).collect();
    spec.cwd = (!run.cwd.is_empty()).then(|| PathBuf::from(run.cwd));
}
