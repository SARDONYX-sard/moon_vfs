//! The plugin thread: owns every plugin's Lua state and runs the calls the GUI sends, one at
//! a time. The GUI never runs Lua, so a slow plugin cannot freeze the window; answers come
//! back through the callback given at start.

use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
};

use crossbeam_channel::{Receiver, Sender};
use mlua::{Function, Lua, Table, Value as LuaValue};

use crate::{
    InstallPlan, Listing, Message, ModEdit, ModTarget, Outcome, Plugin, Reach,
    ctx::{self, Effects},
    dialog::Asker,
    locale::{Locales, Tr},
    manifest::{Info, Values},
    mod_action::Scope,
    sandbox,
    snapshot::{Run, Snapshot},
    tree::{self, Tree},
};

/// The extra arguments of an event, after `ctx`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    InstanceOpened,
    ProfileChanged {
        old: String,
        new: String,
    },
    /// `files`: those of the mod, for a plugin allowed to read them.
    Installed {
        name: String,
        files: Vec<String>,
    },
    ModToggled {
        names: Vec<String>,
        enabled: bool,
    },
    AfterRun {
        run: Run,
        exit_code: Option<i32>,
    },
    /// A program Moon VFS started is running (also one a launcher started, hooked).
    Started {
        run: Run,
        pid: u32,
    },
}

impl Event {
    pub(crate) const fn name(&self) -> &'static str {
        match self {
            Self::InstanceOpened => "instance_opened",
            Self::ProfileChanged { .. } => "profile_changed",
            Self::Installed { .. } => "installed",
            Self::ModToggled { .. } => "mod_toggled",
            Self::AfterRun { .. } => "after_run",
            Self::Started { .. } => "started",
        }
    }
}

pub(crate) enum Job {
    Reload { enabled: BTreeSet<String>, settings: BTreeMap<String, Values> },
    Settings { id: String, values: Values },
    Granted { id: String, permissions: BTreeSet<String> },
    Tool { id: String, mods: Listing, snap: Box<Snapshot> },
    ModAction { id: String, token: u64, target: ModTarget, snap: Box<Snapshot> },
    Event { event: Event, snap: Box<Snapshot> },
    BeforeRun { run: Run, snap: Box<Snapshot>, reply: Sender<Option<Run>> },
    Install { files: Vec<String>, fomod: bool, snap: Box<Snapshot>, reply: Sender<InstallPlan> },
}

/// A plugin that is on and loaded.
struct Loaded {
    lua: Lua,
    table: Table,
    info: Info,
    locales: Rc<Locales>,
}

struct State {
    dir: PathBuf,
    loaded: Vec<Loaded>,
    settings: BTreeMap<String, Values>,
    /// The permissions the user allowed, by plugin id.
    granted: BTreeMap<String, BTreeSet<String>>,
    list: Arc<Mutex<Vec<Plugin>>>,
    /// Shared with the dialogs of the running call.
    notify: Rc<dyn Fn(Message)>,
}

pub(crate) fn run(
    dir: PathBuf,
    jobs: &Receiver<Job>,
    list: Arc<Mutex<Vec<Plugin>>>,
    notify: Box<dyn Fn(Message) + Send>,
) {
    let notify: Rc<dyn Fn(Message)> = Rc::new(notify);
    let mut state =
        State { dir, loaded: Vec::new(), settings: BTreeMap::new(), granted: BTreeMap::new(), list, notify };
    for job in jobs {
        match job {
            Job::Reload { enabled, settings } => {
                state.settings = settings;
                state.reload(&enabled);
                (state.notify)(Message::Loaded);
            }
            Job::Settings { id, values } => {
                state.settings.insert(id, values);
            }
            Job::Granted { id, permissions } => {
                state.granted.insert(id, permissions);
            }
            Job::Tool { id, mods, snap } => state.tool(&id, mods, &snap),
            Job::ModAction { id, token, target, snap } => {
                let result = state.mod_action(&id, target, &snap);
                (state.notify)(Message::ModAction { token, result });
            }
            Job::Event { event, snap } => state.event(&event, &snap),
            Job::BeforeRun { run, snap, reply } => {
                let _ = reply.send(state.before_run(run, &snap));
            }
            Job::Install { files, fomod, snap, reply } => {
                let _ = reply.send(state.install(&files, fomod, &snap));
            }
        }
    }
}

impl State {
    /// Only what the plugin asks for and the user allowed: an allowance outlives a plugin
    /// update that drops the request.
    fn granted(&self, plugin: &Info) -> BTreeSet<String> {
        let allowed = self.granted.get(&plugin.id);
        plugin.permissions.iter().filter(|p| allowed.is_some_and(|a| a.contains(*p))).cloned().collect()
    }

