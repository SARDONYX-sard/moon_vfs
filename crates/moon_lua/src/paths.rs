//! `moon.path`: the variables a path may start with (`documents_dir`, `saves_dir` of
//! `game_db`, `permissions`, `run.path_redirects`), as constants, so a plugin writes `moon.path.LOCALAPPDATA .. "/MyGame"`
//! with completion instead of remembering `%LOCALAPPDATA%`.

use mlua::Lua;

/// Name and meaning of those of game paths; the value is the name between `%`. moon_core expands them
/// (`PATH_VARIABLES` there; a test of the GUI keeps both lists equal).
pub const PATHS: &[(&str, &str)] = &[
    ("GAME_PATH", "The game's folder, where it is installed."),
    ("GAME_DOCUMENTS", "The game's `documents_dir` (in `saves_dir`)."),
    ("DOCUMENTS", "The user's Documents folder."),
    ("USERPROFILE", "The user's folder (`C:/Users/<name>`)."),
    ("LOCALAPPDATA", "`AppData/Local`; most Unreal games save in `<Project>/Saved` there."),
    ("APPDATA", "`AppData/Roaming`."),
    ("STEAM", "The Steam client's folder."),
];

/// Those only `permissions` and `run.path_redirects` take: a game path is the same for every
/// profile and mod.
const RUN_PATHS: &[(&str, &str)] = &[
    ("PROFILE", "The open profile's folder (`permissions.redirect`)."),
    ("OVERWRITE", "The instance's overwrite folder (`permissions.redirect`)."),
    ("TARGET_MOD", "The mod whose context menu was opened (`permissions.read`, `permissions.write`)."),
    (
        "INSTALLED_MOD",
        "The mod just installed or updated, during `installed` (`permissions.read`, `permissions.write`).",
    ),
    ("ALL_MODS", "Every regular mod, while the plugin's `tool` runs (`permissions.read`, `permissions.write`)."),
];

/// Set the global `moon` with its `path` table.
pub(crate) fn install(lua: &Lua) -> mlua::Result<()> {
    let path = lua.create_table()?;
    for (name, _) in PATHS.iter().chain(RUN_PATHS) {
        path.raw_set(*name, format!("%{name}%"))?;
    }
    let moon = lua.create_table()?;
    moon.raw_set("path", path)?;
    lua.globals().raw_set("moon", moon)
}

/// The LuaLS lines of `moon` and `moon.Paths`.
pub(crate) fn luals() -> String {
    let mut out = String::from(
        "\n---The variables a path may start with. Name the paths a plugin uses once, above `return`:\n\
         ---`local LOGS <const> = moon.path.GAME_DOCUMENTS .. \"/SKSE/\"`.\n---@class moon.Paths\n",
    );
    for (name, doc) in PATHS.iter().chain(RUN_PATHS) {
        out.push_str(&format!("---@field {name} \"%{name}%\" {doc}\n"));
    }
    out.push_str("\n---moon_vfs's constants, in every plugin.\nmoon = {\n  ---@type moon.Paths\n  ---@diagnostic disable-next-line: missing-fields\n  path = {},\n}\n");
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn plugins_read_the_constants() {
        let lua = mlua::Lua::new();
        super::install(&lua).unwrap();
        let got: String = lua.load(r#"return moon.path.LOCALAPPDATA .. "/G""#).eval().unwrap();
        assert_eq!(got, "%LOCALAPPDATA%/G");
    }
}
