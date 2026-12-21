//! Supported games.
//!
//! A game definition is data, not code: adding a game must not need a new release. Sources,
//! each replacing a game with the same id from the ones before:
//!
//! 1. `moon_game_db`: generated from MO2's basic games plugins (see `mo2::game_plugins` and
//!    `examples/mo2_games.rs`), compiled into static tables (nothing parsed at run time);
//! 2. the hand-written table in `builtin` (MO2's C++ game plugins: the Bethesda games);
//! 3. games Lua plugins add (`game_db` in their `init.lua`), given to [`GameRegistry::load_with`];
//! 4. `<home>/games.toml`, hand-written, to share;
//! 5. games made or imported in the GUI (the home's store).
//!
//! Later sources win: what the user wrote by hand or in the GUI beats a plugin.
//!
//! One file (not a file per game) and the compiled-in tables keep startup to one small read.
//!
//! ```toml
//! [[game]]
//! id = "mygame"
//! name = "My Game"
//! steam_ids = [123456]
//! data_dir = "Data"          # "" = the game's root; may start with %DOCUMENTS%
//! mo2_names = ["My Game"]    # MO2's `gameName`, used when importing MO2 instances
//! nexus_domain = "mygame"    # nexusmods.com/<domain>/mods/...
//! nexus_id = 1234
//! executables = [{ title = "My Game", binary = "MyGame.exe" }]
//! saves_dir = "%LOCALAPPDATA%/MyGame/Saved/SaveGames/*"   # `*` `?`: the folder written last
//! # DLLs the game imports before the VFS is hooked, loaded from their (virtual) place:
//! force_load = [{ process = "*-Win64-Shipping.exe", libraries = ["MyGame/Binaries/Win64/dinput8.dll"] }]
//! ```

pub mod author;
mod builtin;
pub(crate) use builtin::steam_save_path;

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Result, read_toml};

/// A program a game ships with, relative to the game directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutableDef {
    pub title: String,
    pub binary: String,
}

/// Libraries loaded into a program as soon as the VFS hooks it (MO2's "force load
/// libraries"): proxy DLLs the game imports, which the Windows loader reads before any hook
/// could show them. Proxies in the import table are found without this; it is for the rest.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForceLoad {
    /// File name of the program (`*` and `?` match: `*-Win64-Shipping.exe`).
    pub process: String,
    /// Libraries relative to the game folder (a mod's file is fine: it is read through the
    /// VFS), or absolute paths.
    #[serde(default)]
    pub libraries: Vec<String>,
}

/// Everything the manager needs to know about a game.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameDef {
    /// Short stable id stored in instance files (`skyrimse`).
    pub id: String,
    /// Display name.
    pub name: String,
    /// Steam app ids (editions sold separately have their own); used to find the game.
    #[serde(default, alias = "steam_app_id", deserialize_with = "one_or_many")]
    pub steam_ids: Vec<u32>,
    /// Directory below the game root that mods are overlaid onto; empty = the root itself.
    #[serde(default)]
    pub data_dir: String,
    /// MO2's names for the game (`gameName` in `ModOrganizer.ini`).
    #[serde(default)]
    pub mo2_names: Vec<String>,
    /// The game's site name on Nexus Mods (`skyrimspecialedition` in
    /// `nexusmods.com/skyrimspecialedition/mods/1`); empty: unknown. API calls and `nxm://`
    /// links name games by it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub nexus_domain: String,
    /// The game's numeric id on Nexus Mods; 0: unknown.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub nexus_id: u32,
    #[serde(default)]
    pub executables: Vec<ExecutableDef>,
    /// How the game loads plugins (Bethesda games); `None`: no plugins tab.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugins: Option<PluginRules>,
    /// The game's folder of INIs and saves (MO2's `GameDocumentsDirectory`), a path template:
    /// `%DOCUMENTS%`, `%USERPROFILE%`, `%GAME_PATH%`. Empty: none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub documents_dir: String,
    /// Where saves are (`GameSavesDirectory`); may also use `%GAME_DOCUMENTS%`. Empty: none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub saves_dir: String,
    /// File extension of a save, without the dot (`ess`). Empty: any file.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub save_ext: String,
    /// Optional file name glob (including extension). Takes precedence over `save_ext`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub save_glob: String,
    /// The game reads mods through Parless, Shin Ryu Mod Manager's loader (the Yakuza / Like a
    /// Dragon games): `data_dir` is one mod folder below the program's `mods` folder, and the
    /// `YakuzaParless.mlo` Parless reads is written for each run (see `parless`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub parless: bool,
    /// The game's mods are loaded by Reloaded-II (Persona 3 Reload, Persona 5 Royal, Final
    /// Fantasy XVI): the VFS shows each mod in a folder of its own in Reloaded-II's mods
    /// folder, and the program's `AppConfig.json` and the loader's injection are done for
    /// each run (see `session::reloaded`); `data_dir` is not used.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reloaded: bool,
    /// The game's id on GameBanana, where its mods are listed (0: not known); for a Reloaded-II
    /// game, used when Reloaded-II's own config of the program does not name one.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gamebanana: u32,
    /// The game's slug on CurseForge (`www.curseforge.com/<slug>`), where its mods are listed;
    /// empty: none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub curseforge: String,
    /// The game's mods are Flagrum mods (Final Fantasy XV): each mod's folder holds a Flagrum
    /// project, built for each run into the archives Flagrum would write into `data_dir`;
    /// the VFS shows that build there (see `session::flagrum`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flagrum: bool,
    /// Libraries to load into the game's programs once hooked; see [`ForceLoad`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub force_load: Vec<ForceLoad>,
}