    /// Load the plugins that are on; the others are listed by folder only. Their code does
    /// not run until the user turns them on: plugins are code from strangers.
    fn reload(&mut self, enabled: &BTreeSet<String>) {
        self.loaded.clear();
        let mut list = Vec::new();
        for (folder, dir) in folders(&self.dir) {
            let mut plugin = Plugin { folder: folder.clone(), dir: dir.clone(), ..Plugin::default() };
            if enabled.contains(&folder) {
                match load(&dir, &folder) {
                    Ok(loaded) => {
                        plugin.info = Some(loaded.info.clone());
                        plugin.locales = (*loaded.locales).clone();
                        self.loaded.push(loaded);
                    }
                    Err(e) => plugin.error = Some(e.to_string()),
                }
            }
            plugin.enabled = enabled.contains(&folder);
            list.push(plugin);
        }
        *self.list.lock().unwrap_or_else(PoisonError::into_inner) = list;
    }

    /// Call `f` of plugin `at` with a fresh `ctx` and the budget; report what it asked for.
    fn call<R>(&self, at: usize, snap: &Snapshot, f: impl FnOnce(&Lua, Table) -> mlua::Result<R>) -> mlua::Result<R> {
        let plugin = &self.loaded[at];
        let lua = &plugin.lua;
        lua.set_app_data(Effects::default());
        let asker = Asker { plugin: plugin.info.id.clone(), notify: Rc::clone(&self.notify), busy: Cell::default() };
        lua.set_app_data(asker);
        lua.set_app_data(Tr { lang: snap.lang.clone(), locales: Rc::clone(&plugin.locales) });
        let empty = Values::new();
        let stored = self.settings.get(&plugin.info.id).unwrap_or(&empty);
        let settings = plugin.info.settings_with(stored);
        let granted = self.granted(&plugin.info);
        let result = ctx::build(lua, snap, &settings, &granted).and_then(|ctx| sandbox::timed(lua, || f(lua, ctx)));
        if lua.remove_app_data::<Asker>().is_some_and(|asker| asker.busy.get()) {
            (self.notify)(Message::Busy { plugin: plugin.info.id.clone(), line: None });
        }
        lua.remove_app_data::<Tr>();
        let effects = lua.remove_app_data::<Effects>().map(|e| e.0.into_inner()).unwrap_or_default();
        if !effects.is_empty() || result.is_err() {
            let error = result.as_ref().err().map(ToString::to_string);
            (self.notify)(Message::Done(Outcome { plugin: plugin.info.id.clone(), effects, error }));
        }
        result
    }

    /// The plugins on for the snapshot's game.
    fn for_game<'a>(&'a self, snap: &'a Snapshot) -> impl Iterator<Item = usize> + 'a {
        (0..self.loaded.len()).filter(|&i| self.loaded[i].info.applies_to(&snap.game.id))
    }

    /// [`Self::call`] with the mods of `scope` in reach; the edits it asks for go to the GUI.
    fn call_with_mods(
        &self,
        at: usize,
        snap: &Snapshot,
        reach: Reach,
        mods: Listing,
        f: impl FnOnce(Table) -> mlua::Result<()>,
    ) {
        let plugin = &self.loaded[at];
        let scope = Scope::new(reach, mods);
        plugin.lua.set_app_data(scope.clone());
        let result = self.call(at, snap, |_, ctx| f(ctx));
        plugin.lua.remove_app_data::<Scope>();
        // A call that failed halfway changes nothing.
        if let (Ok(()), Some(batch)) = (result, scope.take()) {
            (self.notify)(Message::ModEdits {
                plugin: plugin.info.id.clone(),
                instance: snap.instance.dir.clone(),
                reach,
                batch,
            });
        }
    }

    fn tool(&self, id: &str, mods: Listing, snap: &Snapshot) {
        let Some(at) = self.loaded.iter().position(|p| p.info.id == id) else { return };
        self.call_with_mods(at, snap, Reach::All, mods, |ctx| {
            let tool: Table = self.loaded[at].table.get("tool")?;
            tool.get::<Function>("run")?.call::<()>(ctx)
        });
    }

    fn mod_action(&self, id: &str, target: ModTarget, snap: &Snapshot) -> Result<Option<ModEdit>, String> {
        let at = self
            .for_game(snap)
            .find(|&at| {
                let info = &self.loaded[at].info;
                info.id == id && info.mod_action.is_some()
            })
            .ok_or_else(|| format!("Mod action is unavailable: {id}"))?;
        let plugin = &self.loaded[at];
        let can_read = self.granted(&plugin.info).contains(crate::permission::READ_TARGET_MOD);
        let scope = Scope::one(Reach::Target, target.clone());
        plugin.lua.set_app_data(scope.clone());

        let result = self.call(at, snap, |lua, ctx| {
            let action: Table = plugin.table.get("mod_action")?;
            let selected = lua.create_table()?;
            selected.set("name", target.name)?;
            if can_read {
                selected.set("files", target.files)?;
            }

            action.get::<Function>("run")?.call::<()>((ctx, selected))
        });

        plugin.lua.remove_app_data::<Scope>();
        result.map_err(|error| error.to_string())?;
        Ok(scope.take().map(|batch| ModEdit {
            files: batch.mods.into_iter().flat_map(|(_, files)| files).collect(),
            success: batch.success,
        }))
    }

