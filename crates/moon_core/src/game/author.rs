//! Defining a new game from its install directory, without code.
//!
//! In MO2 supporting a new game means writing a Python plugin. Here a game is data
//! ([`GameDef`]), and this module provides what a "new game" dialog needs to fill it in from
//! a Steam app the user picks: guesses for the directory to virtualize and the executables,
//! and saving the result in the home's store so it behaves like a built-in game.

use std::path::Path;

use super::{ExecutableDef, GameDef, GameRegistry};
use crate::{AppHome, error::Result, home::ns};

/// Data directory names used by popular engines, most specific first.
const DATA_DIR_GUESSES: &[&str] = &["Data", "Data Files", "Content/Paks/~mods", "Mods", "mods"];

/// File name endings of programs worth offering as executables.
const PROGRAM_SUFFIXES: &[&str] = &[".exe", ".sh", ".x86_64"];

/// How deep below the game root programs are searched (`bin/x64/Game.exe` is depth 3).
const PROGRAM_DEPTH: usize = 3;

impl GameDef {
    /// A definition with guessed values for a game installed at `game_dir`.
    pub fn guess(name: &str, steam_app_id: Option<u32>, game_dir: &Path) -> Self {
        let mut programs = find_programs(game_dir);
        // The one named like the game first: it becomes the instance's Run default and icon.
        programs.sort_by_key(|p| !super::named_like(p, name));
        let executables =
            programs.into_iter().map(|binary| ExecutableDef { title: title_of(&binary), binary }).collect();
        Self {
            id: slug(name),
            name: name.to_owned(),
            // A game folder in a Steam library names its app: Steam needs the id at launch.
            steam_ids: steam_app_id.or_else(|| moon_steam::app_at(game_dir).map(|a| a.app_id)).into_iter().collect(),
            data_dir: guess_data_dir(game_dir),
            mo2_names: vec![name.to_owned()],
            executables,
            ..Self::default()
        }
    }

    /// The definition of MO2 game `name` for an import: the one of the MO2 game plugin
    /// installed on this machine when there is one (it knows where the game reads mods),
    /// else a guess from `game_dir`.
    pub fn for_mo2(name: &str, game_dir: &Path) -> Self {
        crate::mo2::game_plugins::find_installed(name).unwrap_or_else(|| Self::guess(name, None, game_dir))
    }
}

impl GameRegistry {
    /// Store a definition made in a front end and register it.
    ///
    /// # Errors
    /// Fails on a store error.
    pub fn save_user_game(&mut self, home: &AppHome, game: GameDef) -> Result<()> {
        self.save_user_games(home, vec![game])
    }

    /// Give game `id` the Steam app id of the library its install `game_dir` is in, when its
    /// definition has none (one guessed before the id was read, or a built-in one without),
    /// and store it: read once, not at every launch. Returns the id found.
    ///
    /// # Errors
    /// Fails on a store error.
    pub fn fill_steam_id(&mut self, home: &AppHome, id: &str, game_dir: &Path) -> Result<Option<u32>> {
        let Some(def) = self.get(id).filter(|d| d.steam_ids.is_empty()) else { return Ok(None) };
        let Some(app) = moon_steam::app_at(game_dir) else { return Ok(None) };
        let def = GameDef { steam_ids: vec![app.app_id], ..def.clone() };
        self.save_user_game(home, def)?;
        Ok(Some(app.app_id))
    }

    /// Store the Steam ids of `game` (found while its instance opened) when its stored
    /// definition has none; nothing otherwise.
    ///
    /// # Errors
    /// Fails on a store error.
    pub fn remember_steam_ids(&mut self, home: &AppHome, game: &GameDef) -> Result<()> {
        let Some(def) = self.get(&game.id).filter(|d| d.steam_ids.is_empty() && !game.steam_ids.is_empty()) else {
            return Ok(());
        };
        let def = GameDef { steam_ids: game.steam_ids.clone(), ..def.clone() };
        self.save_user_game(home, def)
    }

    /// Repair game `id` when its data folder is the game folder itself (`""`, a guess that
    /// found nothing) while the game folder is an Unreal Engine executable's: the game reads
    /// no mod there, so nothing would apply. The MO2 plugin's data folder is taken when one is
    /// installed, else the install root ([`guess_data_dir`]). Returns the stored definition.
    ///
    /// # Errors
    /// Fails on a store error.
    pub fn repair_data_dir(&mut self, home: &AppHome, id: &str, game_dir: &Path) -> Result<Option<GameDef>> {
        // A Reloaded-II game's mods go to Reloaded-II's mods folder, not to a data folder.
        let Some(def) = self.get(id).filter(|d| !d.reloaded && d.data_dir.is_empty() && is_unreal_binaries(game_dir))
        else {
            return Ok(None);
        };
        let from_mo2 = def
            .mo2_names
            .iter()
            .find_map(|n| crate::mo2::game_plugins::find_installed(n))
            .map(|g| g.data_dir)
            .filter(|d| !d.is_empty());
        let def = GameDef { data_dir: from_mo2.unwrap_or_else(|| guess_data_dir(game_dir)), ..def.clone() };
        self.save_user_game(home, def.clone())?;
        Ok(Some(def))
    }

