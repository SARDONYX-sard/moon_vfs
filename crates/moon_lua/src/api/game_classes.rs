//! The classes of `game_db`: a game definition as a plugin declares it, the fields of
//! moon_core's `GameDef` (the TOML game format) under the same names.

use super::{Class, Prop};

const fn p(name: &'static str, ty: &'static str, doc: &'static str) -> Prop {
    Prop { name, ty, doc }
}

const fn class(name: &'static str, summary: &'static str, fields: &'static [Prop]) -> Class {
    Class { generic: "", inline: false, extends: "", name, summary, fields }
}

pub(super) const ALL: &[Class] = &[
    class(
        "moon.GameDef",
        "A game the plugin adds (`game_db`). The user's own definitions (`games.toml`, the game \
         editor) replace a plugin's game with the same id; a plugin's replaces a built-in one.\n\n\
         `documents_dir` and `saves_dir` start with a `moon.path` constant (`%LOCALAPPDATA%`, ...); \
         in `saves_dir`, `*` and `?` match the folder written last.\n\n\
         # Example\n```lua\ngame_db = {\n  {\n    id = \"mygame\",\n    name = \"My Game\",\n    \
         steam_ids = { 123456 },\n    data_dir = \"MyGame/Content/Paks/~mods\",\n    \
         executables = { { title = \"My Game\", binary = \"MyGame.exe\" } },\n    \
         saves_dir = moon.path.LOCALAPPDATA .. \"/MyGame/Saved/SaveGames/*\",\n  },\n},\n```",
        &[
            p("id", "string", "Short, stable: instances store it (`skyrimse`)."),
            p("name", "string", "Display name."),
            p("steam_ids", "integer[]?", "Steam app ids, to find the game in Steam libraries."),
            p("data_dir", "string?", "Where mods go, below the game folder. Default: the game folder."),
            p("mo2_names", "string[]?", "MO2's `gameName`, to import MO2 instances."),
            p("nexus_domain", "string?", "`nexusmods.com/<domain>/mods`. Default: the id."),
            p("nexus_id", "integer?", "The game's numeric id on Nexus Mods."),
            p("executables", "moon.Executable[]?", "Programs to run; the one named like the game is the game."),
            p(
                "documents_dir",
                "string?",
                "The game's folder of INIs and saves: `moon.path.DOCUMENTS .. \"/My Games/MyGame\"`.",
            ),
            p(
                "saves_dir",
                "string?",
                "Where saves are: `moon.path.GAME_DOCUMENTS .. \"/Saves\"`; `*` `?` match the folder written last.",
            ),
            p("save_ext", "string?", "File extension of a save, without the dot. Default: any file."),
            p("save_glob", "string?", "File name glob including the extension. Overrides save_ext when set."),
            p(
                "force_load",
                "moon.ForceLoad[]?",
                "Libraries loaded into a program as soon as the VFS hooks it. Needs `permissions.load`.",
            ),
            p("plugins", "table?", "How a Bethesda game loads plugins: `plugins` of the TOML game format."),
            p("parless", "boolean?", "Mods are read through Parless (the Yakuza / Like a Dragon games)."),
        ],
    ),
    class(
        "moon.Executable",
        "A program of the game.",
        &[
            p("title", "string", "Shown in the run menu."),
            p("binary", "string", "Relative to the game folder (`bin/x64/MyGame.exe`)."),
        ],
    ),
    class(
        "moon.ForceLoad",
        "Libraries a program imports before the VFS can show them (proxy DLLs not in its import table).",
        &[
            p("process", "string", "The program's file name; `*` and `?` match (`*-Win64-Shipping.exe`)."),
            p("libraries", "string[]", "Relative to the game folder (a mod's file is fine), or absolute."),
        ],
    ),
];
