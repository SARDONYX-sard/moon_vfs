//! The classes of the plugin API: the plugin table `init.lua` returns, `ctx`, and the values
//! calls hand over.

use super::{Class, Prop};

const fn p(name: &'static str, ty: &'static str, doc: &'static str) -> Prop {
    Prop { name, ty, doc }
}

pub(super) const ALL: &[Class] = &[
    Class {
        generic: "S",
        inline: false,
        extends: "",
        name: "moon.Plugin",
        summary: "What `init.lua` returns: the plugin's description and its functions.\n\n\
                  Annotate the table (`---@type moon.Plugin<S>` above `return`) for completion inside it, \
                  `S` being a class of the plugin's settings (`ctx.settings`); a plugin without settings \
                  writes `---@type moon.Plugin`.\n\n\
                  # Example\nAbove `return`, the annotations: a class `my_tool.Settings` with \
                  `@field greeting string`, then `@type moon.Plugin<my_tool.Settings>`.\n```lua\nreturn {\n  id = \"my_tool\",\n  moon_version = \"0.5\",\n  \
                  license = \"MIT OR Apache-2.0\",\n  \
                  settings = { { id = \"greeting\", default = \"hi\" } },\n  \
                  tool = { title = \"Hello\", run = function(ctx) ctx.ui.notify(ctx.settings.greeting) end },\n}\n```",
        fields: &[
            p("id", "string?", "Unique; settings are stored under it. Default: the folder name."),
            p("name", "string?", "Shown in Settings › Plugins. Default: the id."),
            p("version", "string?", ""),
            p(
                "moon_version",
                "string",
                "The moon_vfs versions it works with, as in Cargo.toml: `0.5` is 0.5.x, `1.2` is 1.2 up to 2.0. moon_vfs follows SemVer; others do not load it.",
            ),
            p("author", "string?", ""),
            p("description", "string?", ""),
            p("license", "string?", "An SPDX expression, as in Cargo.toml: `MIT OR Apache-2.0` is suggested."),
            p("games", "string[]?", "Game ids it is for (`skyrimse`, `mhrise`); absent or empty: every game."),
            p("settings", "moon.Field[]?", "Settings the user edits in Settings › Plugins; read as `ctx.settings`."),
            p("installer", "moon.Installer?", "Installs archives the built-in installer gets wrong."),
            p("tool", "moon.Tool?", "An entry in the Tools menu."),
            p(
                "mod_action",
                "moon.ModAction?",
                "An entry in a mod row's context menu. The id must match the folder name.",
            ),
            p("on", "moon.Events?", "Functions called on events."),
            p("game_db", "moon.GameDef[]?", "Games it adds, or fixes; read while the plugin is on."),
            p(
                "permissions",
                "moon.Permissions?",
                "What it does beyond the sandbox. The user is asked once for each new scope. The id must match the folder name.",
            ),
        ],
    },
    Class {
        generic: "",
        inline: false,
        extends: "",
        name: "moon.Permissions",
        summary: "What a plugin may do, and to what. A path ending with `/` is a folder and all below it; any other is that path alone.",
        fields: &[
            p(
                "read",
                "(\"%TARGET_MOD%\"|\"%INSTALLED_MOD%\"|\"%ALL_MODS%\")[]?",
                "List files. `moon.path.TARGET_MOD`: the mod of a `mod_action`; `INSTALLED_MOD`: that of `installed`; `ALL_MODS`: every mod, in a `tool`.",
            ),
            p(
                "write",
                "(\"%TARGET_MOD%\"|\"%INSTALLED_MOD%\"|\"%ALL_MODS%\")[]?",
                "Move and edit files, of the same mods as in `read`.",
            ),
            p(
                "redirect",
                "string[]?",
                "Both sides of `run.path_redirects`, below `moon.path` `DOCUMENTS`, `GAME_DOCUMENTS`, `GAME_PATH`, `PROFILE` or `OVERWRITE`.",
            ),
            p("launch", "(\"args\"|\"env\"|\"cwd\")[]?", "What `before_run` changes of the run."),
            p("load", "string[]?", "Libraries `force_load` of `game_db` names, as written there."),
        ],
    },
    Class {
        generic: "",
        inline: false,
        extends: "",
        name: "moon.Field",
        summary: "A setting, or a field of `ctx.ui.ask`.",
        fields: &[
            p("id", "string", "The key in `ctx.settings` or in the answer."),
            p("kind", "(\"text\"|\"bool\"|\"number\"|\"choice\")?", "Default: `text`."),
            p("label", "string?", "Default: the id."),
            p("default", "(string|boolean|number)?", "Default: empty, false, 0 (or `min`), the first choice."),
            p("min", "number?", "`number` only."),
            p("max", "number?", "`number` only."),
            p("choices", "string[]?", "`choice` only."),
        ],
    },
    Class {
        generic: "",
        inline: true,
        extends: "",
        name: "moon.Installer",
        summary: "An installer: asked before the built-in ones, highest priority first. With a FOMOD installer in the archive only priorities above 100 are asked.\n\
                  An installer that raises an error is skipped.",
        fields: &[
            p("priority", "integer?", "Higher is asked first. Default: 50; the built-in FOMOD installer is 100."),
            p(
                "supported",
                "(fun(tree: moon.Tree, ctx: moon.Ctx<S>): boolean)?",
                "Whether it takes the archive. Absent: every archive.",
            ),
            p(
                "install",
                "fun(tree: moon.Tree, ctx: moon.Ctx<S>): moon.Tree?",
                "Rearrange the tree and return it; `nil` cancels the install.",
            ),
        ],
    },
    Class {
        generic: "",
        inline: true,
        extends: "",
        name: "moon.Tool",
        summary: "An entry in the Tools menu.",
        fields: &[
            p("title", "string?", "The menu entry. Default: the plugin id."),
            p("run", "fun(ctx: moon.Ctx<S>)", "Called when the entry is clicked."),
        ],
    },
    Class {
        generic: "",
        inline: true,
        extends: "",
        name: "moon.ModAction",
        summary: "An action for the regular mod whose context menu was opened.",
        fields: &[
            p("title", "string?", "Menu label. Default: the plugin id."),
            p("run", "fun(ctx: moon.Ctx<S>, target: moon.ModTarget)", "Called after clicking the menu entry."),
        ],
    },
    Class {
        generic: "",
        inline: false,
        extends: "",
        name: "moon.ModTarget",
        summary: "A snapshot of the regular mod clicked by the user.",
        fields: &[
            p("name", "string", "The mod name."),
            p("files", "string[]?", "Scanned relative file paths with `/` separators. Requires `permissions.read`."),
        ],
    },
    Class {
        generic: "",
        inline: false,
        extends: "",
        name: "moon.ModFileAccess",
        summary: "File edits on the mods the call reaches (see `moon.Permissions`).",
        fields: &[],
    },
    Class {
        generic: "",
        inline: false,
        extends: "",
        name: "moon.FileEdit",
        summary: "One mod-relative file move or bounded UTF-8 edit.",
        fields: &[
            p("mod", "string?", "The mod's name. Needed in a `tool`; elsewhere there is only one."),
            p("from", "string", "An existing path from the mod's file list."),
            p("to", "string?", "Destination. Defaults to `from`."),
            p("replace", "{ from: string, to: string }[]?", "Ordered literal text replacements."),
        ],
    },
    Class {
        generic: "",
        inline: true,
        extends: "",
        name: "moon.Events",
        summary: "Functions called on events, for the plugins of the open game.",
        fields: &[
            p("instance_opened", "(fun(ctx: moon.Ctx<S>))?", "An instance was opened."),
            p("profile_changed", "(fun(ctx: moon.Ctx<S>, old: string, new: string))?", "Another profile was opened."),
            p(
                "installed",
                "(fun(ctx: moon.Ctx<S>, name: string))?",
                "A mod was installed, installed again or updated.",
            ),
            p(
                "mod_toggled",
                "(fun(ctx: moon.Ctx<S>, names: string[], enabled: boolean))?",
                "Mods were checked or unchecked.",
            ),
            p(
                "before_run",
                "(fun(ctx: moon.Ctx<S>, run: moon.Run): boolean?)?",
                "A program is about to start: change `run`; return `false` to cancel.",
            ),
            p("after_run", "(fun(ctx: moon.Ctx<S>, run: moon.Run, exit_code: integer?))?", "A program ended."),
            p(
                "started",
                "(fun(ctx: moon.Ctx<S>, run: moon.Run, pid: integer))?",
                "Reports each launched program and its PID, including hooked child processes.",
            ),
        ],
    },
    Class {
        generic: "S",
        inline: false,
        extends: "",
        name: "moon.Ctx",
        summary: "What a call sees of moon_vfs, and what it may ask for. Valid for that call only.",
        fields: &[
            p("game", "moon.Game", ""),
            p("instance", "moon.Instance", ""),
            p("profile", "moon.Profile", ""),
            p("mods", "moon.Mods", "The mods of the open profile."),
            p("settings", "S", "The plugin's settings, by id: `S` of `moon.Plugin<S>`, a class the plugin declares."),
            p("log", "moon.Log", "Lines for the log window."),
            p("ui", "moon.Ui", "Messages and dialogs."),
            p(
                "unsafe",
                "moon.Unsafe?",
                "What the sandbox cannot offer: only with the permission the plugin asked for.",
            ),
        ],
    },
    Class {
        generic: "",
        inline: false,
        extends: "",
        name: "moon.Game",
        summary: "The game of the open instance.",
        fields: &[
            p("id", "string", "`skyrimse`, `mhrise`, …"),
            p("name", "string", ""),
            p("dir", "string", "The game folder."),
            p("data_dir", "string", "Where mods go (`Data` of Bethesda games; else the game folder)."),
            p("documents_dir", "string", "Its folder in Documents (INIs); may be empty."),
            p("saves_dir", "string", "May be empty."),
        ],
    },
    Class {
        generic: "",
        inline: false,
        extends: "",
        name: "moon.Instance",
        summary: "The open instance.",
        fields: &[
            p("name", "string", ""),
            p("dir", "string", ""),
            p("mods_dir", "string", ""),
            p("downloads_dir", "string", ""),
            p("overwrite_dir", "string", ""),
        ],
    },
    Class {
        generic: "",
        inline: false,
        extends: "",
        name: "moon.Profile",
        summary: "The open profile.",
        fields: &[
            p("name", "string", ""),
            p("dir", "string", ""),
            p("local_inis", "boolean", "The profile has its own INI files."),
            p("local_saves", "boolean", "The profile has its own saves."),
        ],
    },
    Class {
        generic: "",
        inline: false,
        extends: "",
        name: "moon.Mod",
        summary: "A mod of the open profile.",
        fields: &[
            p("name", "string", "Folder name of the mod."),
            p("enabled", "boolean", "Checked in the open profile."),
            p("priority", "integer", "0 is the lowest; higher wins a file conflict."),
            p("version", "string", ""),
            p("nexus_id", "integer?", ""),
            p("kind", "\"regular\"|\"separator\"|\"foreign\"", ""),
        ],
    },
    Class {
        generic: "",
        inline: false,
        extends: "",
        name: "moon.ModFile",
        summary: "A file of a mod.",
        fields: &[p("mod", "string", "The mod's name."), p("path", "string", "Relative to the mod, with `/`.")],
    },
    Class {
        generic: "",
        inline: false,
        extends: "",
        name: "moon.Mods",
        summary: "The mods of the open profile.",
        fields: &[],
    },
    Class {
        generic: "",
        inline: false,
        extends: "",
        name: "moon.Log",
        summary: "Lines for the log window, prefixed with the plugin id.",
        fields: &[],
    },
    Class { generic: "", inline: false, extends: "", name: "moon.Ui", summary: "Messages and dialogs.", fields: &[] },
    Class {
        generic: "",
        inline: false,
        extends: "",
        name: "moon.Unsafe",
        summary: "Modules of the permissions the plugin has (`permissions` of the plugin table).",
        fields: &[p("mod_files", "moon.ModFileAccess?", "With `permissions.write` for the mods of the call.")],
    },
    Class {
        generic: "",
        inline: false,
        extends: "",
        name: "moon.Run",
        summary: "A program about to start, or that ended.",
        fields: &[
            p("program", "string", "Read only: what the user chose to run."),
            p("args", "string[]", "Changing it needs `permissions.launch`: `args`."),
            p(
                "env",
                "table<string, string>",
                "Variables added to the environment. Changing it needs `permissions.launch`: `env`.",
            ),
            p("cwd", "string", "Empty: the program's folder. Changing it needs `permissions.launch`: `cwd`."),
            p(
                "path_redirects",
                "table<string, string>",
                "Map the file or folder opened by the program to the one that backs it (usvfs). Both need `permissions.redirect`. End both paths with / to redirect a folder.",
            ),
        ],
    },
    Class {
        generic: "",
        inline: false,
        extends: "",
        name: "moon.Tree",
        summary: "An archive's files as paths (`/` between folders; letter case ignored). Moving them \
                  changes where they are installed; nothing on disk changes while the plugin runs.",
        fields: &[],
    },
    Class {
        generic: "",
        inline: false,
        extends: "",
        name: "moon.Entry",
        summary: "A file or a folder of a [moon.Tree].",
        fields: &[],
    },
    Class {
        generic: "",
        inline: false,
        extends: "",
        name: "moon.Test",
        summary: "`require(\"moon.test\")` in a plugin's `tests/*.lua`; run them with \
                  `moon_vfs --test-plugin <plugin folder>`. `require(\"init\")` gives the plugin's table.",
        fields: &[],
    },
    Class {
        generic: "",
        inline: false,
        extends: "moon.Ctx",
        name: "moon.TestCtx",
        summary: "A `ctx` of `t.ctx`: nothing it asks for is done, it is listed in `calls`.",
        fields: &[p(
            "calls",
            "(string|boolean|integer|string[]|moon.FileEdit[])[][]",
            "What the plugin asked for, in order: `{ \"notify\", text }`, `{ \"log\", level, text }`, \
             `{ \"set_enabled\", names, on }`, `{ \"ask\", title }`, `{ \"edit\", plan, success }`.",
        )],
    },
    Class {
        generic: "",
        inline: false,
        extends: "",
        name: "moon.TestSpec",
        summary: "The made-up instance of `t.ctx`; everything is optional.",
        fields: &[
            p("game", "table<string, string>?", "Fields of `ctx.game`; `id` defaults to the plugin's first game."),
            p("instance", "table<string, string>?", "Fields of `ctx.instance`."),
            p("profile", "table<string, string>?", "Fields of `ctx.profile`."),
            p(
                "mods",
                "(string|{ name: string, enabled: boolean?, version: string?, nexus_id: integer?, files: string[]? })[]?",
                "Lowest priority first; a name is an enabled mod.",
            ),
            p("settings", "table<string, string|boolean|number>?", "Over the defaults of the plugin's settings."),
            p(
                "answers",
                "(table<string, string|boolean|number>|boolean|integer)[]?",
                "The dialogs' answers in order: a form's values, `true` for OK, a choice's index; `false` cancels.",
            ),
            p("game_files", "string[]?", "What `ctx.game.glob` sees in the data folder."),
            p("file_versions", "table<string, string>?", "What `ctx.mods.file_version` answers, by path."),
            p(
                "installed",
                "string?",
                "The mod whose files an `installed` event reaches. Default: a tool, which reaches all.",
            ),
            p("lang", "string?", "The UI language for `ctx.tr` and `@key` labels. Default: `en`."),
            p("permissions", "moon.Permissions?", "Permissions the test grants (the plugin must ask for them too)."),
        ],
    },
];
