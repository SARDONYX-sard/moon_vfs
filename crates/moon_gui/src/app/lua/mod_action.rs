//! Context-menu actions on installed mods.

use std::path::{Path, PathBuf};

use moon_core::{ModId, ModKind, Session};
use moon_lua::{ModEdit, ModTarget, Plugin, permission::WRITE_TARGET_MOD};

use super::{App, Stored, snapshot_of};
use crate::jobs::Done;

#[derive(Debug)]
pub(crate) struct ModAction {
    pub title: String,
    pub state: ModActionState,
    plugin: String,
    token: u64,
    mod_id: ModId,
    instance: PathBuf,
    profile: String,
    root: PathBuf,
    files: Vec<String>,
}

#[derive(Debug)]
pub(crate) enum ModActionState {
    Preparing,
    Applying,
    Failed(String),
}

impl ModAction {
    fn matches(&self, session: &Session) -> bool {
        if session.instance.dir() != self.instance || session.profile.name != self.profile {
            return false;
        }

        session
            .mods()
            .get(self.mod_id)
            .is_some_and(|entry| entry.kind == ModKind::Regular && session.mod_dir(&entry.dir_name()) == self.root)
    }
}

fn permits_mod_edit(plugins: &[Plugin], stored: &Stored, id: &str) -> bool {
    if !stored.enabled.contains(id) || !stored.granted.get(id).is_some_and(|grants| grants.contains(WRITE_TARGET_MOD)) {
        return false;
    }

    plugins.iter().any(|plugin| {
        plugin.enabled
            && plugin.folder == id
            && plugin
                .info
                .as_ref()
                .is_some_and(|info| info.permissions.iter().any(|permission| permission == WRITE_TARGET_MOD))
    })
}

impl App {
    pub(crate) fn lua_mod_actions(&self, game: &str) -> Vec<(String, String)> {
        let Some(lua) = &self.lua else { return Vec::new() };
        let lang = self.ui_lang();

        lua.plugins
            .iter()
            .filter(|plugin| plugin.enabled)
            .filter_map(|plugin| {
                let info = plugin.info.as_ref()?;
                if !info.applies_to(game) {
                    return None;
                }

                let title = info.mod_action.as_ref()?;
                Some((info.id.clone(), plugin.locales.label(&lang, title)))
            })
            .collect()
    }

    pub(crate) fn run_lua_mod_action(&mut self, id: String, title: String, mod_id: ModId) {
        let lang = self.ui_lang();
        let (Some(lua), Some(session)) = (&mut self.lua, &self.session) else { return };
        if lua.mod_action.is_some() {
            return;
        }

        let Some(entry) = session.mods().get(mod_id).filter(|entry| entry.kind == ModKind::Regular) else { return };
        let files: Vec<String> =
            session.files(mod_id).into_iter().flat_map(|files| files.iter()).map(|file| file.rel.to_string()).collect();
        let target = ModTarget { name: entry.name.clone(), files: files.clone() };

        lua.next_action = lua.next_action.wrapping_add(1);
        let token = lua.next_action;
        let state = if lua.host.run_mod_action(id.clone(), token, target, snapshot_of(session, &lang)) {
            ModActionState::Preparing
        } else {
            ModActionState::Failed("Lua plugin host is unavailable".into())
        };

        lua.mod_action = Some(ModAction {
            title,
            state,
            plugin: id,
            token,
            mod_id,
            instance: session.instance.dir().to_path_buf(),
            profile: session.profile.name.clone(),
            root: session.mod_dir(&entry.dir_name()),
            files,
        });
    }

    pub(super) fn lua_mod_plan(&mut self, token: u64, result: Result<Option<ModEdit>, String>) {
        let Some(lua) = &mut self.lua else { return };
        let Some(action) = lua.mod_action.as_mut().filter(|action| action.token == token) else { return };
        let plan = match result {
            Ok(Some(plan)) => plan,
            Ok(None) => {
                lua.mod_action = None;
                return;
            }
            Err(error) => {
                action.state = ModActionState::Failed(error);
                return;
            }
        };

        // The user may change permissions or the active mod while Lua waits on its dialog.
        let allowed = permits_mod_edit(&lua.plugins, &lua.stored, &action.plugin);
        let same_target = self.session.as_ref().is_some_and(|session| action.matches(session));
        if !allowed || !same_target || self.running.is_some() || self.jobs.is_busy() {
            action.state = ModActionState::Failed(
                "The mod edit is unavailable. Check the permission and that the same mod is open and idle.".into(),
            );
            return;
        }

        let root = action.root.clone();
        let files = action.files.clone();
        let started =
            self.jobs.spawn_quiet("mod file edit", move || Done::LuaModEdited(token, apply(&root, &files, plan)));
        action.state = if started {
            ModActionState::Applying
        } else {
            ModActionState::Failed("Could not start the mod edit job".into())
        };
    }

    pub(in crate::app) fn lua_mod_edited(&mut self, token: u64, result: Result<String, String>) {
        let Some(lua) = &mut self.lua else { return };
        let Some(action) = lua.mod_action.as_mut().filter(|action| action.token == token) else { return };

        let success = match result {
            Ok(success) => success,
            Err(error) => {
                action.state = ModActionState::Failed(error);
                return;
            }
        };

        if let Some(session) = self.session.as_mut().filter(|session| action.matches(session)) {
            session.rescan(action.mod_id);
            self.rows.invalidate();
        }

        lua.mod_action = None;
        self.info(success);
    }

    pub(crate) fn mod_edit_is_running(&self) -> bool {
        self.lua
            .as_ref()
            .and_then(|lua| lua.mod_action.as_ref())
            .is_some_and(|action| matches!(action.state, ModActionState::Applying))
    }
}

fn apply(root: &Path, files: &[String], plan: ModEdit) -> Result<String, String> {
    let edits: Vec<_> = plan
        .files
        .into_iter()
        .map(|edit| moon_core::mod_edit::FileEdit {
            from: edit.from,
            to: edit.to,
            replace: edit.replace.into_iter().map(|rule| (rule.from, rule.to)).collect(),
        })
        .collect();

    moon_core::mod_edit::apply(root, files, &edits).map_err(|error| error.to_string())?;
    Ok(plan.success)
}