/// The plugin rules of a Bethesda game.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginRules {
    /// Loaded first, always; not written to `plugins.txt`.
    #[serde(default)]
    pub primary: Vec<String>,
    /// `plugins.txt` lists every plugin with `*` for enabled (Skyrim SE and later); otherwise
    /// only enabled plugins, with the order in `loadorder.txt`.
    #[serde(default)]
    pub star_format: bool,
    /// Light plugins (ESL) share load slot FE.
    #[serde(default)]
    pub light: bool,
    /// Directory below `%LOCALAPPDATA%` where the game reads `plugins.txt`.
    pub appdata: String,
    /// Creation Club list (`Skyrim.ccc`) in the game directory: its plugins load after the
    /// primaries when present.
    #[serde(default)]
    pub ccc: Option<String>,
    /// Size of a record header: 16 for Morrowind, 20 for Oblivion, 24 for later games.
    #[serde(default = "default_record_len")]
    pub record_len: u8,
    /// Where the game reads which plugins to load.
    #[serde(default)]
    pub list: PluginListFile,
    /// The game loads plugins in the order of their file times (Morrowind to Skyrim LE):
    /// those are set in load order before a launch, as MO2 does.
    #[serde(default)]
    pub file_times: bool,
}

/// The file a game reads its enabled plugins from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginListFile {
    /// `plugins.txt` (and `loadorder.txt`) in `%LOCALAPPDATA%/<appdata>`.
    #[default]
    PluginsTxt,
    /// The `[Game Files]` section of `Morrowind.ini` in the game folder.
    MorrowindIni,
}

const fn is_zero(n: &u32) -> bool {
    *n == 0
}

const fn default_record_len() -> u8 {
    24
}

/// The content of a games TOML file.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct GameFile {
    #[serde(default)]
    pub game: Vec<GameDef>,
}

/// Accept `steam_app_id = 1` (one id, older files) as well as `steam_ids = [1, 2]`.
fn one_or_many<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Vec<u32>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        One(u32),
        Many(Vec<u32>),
    }
    Ok(match OneOrMany::deserialize(d)? {
        OneOrMany::One(id) => vec![id],
        OneOrMany::Many(ids) => ids,
    })
}

/// The Nexus site name, as MO2's basic games take it: `GameNexusName`, else the short name
/// (our id), which is what Nexus uses for most games (`monsterhunterwilds`).
fn nexus_or_id(domain: &str, id: &str) -> String {
    if domain.is_empty() { id.to_ascii_lowercase() } else { domain.to_owned() }
}

