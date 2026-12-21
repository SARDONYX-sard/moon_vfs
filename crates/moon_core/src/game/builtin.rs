// SPDX-License-Identifier: GPL-3.0-or-later
//
// The Parless games written with reference to Shin Ryu Mod Manager (MIT,
// https://github.com/SRMM-Studio/ShinRyuModManager):
// - Utils/Game.cs (the supported games and their program names)
// - Utils/GamePath.cs (the program's folder and its `mods` folder)
//
// The Reloaded-II games written with reference to Reloaded-II (GPL-3.0,
// https://github.com/Reloaded-Project/Reloaded-II):
// - source/Reloaded.Mod.Loader.IO/Config/ApplicationConfig.cs (programs named by their file)
//
// The Flagrum game written with reference to Flagrum (GPL-3.0, https://github.com/Kizari/Flagrum):
// - src/Flagrum.Application/Services/ProfileService.cs (the game's `datas` folder)

//! Built-in game definitions.
//!
//! The games MO2 supports with C++ plugins (the Bethesda games); the others come from MO2's
//! basic games plugins (`moon_game_db`).
//!
//! Kept as a compact table instead of a TOML file embedded at build time: the compiler checks
//! it, and adding a row is one line. Steam app ids are public store ids; `mo2_names` are the
//! names MO2 writes as `gameName`, so imported MO2 instances map to the right game.

use super::{ExecutableDef, GameDef, PluginListFile, PluginRules};

