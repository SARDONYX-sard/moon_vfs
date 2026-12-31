//! The Lua plugins in the app: the plugin thread's handle, which ones are on and their
//! settings (one row of the store), the snapshot each call gets, and what their effects do.
//!
//! The GUI never runs Lua: calls go to the plugin thread and answers come back as
//! `Done::Lua` through the job channel.

use std::collections::{BTreeMap, BTreeSet};

use crate::ui::log_window::Kind;
use moon_core::{ModKind, Session, home::ns};
use moon_lua::{Effect, Event, Host, Level, Message, Plugin, Snapshot, Values, snapshot};
use serde::{Deserialize, Serialize};

use super::App;

mod mod_action;
mod mod_edits;
use mod_action::ModAction;
pub(crate) use mod_action::ModActionState;
pub(crate) use mod_edits::Edited;

/// Store key (settings namespace) of [`Stored`].
const KEY: &str = "lua_plugins";

/// What is kept between runs.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Stored {
    /// Plugin folders turned on. A new plugin is off until the user turns it on.
    pub enabled: BTreeSet<String>,
    /// Settings by plugin id.
    pub settings: BTreeMap<String, Values>,
    /// Permissions allowed, by plugin id.
    pub granted: BTreeMap<String, BTreeSet<String>>,
    /// Permissions the user answered for (allowed or not), by plugin id: not asked again.
    pub asked: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Debug)]
pub(crate) struct LuaPlugins {
    pub host: Host,
    /// The list as last loaded.
    pub plugins: Vec<Plugin>,
    pub stored: Stored,
    /// The instance and profile last opened: a reopen with another profile is a profile
    /// change, anything else an instance opening.
    opened: Option<(String, String)>,
    /// Dialogs plugins wait on, shown one at a time.
    pub asks: std::collections::VecDeque<crate::ui::lua_ask::Pending>,
    /// Plugin ids waiting for the user to allow their new permissions.
    pub permission_asks: std::collections::VecDeque<String>,
    /// The games the plugins on add, as last put in the game list; `None` until they first
    /// load.
    pub games: Option<Vec<moon_core::GameDef>>,
    /// The instance to open once the plugins load: its game may be one of theirs.
    pub open_after_load: Option<String>,
    pub mod_action: Option<ModAction>,
    edits: mod_edits::ModEdits,
    next_action: u64,
    /// What the running call says it does (`{ spinner = true }`): one call runs at a time.
    busy: Option<crate::jobs::Running>,
}

impl App {
    /// Start the plugin thread on `<home>/plugins` (read only; the folder is made when the
    /// user opens it from Settings).
    pub(super) fn start_lua(&mut self) {
        let stored: Stored = self.home.store().get(ns::SETTINGS, KEY).ok().flatten().unwrap_or_default();
        // Definitions of an older moon_vfs are replaced; a folder never made stays unmade.
        // On a job: the plugins folder may be on a slow drive, and nothing waits for them.
        let dir = self.plugins_dir();
        let send = self.jobs.sender();
        let _ = std::thread::Builder::new().name("lua types".into()).spawn(move || {
            if dir.is_dir()
                && let Err(e) = moon_lua::api::write_types(&dir)
            {
                send(crate::jobs::Done::Failed(format!("{}: {e}", dir.display())));
            }
        });
        let send = self.jobs.sender();
        let host = Host::start(self.plugins_dir(), stored.enabled.clone(), stored.settings.clone(), move |m| {
            send(crate::jobs::Done::Lua(m));
        });
        for (id, permissions) in &stored.granted {
            host.set_granted(id.clone(), permissions.clone());
        }
        self.lua = Some(LuaPlugins {
            host,
            plugins: Vec::new(),
            stored,
            opened: None,
            asks: Default::default(),
            permission_asks: Default::default(),
            games: None,
            open_after_load: None,
            mod_action: None,
            edits: Default::default(),
            next_action: 0,
            busy: None,
        });
    }

    /// The UI language code (`system` resolved): what plugins translate into.
    pub(crate) fn ui_lang(&self) -> String {
        match self.settings.language.as_str() {
            "system" => moon_i18n::system_language(),
            code => code.to_owned(),
        }
    }

    pub(crate) fn plugins_dir(&self) -> std::path::PathBuf {
        self.home.plugins_dir()
    }

    pub(super) fn lua_message(&mut self, message: Message) {
        let Some(lua) = &mut self.lua else { return };
        match message {
            Message::Loaded => {
                lua.plugins = lua.host.plugins();
                lua.queue_permission_asks();
                self.plugin_games_loaded();
            }
            Message::Ask(ask) => lua.asks.push_back(crate::ui::lua_ask::Pending::new(ask)),
            Message::Busy { plugin, line } => {
                lua.busy = None;
                if let Some((level, text)) = line {
                    let running = self.jobs.tasks.start(format!("[{plugin}] {text}"));
                    self.log.push_task(kind(level), running.task.clone(), self.settings.log_level);
                    lua.busy = Some(running);
                }
            }
            Message::ModAction { token, result } => self.lua_mod_plan(token, result),
            Message::ModEdits { plugin, instance, reach, batch } => {
                self.queue_lua_edits(plugin, instance, reach, batch);
            }
            Message::Done(outcome) => {
                let id = outcome.plugin;
                for effect in outcome.effects {
                    self.lua_effect(&id, effect);
                }
                if let Some(e) = outcome.error {
                    self.error(format!("Plugin {id}: {e}"));
                }
            }
        }
    }