    /// Store several definitions in one transaction (one disk sync for a whole import).
    ///
    /// # Errors
    /// Fails on a store error; then none is stored.
    pub fn save_user_games(&mut self, home: &AppHome, games: Vec<GameDef>) -> Result<()> {
        home.store().batch(|b| games.iter().try_for_each(|g| b.put(ns::GAME, &g.id, g)))?;
        games.into_iter().for_each(|g| self.insert(g));
        Ok(())
    }
}

/// The first well-known data directory that exists, or `""` (the game root).
///
/// A game folder that is an Unreal Engine executable's (`<root>/<Project>/Binaries/Win64`,
/// as MO2 plugins of such games take it) gives the install root, `../../..`: mods hold
/// `<Project>/Content/Paks/...`, as the MO2 plugins (Kingdom Hearts III) lay them out.
pub fn guess_data_dir(game_dir: &Path) -> String {
    if let Some(dir) = DATA_DIR_GUESSES.iter().find(|d| game_dir.join(d).is_dir()) {
        return (*dir).to_owned();
    }
    if is_unreal_binaries(game_dir) { UNREAL_ROOT.to_owned() } else { String::new() }
}

/// From an Unreal Engine executable's folder to the install root.
const UNREAL_ROOT: &str = "../../..";

/// `dir` is `<Project>/Binaries/<platform>` of an Unreal Engine game (`<Project>/Content/Paks`
/// exists).
fn is_unreal_binaries(dir: &Path) -> bool {
    let Some(binaries) = dir.parent() else { return false };
    let named = binaries.file_name().is_some_and(|n| n.eq_ignore_ascii_case("Binaries"));
    named && binaries.parent().is_some_and(|project| project.join("Content/Paks").is_dir())
}

/// Subdirectories of `dir`, sorted: one level of the folder picker.
pub fn subdirs(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    // Cached key: one lowercase copy per name, not one per comparison.
    names.sort_by_cached_key(|n| n.to_lowercase());
    names
}

/// Programs below `game_dir` (relative, `/` separated), shallow ones first.
pub fn find_programs(game_dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut level = vec![String::new()];
    for _ in 0..PROGRAM_DEPTH {
        let mut next = Vec::new();
        for rel in level {
            let Ok(entries) = std::fs::read_dir(game_dir.join(&rel)) else { continue };
            for entry in entries.filter_map(|e| e.ok()) {
                let Ok(name) = entry.file_name().into_string() else { continue };
                let child = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    next.push(child);
                } else if is_program(&name) {
                    found.push(child);
                }
            }
        }
        level = next;
    }
    found
}

fn is_program(name: &str) -> bool {
    let lower = name.to_lowercase();
    // Installers and crash reporters are never what the user wants to start.
    let noise = ["unins", "installer", "crash", "redist", "vc_", "dxsetup", "setup"].iter().any(|n| lower.contains(n));
    !noise && PROGRAM_SUFFIXES.iter().any(|s| lower.ends_with(s))
}

fn title_of(binary: &str) -> String {
    let file = binary.rsplit('/').next().unwrap_or(binary);
    file.rsplit_once('.').map_or(file, |(stem, _)| stem).to_owned()
}