/// `(id, name, steam app id, data dir, MO2 names, main executable)`
type Row = (&'static str, &'static str, u32, &'static str, &'static [&'static str], &'static str);

#[rustfmt::skip]
const GAMES: &[Row] = &[
    ("skyrimse",     "Skyrim Special Edition", 489_830,   "Data", &["Skyrim Special Edition"], "SkyrimSE.exe"),
    ("skyrimvr",     "Skyrim VR",              611_670,   "Data", &["Skyrim VR"],              "SkyrimVR.exe"),
    ("skyrim",       "Skyrim",                 72_850,    "Data", &["Skyrim"],                 "TESV.exe"),
    ("enderalse",    "Enderal Special Edition", 976_620,  "Data", &["Enderal Special Edition"], "SkyrimSE.exe"),
    ("oblivion",     "Oblivion",               22_330,    "Data", &["Oblivion"],               "Oblivion.exe"),
    ("morrowind",    "Morrowind",              22_320,    "Data Files", &["Morrowind"],        "Morrowind.exe"),
    ("fallout3",     "Fallout 3",              22_300,    "Data", &["Fallout 3"],              "Fallout3.exe"),
    ("falloutnv",    "Fallout New Vegas",      22_380,    "Data", &["New Vegas", "Fallout New Vegas"], "FalloutNV.exe"),
    ("fallout4",     "Fallout 4",              377_160,   "Data", &["Fallout 4"],              "Fallout4.exe"),
    ("fallout4vr",   "Fallout 4 VR",           611_660,   "Data", &["Fallout 4 VR"],           "Fallout4VR.exe"),
    ("starfield",    "Starfield",              1_716_740, "Data", &["Starfield"],              "Starfield.exe"),
];

pub(super) fn games() -> Vec<GameDef> {
    GAMES
        .iter()
        .copied()
        .map(|(id, name, app, data, mo2, exe)| GameDef {
            id: id.into(),
            name: name.into(),
            steam_ids: vec![app],
            data_dir: data.into(),
            mo2_names: mo2.iter().map(|&n| n.into()).collect(),
            executables: vec![ExecutableDef { title: name.into(), binary: exe.into() }],
            plugins: plugin_rules(id),
            documents_dir: my_games(id).map_or_else(String::new, |d| format!("%DOCUMENTS%/My Games/{d}")),
            saves_dir: saves_dir(id).into(),
            save_ext: if id.starts_with("fallout") { "fos" } else { "ess" }.into(),
            save_glob: String::new(),
            nexus_domain: nexus(id).0.into(),
            nexus_id: nexus(id).1,
            parless: false,
            reloaded: false,
            gamebanana: 0,
            curseforge: String::new(),
            flagrum: false,
            force_load: Vec::new(),
        })
        .chain(PARLESS_GAMES.iter().map(|&(id, name, app, exe, gb)| parless_game(id, name, app, exe, gb)))
        .chain(RELOADED_GAMES.iter().map(|&(id, name, app, exe, gb)| reloaded_game(id, name, app, exe, gb)))
        .chain(std::iter::once(flagrum_game()))
        .collect()
}

/// `(id, name, steam app id, program, GameBanana id)` of the Dragon Engine games Shin Ryu Mod Manager
/// supports (its `Game` enum; the program is `runtime/media/<Game>.exe`). Their mods are
/// loaded by Parless from `runtime/media/mods`; the older engine's also need PAR archives
/// repacked, which is not done here, so they are left out.
#[rustfmt::skip]
const PARLESS_GAMES: &[(&str, &str, u32, &str, u32)] = &[
    ("yakuza6",            "Yakuza 6: The Song of Life",          1_388_590, "Yakuza6.exe",            22_004),
    ("yakuzakiwami2",      "Yakuza Kiwami 2",                     927_380,   "YakuzaKiwami2.exe",      7_814),
    ("yakuzakiwami2_r",    "Yakuza Kiwami 2 (2025)",              3_717_340, "YakuzaKiwami2_R.exe",    0),
    ("yakuzalikeadragon",  "Yakuza: Like a Dragon",               1_235_140, "YakuzaLikeADragon.exe",  22_005),
    ("judgment",           "Judgment",                            2_058_180, "Judgment.exe",           0),
    ("lostjudgment",       "Lost Judgment",                       2_058_190, "LostJudgment.exe",       0),
    ("likeadragongaiden",  "Like a Dragon Gaiden",                2_375_550, "LikeADragonGaiden.exe",  0),
    ("likeadragon8",       "Like a Dragon: Infinite Wealth",      2_072_450, "LikeADragon8.exe",       22_006),
    ("likeadragonpirates", "Like a Dragon: Pirate Yakuza in Hawaii", 3_061_810, "LikeADragonPirates.exe", 22_291),
];

fn parless_game(id: &str, name: &str, app: u32, exe: &str, gamebanana: u32) -> GameDef {
    GameDef {
        id: id.into(),
        name: name.into(),
        steam_ids: vec![app],
        data_dir: format!("{}/{}", crate::parless::MODS_DIR, crate::parless::MOD_DIR),
        mo2_names: vec![name.into()],
        executables: vec![ExecutableDef {
            title: name.into(),
            binary: format!("{}/{exe}", crate::parless::PROGRAM_DIR),
        }],
        parless: true,
        gamebanana,
        ..GameDef::default()
    }
}

/// `(id, name, steam app id, program, GameBanana id)` of games modded through Reloaded-II.
/// The program is the one Reloaded-II is set up for (its file name is the program's id
/// there); GameBanana's id is 0 where it lists no Reloaded-II mods for the game.
#[rustfmt::skip]
const RELOADED_GAMES: &[(&str, &str, u32, &str, u32)] = &[
    ("finalfantasyxvi", "Final Fantasy XVI",                2_515_020, "ffxvi.exe", 18_620),
    ("persona3reload",  "Persona 3 Reload",                 2_161_700, "P3R.exe",   18_557),
    ("persona5royal",   "Persona 5 Royal",                  1_687_950, "P5R.exe",   16_951),
];

/// Final Fantasy XV Windows Edition, modded through Flagrum: its mods are built into the
/// archives Flagrum writes below `datas`.
fn flagrum_game() -> GameDef {
    let name = "Final Fantasy XV Windows Edition";
    GameDef {
        id: "finalfantasyxv".into(),
        name: name.into(),
        steam_ids: vec![637_650],
        gamebanana: 6_359,
        curseforge: "final-fantasy-xv".into(),
        data_dir: "datas".into(),
        mo2_names: vec![name.into()],
        executables: vec![ExecutableDef { title: name.into(), binary: "ffxv_s.exe".into() }],
        flagrum: true,
        ..GameDef::default()
    }
}

fn reloaded_game(id: &str, name: &str, app: u32, exe: &str, gamebanana: u32) -> GameDef {
    GameDef {
        id: id.into(),
        name: name.into(),
        steam_ids: vec![app],
        mo2_names: vec![name.into()],
        executables: vec![ExecutableDef { title: name.into(), binary: exe.into() }],
        reloaded: true,
        gamebanana,
        ..GameDef::default()
    }
}

/// The game's Nexus Mods site and id. The VR editions share their flat game's site, as in
/// MO2's game plugins.
fn nexus(id: &str) -> (&'static str, u32) {
    match id {
        "skyrimse" | "skyrimvr" => ("skyrimspecialedition", 1704),
        "skyrim" => ("skyrim", 110),
        "enderalse" => ("enderalspecialedition", 3685),
        "oblivion" => ("oblivion", 101),
        "morrowind" => ("morrowind", 100),
        "fallout3" => ("fallout3", 120),
        "falloutnv" => ("newvegas", 130),
        "fallout4" | "fallout4vr" => ("fallout4", 1151),
        "starfield" => ("starfield", 4187),
        _ => ("", 0),
    }
}

/// The folder below `Documents/My Games` of a Bethesda game.
fn my_games(id: &str) -> Option<&'static str> {
    Some(match id {
        "skyrimse" => "Skyrim Special Edition",
        "skyrimvr" => "Skyrim VR",
        "skyrim" => "Skyrim",
        "enderalse" => "Enderal Special Edition",
        "oblivion" => "Oblivion",
        "fallout3" => "Fallout3",
        "falloutnv" => "FalloutNV",
        "fallout4" => "Fallout4",
        "fallout4vr" => "Fallout4VR",
        "starfield" => "Starfield",
        _ => return None,
    })
}