    fn event(&self, event: &Event, snap: &Snapshot) {
        for at in self.for_game(snap).collect::<Vec<_>>() {
            let Some(f) = handler(&self.loaded[at].table, event.name()) else { continue };
            if let Event::Installed { name, files } = event {
                let target = ModTarget { name: name.clone(), files: files.clone() };
                let mods: Listing = Box::new(move || vec![target]);
                self.call_with_mods(at, snap, Reach::Installed, mods, |ctx| f.call::<()>((ctx, name.as_str())));
                continue;
            }
            let _ = self.call(at, snap, |lua, ctx| match event {
                Event::InstanceOpened | Event::Installed { .. } => f.call::<()>(ctx),
                Event::ProfileChanged { old, new } => f.call::<()>((ctx, old.as_str(), new.as_str())),
                Event::ModToggled { names, enabled } => f.call::<()>((ctx, names.clone(), *enabled)),
                Event::AfterRun { run, exit_code } => f.call::<()>((ctx, ctx::run_table(lua, run)?, *exit_code)),
                Event::Started { run, pid } => f.call::<()>((ctx, ctx::run_table(lua, run)?, *pid)),
            });
        }
    }

    /// Every `before_run` in turn; `None` when one returned `false` (the launch is cancelled).
    fn before_run(&self, mut run: Run, snap: &Snapshot) -> Option<Run> {
        for at in self.for_game(snap).collect::<Vec<_>>() {
            let Some(f) = handler(&self.loaded[at].table, "before_run") else { continue };
            let changed = self.call(at, snap, |lua, ctx| {
                let t = ctx::run_table(lua, &run)?;
                let keep = !matches!(f.call::<LuaValue>((ctx, &t))?, LuaValue::Boolean(false));
                keep.then(|| ctx::read_run(lua, &t, &run, &self.granted(&self.loaded[at].info))).transpose()
            });
            match changed {
                Ok(Some(next)) => run = next,
                Ok(None) => return None,
                // A broken plugin does not stop the game: its error is reported.
                Err(_) => {}
            }
        }
        Some(run)
    }
}

impl State {
    /// Ask the installers, highest priority first, until one takes the archive. With a FOMOD
    /// installer in the archive only those above the built-in one (priority 100) are asked.
    /// A failing installer is skipped: the next one, or the built-in install, gets it.
    fn install(&self, files: &[String], fomod: bool, snap: &Snapshot) -> InstallPlan {
        let mut order: Vec<(usize, i64)> = self
            .for_game(snap)
            .filter_map(|at| Some((at, self.loaded[at].info.installer?)))
            .filter(|&(_, priority)| !fomod || priority > 100)
            .collect();
        order.sort_by_key(|&(_, priority)| std::cmp::Reverse(priority));
        for (at, _) in order {
            let plan = self.call(at, snap, |lua, ctx| {
                let installer: Table = self.loaded[at].table.get("installer")?;
                let tree = Tree::new(files);
                let supported = match installer.get::<Option<Function>>("supported")? {
                    Some(f) => f.call::<bool>((tree::userdata(lua, &tree)?, ctx.clone()))?,
                    None => true,
                };
                if !supported {
                    return Ok(None);
                }
                let value = installer.get::<Function>("install")?.call((tree::userdata(lua, &tree)?, ctx))?;
                tree::returned(&value).map(Some)
            });
            let plugin = self.loaded[at].info.id.clone();
            match plan {
                Ok(Some(Some(moves))) => return InstallPlan::Moves { plugin, moves },
                Ok(Some(None)) => return InstallPlan::Cancel { plugin },
                Ok(None) | Err(_) => {}
            }
        }
        InstallPlan::Builtin
    }
}

fn handler(table: &Table, name: &str) -> Option<Function> {
    table.get::<Option<Table>>("on").ok()??.get::<Option<Function>>(name).ok()?
}

/// The plugin folders (those with an `init.lua`), by name.
pub(crate) fn folders(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.join("init.lua").is_file())
        .filter_map(|p| Some((p.file_name()?.to_string_lossy().into_owned(), p)))
        .collect();
    out.sort_by_cached_key(|(name, _)| name.to_lowercase());
    out
}

fn load(dir: &Path, folder: &str) -> mlua::Result<Loaded> {
    let lua = sandbox::new_state(dir)?;
    let (table, info) = crate::compat::load(&lua, dir, folder)?;
    let locales = Rc::new(Locales::load(dir).map_err(mlua::Error::runtime)?);
    Ok(Loaded { lua, table, info, locales })
}