/// A stable id from a display name: lowercase ASCII letters and digits.
pub fn slug(name: &str) -> String {
    let id: String = name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    if id.is_empty() { "game".to_owned() } else { id }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guesses_from_install_dir_and_saves() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("game");
        std::fs::create_dir_all(game.join("Data")).unwrap();
        std::fs::create_dir_all(game.join("bin/x64")).unwrap();
        for f in ["bin/x64/My Game.exe", "unins000.exe", "InstallerMessage.exe", "readme.txt"] {
            std::fs::write(game.join(f), "").unwrap();
        }

        let def = GameDef::guess("My Game: Remastered", Some(42), &game);
        assert_eq!(def.id, "mygameremastered");
        assert_eq!(def.data_dir, "Data");
        assert_eq!(def.executables, [ExecutableDef { title: "My Game".into(), binary: "bin/x64/My Game.exe".into() }]);

        let home = AppHome::open(dir.path().join("home")).unwrap();
        let mut registry = GameRegistry::default();
        registry.save_user_game(&home, def.clone()).unwrap();
        // Registered with MO2's default Nexus name: the id.
        let expected = GameDef { nexus_domain: def.id.clone(), ..def.clone() };
        assert_eq!(GameRegistry::load(&home).unwrap().get(&def.id), Some(&expected));
        assert_eq!(subdirs(&game), ["bin", "Data"]);
    }

    #[test]
    fn plugin_games_come_between_the_built_in_and_the_users() {
        let dir = tempfile::tempdir().unwrap();
        let home = AppHome::open(dir.path().join("home")).unwrap();
        std::fs::write(home.games_file(), "[[game]]\nid = \"shared\"\nname = \"User\"\n").unwrap();
        let plugin = |id: &str, name: &str| GameDef { id: id.into(), name: name.into(), ..GameDef::default() };
        let games = vec![plugin("p", "Plugin"), plugin("shared", "Plugin"), plugin("skyrimse", "Plugin")];
        let registry = GameRegistry::load_with(&home, games).unwrap();
        assert_eq!(registry.get("p").unwrap().nexus_domain, "p");
        assert_eq!(registry.get("shared").unwrap().name, "User");
        assert_eq!(registry.get("skyrimse").unwrap().name, "Plugin");

        let edited = GameDef { saves_dir: "%GAME_PATH%/Saves".into(), ..registry.get("p").unwrap().clone() };
        let mut registry = registry;
        registry.save_user_game(&home, edited).unwrap();
        let registry = GameRegistry::load_with(&home, vec![plugin("p", "Plugin")]).unwrap();
        assert_eq!(registry.get("p").unwrap().saves_dir, "%GAME_PATH%/Saves");
        assert_eq!(registry.shipped("p").unwrap().saves_dir, "", "the plugin's, for a default button");
    }

    #[test]
    fn fills_a_missing_steam_id_once_from_the_library() {
        let dir = tempfile::tempdir().unwrap();
        let apps = dir.path().join("lib/steamapps");
        let win64 = apps.join("common/Game/Game/Binaries/Win64");
        std::fs::create_dir_all(&win64).unwrap();
        std::fs::write(apps.join("appmanifest_77.acf"), r#""AppState" { "name" "Game" "installdir" "Game" }"#).unwrap();
        let home = AppHome::open(dir.path().join("home")).unwrap();
        let mut registry = GameRegistry::default();
        registry.save_user_game(&home, GameDef { id: "g".into(), name: "G".into(), ..GameDef::default() }).unwrap();

        assert_eq!(registry.fill_steam_id(&home, "g", &win64).unwrap(), Some(77));
        assert_eq!(GameRegistry::load(&home).unwrap().get("g").unwrap().steam_ids, [77]);
        // Known now: nothing more to look up.
        assert_eq!(registry.fill_steam_id(&home, "g", &win64).unwrap(), None);
    }

    #[test]
    fn an_unreal_executable_folder_reads_mods_from_the_install_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("KINGDOM HEARTS III");
        let win64 = root.join("KINGDOM HEARTS III/Binaries/Win64");
        std::fs::create_dir_all(&win64).unwrap();
        assert_eq!(guess_data_dir(&win64), "", "no Content/Paks: not an Unreal game");
        std::fs::create_dir_all(root.join("KINGDOM HEARTS III/Content/Paks")).unwrap();
        assert_eq!(guess_data_dir(&win64), "../../..");

        // A definition guessed before this knew Unreal folders is repaired, once.
        let home = AppHome::open(dir.path().join("home")).unwrap();
        let mut registry = GameRegistry::default();
        let old = GameDef { id: "kh".into(), name: "KH".into(), mo2_names: vec!["KH".into()], ..GameDef::default() };
        registry.save_user_game(&home, old).unwrap();
        let fixed = registry.repair_data_dir(&home, "kh", &win64).unwrap().unwrap();
        assert_eq!(fixed.data_dir, "../../..");
        assert_eq!(GameRegistry::load(&home).unwrap().get("kh").unwrap().data_dir, "../../..");
        assert_eq!(registry.repair_data_dir(&home, "kh", &win64).unwrap(), None);
    }

    #[test]
    fn finds_a_game_among_mo2_plugins() {
        let dir = tempfile::tempdir().unwrap();
        let games = dir.path().join("plugins/basic_games/games");
        std::fs::create_dir_all(&games).unwrap();
        let plugin = "class G(BasicGame):\n    GameName = \"Kingdom Hearts 3\"\n    GameShortName = \"kingdomhearts3\"\n    GameDataPath = \"%GAME_PATH%/../../..\"\n";
        std::fs::write(games.join("game_kh3.py"), plugin).unwrap();
        let def = crate::mo2::game_plugins::find_in(&dir.path().join("plugins"), "kingdom hearts 3").unwrap();
        assert_eq!(def.id, "kingdomhearts3");
        assert_eq!(def.data_dir, "../../..");
    }

    #[test]
    fn remembers_steam_ids_found_elsewhere_only_when_it_has_none() {
        let dir = tempfile::tempdir().unwrap();
        let home = AppHome::open(dir.path().join("home")).unwrap();
        let mut registry = GameRegistry::default();
        let bare = GameDef { id: "g".into(), name: "G".into(), ..GameDef::default() };
        registry.save_user_game(&home, bare.clone()).unwrap();

        registry.remember_steam_ids(&home, &GameDef { steam_ids: vec![5], ..bare.clone() }).unwrap();
        registry.remember_steam_ids(&home, &GameDef { steam_ids: vec![6], ..bare }).unwrap();
        assert_eq!(GameRegistry::load(&home).unwrap().get("g").unwrap().steam_ids, [5]);
    }
}
