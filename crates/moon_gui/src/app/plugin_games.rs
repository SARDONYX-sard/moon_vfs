//! Games the Lua plugins add (`game_db` in their `init.lua`): read again each time the
//! plugins load, put between the built-in games and the user's own (see
//! `moon_core::game`).

use std::collections::BTreeSet;

use moon_core::{GameDef, GameRegistry};

use super::{Action, App};

impl App {
    /// The plugins just loaded: rebuild the game list if what they add changed, then open
    /// the instance that waited for them.
    pub(super) fn plugin_games_loaded(&mut self) {
        let Some(lua) = &mut self.lua else { return };
        let mut games = Vec::new();
        let mut errors = Vec::new();
        for info in lua.plugins.iter().filter(|p| p.enabled).filter_map(|p| p.info.as_ref()) {
            let none = BTreeSet::new();
            let granted = lua.stored.granted.get(&info.id).unwrap_or(&none);
            for (i, value) in info.granted_games(granted).into_iter().enumerate() {
                match serde_json::from_value::<GameDef>(value) {
                    Ok(game) => games.push(game),
                    Err(e) => errors.push(format!("Plugin {}: game_db[{}]: {e}", info.id, i.saturating_add(1))),
                }
            }
        }
        let open = lua.open_after_load.take();
        // A reload that changes nothing (a setting saved, a plugin without games turned on)
        // keeps the list: no file read, no error shown twice.
        if lua.games.as_ref() != Some(&games) {
            match GameRegistry::load_with(&self.home, games.clone()) {
                Ok(registry) => {
                    self.games = registry;
                    // The open instance has a copy: a library just refused must not be loaded by
                    // its next launch, nor one just allowed wait for a reopen.
                    if let Some(session) = &mut self.session
                        && let Some(game) = self.games.get(&session.instance.game.id)
                    {
                        session.instance.game.force_load.clone_from(&game.force_load);
                    }
                }
                Err(e) => errors.push(e.to_string()),
            }
            if let Some(lua) = &mut self.lua {
                lua.games = Some(games);
            }
        }
        for e in errors {
            self.error(e);
        }
        if let Some(name) = open {
            self.actions.push(Action::OpenInstance(name));
        }
    }

    /// Whether opening `name` failed for a game a plugin may add once loaded: then it opens
    /// after the plugins load instead (at startup the last instance opens before they have).
    pub(super) fn wait_for_plugin_games(&mut self, name: &str, error: &moon_core::Error) -> bool {
        let Some(lua) = &mut self.lua else { return false };
        if lua.games.is_some() || !matches!(error, moon_core::Error::UnknownGame(_)) {
            return false;
        }
        lua.open_after_load = Some(name.to_owned());
        true
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, time::Duration};

    use moon_core::GameDef;
    use moon_lua::{Host, Message};

    /// The example plugin's games are game definitions as the app reads them.
    #[test]
    fn the_example_games_read_as_game_definitions() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins");
        let (tx, rx) = crossbeam_channel::unbounded();
        let host = Host::start(dir, ["unreal_games".to_owned()].into(), BTreeMap::new(), move |m| {
            let _ = tx.send(m);
        });
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Message::Loaded);
        let plugin = host.plugins().into_iter().find(|p| p.folder == "unreal_games").unwrap();
        let info = plugin.info.unwrap_or_else(|| panic!("{:?}", plugin.error));
        let games: Vec<GameDef> = info.game_db.into_iter().map(|g| serde_json::from_value(g).unwrap()).collect();
        assert_eq!(games.len(), 2);
        assert_eq!(games[0].steam_ids, [3489700]);
        assert_eq!(games[1].executables[0].binary, "LOP.exe");
        assert_eq!(games[1].saves_dir, "%GAME_PATH%/LiesofP/Saved/SaveGames/*");
    }

    /// `moon.path` offers what moon_core expands.
    #[test]
    fn plugin_path_constants_are_the_path_variables() {
        let names: Vec<String> = moon_lua::PATHS.iter().map(|(name, _)| format!("%{name}%")).collect();
        assert_eq!(names, moon_core::instance::PATH_VARIABLES);
    }
}