impl From<&moon_game_db::Game> for GameDef {
    fn from(g: &moon_game_db::Game) -> Self {
        let owned = |list: &[&str]| list.iter().map(|&s| s.to_owned()).collect();
        Self {
            id: g.id.into(),
            name: g.name.into(),
            steam_ids: g.steam_ids.to_vec(),
            data_dir: g.data_dir.into(),
            mo2_names: owned(g.mo2_names),
            nexus_domain: nexus_or_id(g.nexus_domain, g.id),
            nexus_id: g.nexus_id,
            executables: g
                .executables
                .iter()
                .map(|e| ExecutableDef { title: e.title.into(), binary: e.binary.into() })
                .collect(),
            plugins: None,
            documents_dir: g.documents_dir.into(),
            saves_dir: g.saves_dir.into(),
            save_ext: g.save_ext.into(),
            save_glob: String::new(),
            parless: false,
            reloaded: false,
            gamebanana: 0,
            curseforge: String::new(),
            flagrum: false,
            force_load: Vec::new(),
        }
    }
}

impl GameDef {
    /// The game's own program in `game_dir`: the executable named like the game
    /// (`MonsterHunterWilds.exe` for "Monster Hunter Wilds"), else the first. A guessed
    /// definition may list an installer or a tool first.
    pub fn program(&self, game_dir: &Path) -> Option<std::path::PathBuf> {
        let named = self.executables.iter().find(|e| named_like(&e.binary, &self.name));
        named.or(self.executables.first()).map(|e| game_dir.join(&e.binary))
    }
}

/// Letters and digits only, lowercase: "Monster Hunter: Wilds" and `MonsterHunterWilds`
/// compare equal.
fn squash(s: &str) -> String {
    s.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase()
}

/// Whether the program at `binary` (a relative path) is named like the game `name`.
pub fn named_like(binary: &str, name: &str) -> bool {
    let file = binary.rsplit(['/', '\\']).next().unwrap_or(binary);
    let stem = squash(file.rsplit_once('.').map_or(file, |(stem, _)| stem));
    let game = squash(name);
    !stem.is_empty() && !game.is_empty() && (game.contains(&stem) || stem.contains(&game))
}

/// All known games: built-in ones, then user files (a user definition with a built-in id
/// replaces it, so a wrong built-in can be fixed without waiting for a release).
#[derive(Debug, Clone)]
pub struct GameRegistry {
    games: Vec<GameDef>,
    /// The games before the ones edited in a front end (stored): what "default" puts back.
    /// Empty when not loaded from a home.
    shipped: Vec<GameDef>,
}

impl Default for GameRegistry {
    fn default() -> Self {
        let mut registry = Self { games: moon_game_db::GAMES.iter().map(GameDef::from).collect(), shipped: Vec::new() };
        builtin::games().into_iter().for_each(|g| registry.insert(g));
        registry
    }
}

impl GameRegistry {
    /// Built-in games, then the hand-written `<home>/games.toml`, then the games made in a
    /// front end (stored), each replacing an earlier one with the same id.
    ///
    /// # Errors
    /// Fails on an unreadable or invalid file: a silently ignored typo would make a game
    /// "disappear" with no hint why.
    pub fn load(home: &crate::AppHome) -> Result<Self> {
        Self::load_with(home, Vec::new())
    }

    /// [`Self::load`] with the games plugins add, between the built-in ones and the user's.
    ///
    /// # Errors
    /// See [`Self::load`].
    pub fn load_with(home: &crate::AppHome, plugin_games: Vec<GameDef>) -> Result<Self> {
        let mut registry = Self::default();
        plugin_games.into_iter().for_each(|g| registry.insert(g));
        registry.add_file(&home.games_file())?;
        registry.shipped = registry.games.clone();
        let store = home.store();
        for id in store.keys(crate::home::ns::GAME)? {
            if let Some(game) = store.get(crate::home::ns::GAME, &id)? {
                registry.insert(game);
            }
        }
        Ok(registry)
    }

    /// Built-in games plus the games of a TOML file (a missing file is fine).
    ///
    /// # Errors
    /// See [`Self::load`].
    pub fn from_file(file: &Path) -> Result<Self> {
        let mut registry = Self::default();
        registry.add_file(file)?;
        Ok(registry)
    }

    /// Add the games of a TOML file (a missing file is fine).
    fn add_file(&mut self, file: &Path) -> Result<()> {
        if file.is_file() {
            let parsed: GameFile = read_toml(file)?;
            parsed.game.into_iter().for_each(|g| self.insert(g));
        }
        Ok(())
    }