    fn lua_effect(&mut self, plugin: &str, effect: Effect) {
        match effect {
            Effect::Log(level, text) => {
                self.log.push(kind(level), &format!("[{plugin}] {text}"), self.settings.log_level);
            }
            Effect::Notify(text) => self.info(format!("{plugin}: {text}")),
            Effect::SetEnabled(names, on) => {
                let Some(session) = &self.session else { return };
                let ids: Vec<_> = names.iter().filter_map(|n| session.mods().find(n).map(|e| e.id)).collect();
                self.actions.push(super::Action::SetEnabled(ids, on));
            }
        }
    }

    /// Save which plugins are on and their settings, and load them again.
    pub(crate) fn save_lua(&mut self) {
        let Some(lua) = &self.lua else { return };
        let saved = self.home.store().put(ns::SETTINGS, KEY, &lua.stored);
        lua.host.reload(lua.stored.enabled.clone(), lua.stored.settings.clone());
        if let Err(e) = saved {
            self.error(e.to_string());
        }
    }

    pub(crate) fn run_lua_tool(&mut self, id: String) {
        let (Some(lua), Some(session)) = (&self.lua, &self.session) else { return };
        lua.host.run_tool(id, mod_edits::listing(session), snapshot_of(session, &self.ui_lang()));
    }

    /// Tell the plugins about `event` (nothing when none is loaded).
    pub(super) fn lua_event(&mut self, event: Event) {
        let (Some(lua), Some(session)) = (&self.lua, &self.session) else { return };
        if lua.plugins.iter().any(|p| p.info.is_some()) {
            lua.host.event(event, snapshot_of(session, &self.ui_lang()));
        }
    }

    /// Mod `id`, `name`, was installed.
    pub(super) fn lua_installed(&mut self, id: moon_core::ModId, name: String) {
        let Some(session) = &self.session else { return };
        let files = mod_edits::file_list(session, id);
        self.lua_event(Event::Installed { name, files });
    }

    /// An instance or profile was opened: `instance_opened` or `profile_changed`.
    pub(super) fn lua_opened(&mut self) {
        let Some(session) = &self.session else { return };
        let now = (session.instance.name().to_owned(), session.profile.name.clone());
        let Some(lua) = &mut self.lua else { return };
        let before = lua.opened.replace(now.clone());
        let event = match before {
            Some((instance, old)) if instance == now.0 && old != now.1 => Event::ProfileChanged { old, new: now.1 },
            _ => Event::InstanceOpened,
        };
        self.lua_event(event);
    }

    /// The plugin thread and a snapshot for a launch's `before_run`, when a plugin is loaded.
    pub(super) fn lua_call(&self) -> Option<(Host, Snapshot)> {
        let (lua, session) = (self.lua.as_ref()?, self.session.as_ref()?);
        lua.plugins.iter().any(|p| p.info.is_some()).then(|| (lua.host.clone(), snapshot_of(session, &self.ui_lang())))
    }
}

const fn kind(level: Level) -> Kind {
    match level {
        Level::Info => Kind::Info,
        Level::Warn => Kind::Warning,
        Level::Error => Kind::Error,
    }
}

fn path(p: impl AsRef<std::path::Path>) -> String {
    p.as_ref().display().to_string()
}

/// What a plugin call sees of the session.
pub(crate) fn snapshot_of(session: &Session, lang: &str) -> Snapshot {
    let instance = &session.instance;
    let profile = &session.profile;
    let settings = instance.profile_settings(&profile.name).unwrap_or_default();
    let mods = session
        .mods()
        .entries()
        .iter()
        .enumerate()
        .map(|(priority, e)| {
            let meta = session.meta(e.id);
            snapshot::Mod {
                name: e.name.clone(),
                enabled: e.enabled,
                priority,
                version: meta.map(|m| m.version.clone()).unwrap_or_default(),
                nexus_id: meta.and_then(|m| m.nexus_id),
                kind: match e.kind {
                    ModKind::Regular => "regular",
                    ModKind::Separator => "separator",
                    ModKind::Foreign => "foreign",
                },
            }
        })
        .collect();
    Snapshot {
        game: snapshot::Game {
            id: instance.game.id.clone(),
            name: instance.game.name.clone(),
            dir: path(&instance.config.game_dir),
            data_dir: path(instance.target_dir()),
            documents_dir: instance.game_documents_dir().map(path).unwrap_or_default(),
            saves_dir: instance.saves_dir().map(path).unwrap_or_default(),
        },
        instance: snapshot::Instance {
            name: instance.name().to_owned(),
            dir: path(instance.config.base(instance.dir())),
            mods_dir: path(instance.mods_dir()),
            downloads_dir: path(instance.downloads_dir()),
            overwrite_dir: path(instance.overwrite_dir()),
        },
        profile: snapshot::Profile {
            name: profile.name.clone(),
            dir: path(&profile.dir),
            local_inis: settings.local_inis,
            local_saves: settings.local_saves,
        },
        mods,
        game_files: None,
        file_versions: None,
        lang: lang.to_owned(),
    }
}