/// Local save locations for Steam installs imported without a save template.
/// Explicit game definitions always take precedence.
pub(crate) fn steam_save_path(app: u32) -> Option<&'static str> {
    const LOCAL_SAVES: &[(u32, &str)] =
        &[(3_489_700, "%LOCALAPPDATA%/SB/Saved/SaveGames/7656*"), (1_627_720, "%GAME_PATH%/LiesofP/Saved/SaveGames/*")];
    LOCAL_SAVES.iter().find_map(|&(id, path)| (id == app).then_some(path))
}

/// Morrowind keeps its saves in the game folder; the others in their documents folder.
fn saves_dir(id: &str) -> &'static str {
    if id == "morrowind" { "%GAME_PATH%/Saves" } else { "%GAME_DOCUMENTS%/Saves" }
}

/// Plugin rules of the built-in games (the same data MO2's game plugins hard-code).
fn plugin_rules(id: &str) -> Option<PluginRules> {
    const SKYRIM_SE: &[&str] = &["Skyrim.esm", "Update.esm", "Dawnguard.esm", "HearthFires.esm", "Dragonborn.esm"];
    const FALLOUT4: &[&str] = &[
        "Fallout4.esm",
        "DLCRobot.esm",
        "DLCworkshop01.esm",
        "DLCCoast.esm",
        "DLCworkshop02.esm",
        "DLCworkshop03.esm",
        "DLCNukaWorld.esm",
        "DLCUltraHighResolution.esm",
    ];
    let (primary, star, light, appdata, ccc, record_len): (&[&str], bool, bool, &str, Option<&str>, u8) = match id {
        "skyrimse" => (SKYRIM_SE, true, true, "Skyrim Special Edition", Some("Skyrim.ccc"), 24),
        "skyrimvr" => (
            &["Skyrim.esm", "Update.esm", "Dawnguard.esm", "HearthFires.esm", "Dragonborn.esm", "SkyrimVR.esm"],
            true,
            false,
            "Skyrim VR",
            None,
            24,
        ),
        "enderalse" => (
            &[
                "Skyrim.esm",
                "Update.esm",
                "Dawnguard.esm",
                "HearthFires.esm",
                "Dragonborn.esm",
                "Enderal - Forgotten Stories.esm",
            ],
            true,
            true,
            "Enderal Special Edition",
            None,
            24,
        ),
        "skyrim" => (&["Skyrim.esm", "Update.esm"], false, false, "Skyrim", None, 24),
        "morrowind" => (&["Morrowind.esm"], false, false, "", None, 16),
        "oblivion" => (&["Oblivion.esm"], false, false, "Oblivion", None, 20),
        "fallout3" => (&["Fallout3.esm"], false, false, "Fallout3", None, 24),
        "falloutnv" => (&["FalloutNV.esm"], false, false, "FalloutNV", None, 24),
        "fallout4" => (FALLOUT4, true, true, "Fallout4", Some("Fallout4.ccc"), 24),
        "fallout4vr" => (&["Fallout4.esm", "Fallout4_VR.esm"], true, false, "Fallout4VR", None, 24),
        "starfield" => (
            &[
                "Starfield.esm",
                "Constellation.esm",
                "OldMars.esm",
                "BlueprintShips-Starfield.esm",
                "SFBGS003.esm",
                "SFBGS004.esm",
                "SFBGS006.esm",
                "SFBGS007.esm",
                "SFBGS008.esm",
            ],
            true,
            true,
            "Starfield",
            Some("Starfield.ccc"),
            24,
        ),
        _ => return None,
    };
    Some(PluginRules {
        primary: primary.iter().map(|&p| p.into()).collect(),
        star_format: star,
        light,
        appdata: appdata.into(),
        ccc: ccc.map(Into::into),
        record_len,
        list: if id == "morrowind" { PluginListFile::MorrowindIni } else { PluginListFile::PluginsTxt },
        file_times: matches!(id, "morrowind" | "oblivion" | "fallout3" | "falloutnv" | "skyrim"),
    })
}