    /// Add a game, replacing one with the same id.
    pub fn insert(&mut self, mut game: GameDef) {
        if game.nexus_domain.is_empty() {
            game.nexus_domain = nexus_or_id("", &game.id);
        }
        match self.games.iter_mut().find(|g| g.id == game.id) {
            Some(slot) => *slot = game,
            None => self.games.push(game),
        }
    }

    pub fn all(&self) -> &[GameDef] {
        &self.games
    }

    pub fn get(&self, id: &str) -> Option<&GameDef> {
        self.games.iter().find(|g| g.id.eq_ignore_ascii_case(id))
    }

    /// Game `id` as the game database gives it (built in, plugins, `<home>/games.toml`),
    /// without the user's edits in a front end; `None` for a game made there.
    pub fn shipped(&self, id: &str) -> Option<&GameDef> {
        self.shipped.iter().find(|g| g.id.eq_ignore_ascii_case(id))
    }

    /// The game MO2 calls `mo2_name`.
    pub fn by_mo2_name(&self, mo2_name: &str) -> Option<&GameDef> {
        self.games.iter().find(|g| g.mo2_names.iter().any(|n| n.eq_ignore_ascii_case(mo2_name)))
    }

    /// Games installed through Steam, with their install directories.
    pub fn detect_steam(&self, steam: &moon_steam::Steam) -> Vec<(&GameDef, moon_steam::AppInstall)> {
        self.games.iter().filter_map(|g| Some((g, g.steam_ids.iter().find_map(|&id| steam.find_app(id))?))).collect()
    }

    /// The game a Steam app belongs to.
    pub fn by_steam_id(&self, app_id: u32) -> Option<&GameDef> {
        self.games.iter().find(|g| g.steam_ids.contains(&app_id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_is_the_one_named_like_the_game() {
        let exe = |binary: &str| ExecutableDef { title: String::new(), binary: binary.into() };
        let game = GameDef {
            name: "Monster Hunter: Wilds".into(),
            executables: vec![exe("InstallerMessage.exe"), exe("MonsterHunterWilds.exe")],
            ..GameDef::default()
        };
        assert_eq!(game.program(Path::new("g")), Some(Path::new("g").join("MonsterHunterWilds.exe")));
        let tool_only = GameDef { executables: vec![exe("Tool.exe")], ..game };
        assert_eq!(tool_only.program(Path::new("g")), Some(Path::new("g").join("Tool.exe")));
    }

    #[test]
    fn generated_games_and_the_hand_table() {
        assert!(moon_game_db::GAMES.len() > 50);
        let reg = GameRegistry::default();
        assert_eq!(reg.by_steam_id(413_150).unwrap().data_dir, "mods"); // Stardew Valley
        assert_eq!(reg.get("skyrimse").unwrap().data_dir, "Data"); // the hand table wins
    }

    #[test]
    fn user_file_overrides_builtin() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("games.toml");
        std::fs::write(
            &file,
            "[[game]]\nid = \"skyrimse\"\nname = \"Custom\"\nsteam_app_id = 1\n\n[[game]]\nid = \"new\"\nname = \"New\"\n",
        )
        .unwrap();
        let reg = GameRegistry::from_file(&file).unwrap();
        assert_eq!(reg.get("skyrimse").unwrap().steam_ids, [1]);
        assert_eq!(reg.get("skyrimse").unwrap().name, "Custom");
        assert!(reg.get("new").is_some());
        assert_eq!(reg.by_mo2_name("Fallout 4").unwrap().id, "fallout4");
    }

    #[test]
    fn a_hand_written_game_names_its_saves_and_force_loads() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("games.toml");
        std::fs::write(
            &file,
            r#"[[game]]
id = "g"
name = "G"
saves_dir = "%GAME_PATH%/Saved/*"
force_load = [{ process = "*-Win64-Shipping.exe", libraries = ["G/Binaries/Win64/dinput8.dll"] }]
"#,
        )
        .unwrap();
        let game = GameRegistry::from_file(&file).unwrap().get("g").unwrap().clone();
        assert_eq!(game.force_load[0].process, "*-Win64-Shipping.exe");
        assert_eq!(game.force_load[0].libraries, ["G/Binaries/Win64/dinput8.dll"]);
        // The pattern picks the folder on disk.
        let saves = dir.path().join("Saved/76561198000000000");
        std::fs::create_dir_all(&saves).unwrap();
        assert_eq!(game.saves_dir_in(dir.path()), Some(saves));
    }
}
