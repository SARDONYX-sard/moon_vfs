//! The prose of the plugin API's functions: summary, sections and argument names. Types are
//! not written here (they come from the bindings, see [`super::bind`]) except the shape of a
//! bare table or value. Tests check that every binding has an entry, that every entry has a
//! binding, and that every example parses.

use super::{Func, Prop};

/// An argument or return value whose type the binding gives.
const fn a(name: &'static str, doc: &'static str) -> Prop {
    Prop { name, ty: "", doc }
}

/// An argument or return value the binding takes or gives as a bare table or any value:
/// `ty` says what shape.
const fn shaped(name: &'static str, ty: &'static str, doc: &'static str) -> Prop {
    Prop { name, ty, doc }
}

const GAME: Func = Func { class: "moon.Game", ..Func::EMPTY };
const MODS: Func = Func { class: "moon.Mods", ..Func::EMPTY };
const LOG: Func = Func {
    class: "moon.Log",
    params: &[
        a("text", ""),
        shaped(
            "options",
            "{ spinner: boolean? }?",
            "`spinner`: show the line at once, here and in the status bar, with a spinner until the next such \
             line or the end of the call.",
        ),
    ],
    ..Func::EMPTY
};
const UI: Func = Func { class: "moon.Ui", ..Func::EMPTY };
const TREE: Func = Func { class: "moon.Tree", ..Func::EMPTY };
const ENTRY: Func = Func { class: "moon.Entry", ..Func::EMPTY };
const TEST: Func = Func { class: "moon.Test", ..Func::EMPTY };
const PATH_ERROR: &str = "When a path leaves the mod (`..`, a drive, an absolute path).";

pub(super) const ALL: &[Func] = &[
    Func {
        class: "moon.ModFileAccess",
        name: "edit",
        summary: "Request a batch of file edits on the mods the call reaches: once per call.",
        note: "The host validates and applies the batch after the callback returns successfully, once no job or \
               game runs. A mod with an invalid edit is left as it was.",
        example: "ctx.unsafe.mod_files.edit({ { from = 'old.txt', to = 'new.txt' } }, 'Renamed old.txt')",
        params: &[
            shaped("plan", "moon.FileEdit[]", "Moves and optional UTF-8 substitutions."),
            a("success", "Log text after a successful edit."),
        ],
        ..Func::EMPTY
    },
    Func {
        class: "moon.Ctx",
        name: "tr",
        summary: "The text of `key` in the UI language, from the plugin's `locales/<lang>.json`; else English, \
                  else the key. `{name}` in it is replaced by `args.name`.",
        note: "Labels of the manifest, the settings and the dialogs that start with `@` are keys too: \
               `label = \"@settings.prefix\"`.",
        example: "ctx.ui.notify(ctx.tr(\"renamed\", { count = 3 })) -- \"{count} mods renamed\"",
        params: &[
            a("key", "Nested objects of the JSON are joined with `.`."),
            shaped("args", "table<string, string|number>?", ""),
        ],
        ..Func::EMPTY
    },
    Func {
        name: "case",
        summary: "A test: `f` runs with the time budget; an error in it fails the test.",
        example: "t.case(\"adds the arguments\", function() t.ok(true) end)",
        params: &[a("name", ""), shaped("f", "fun()", "")],
        ..TEST
    },
    Func {
        name: "eq",
        summary: "Fail unless `actual` equals `expected`; tables are compared by content, deeply.",
        errors: "When they differ: the message shows both.",
        example: "t.eq(run.args, { \"-skipintro\" })",
        params: &[a("actual", ""), a("expected", ""), a("message", "Put before the difference.")],
        ..TEST
    },
    Func {
        name: "ok",
        summary: "Fail when `value` is `nil` or `false`.",
        errors: "When it is.",
        example: "t.ok(plugin.installer.supported(tree, ctx), \"takes pak archives\")",
        params: &[a("value", ""), a("message", "")],
        ..TEST
    },
    Func {
        name: "ctx",
        summary: "A `ctx` over a made-up instance; what the plugin asks for is listed in `calls`, not done.",
        example: "local ctx = t.ctx { mods = { \"A\", { name = \"B\", enabled = false } }, answers = { true } }",
        params: &[shaped("spec", "moon.TestSpec?", "")],
        returns: &[shaped("", "moon.TestCtx", "")],
        ..TEST
    },
    Func {
        name: "tree",
        summary: "An installer's tree of these archive files.",
        example: "local tree = t.tree { \"MyMod/a.pak\", \"readme.txt\" }",
        params: &[a("files", "Paths with `/`.")],
        ..TEST
    },
    Func {
        name: "run",
        summary: "A run table for `before_run` and `after_run`: `game.exe`, no arguments, unless `spec` says.",
        example: "local run = t.run { args = { \"-windowed\" } }",
        params: &[shaped(
            "spec",
            "{ program: string?, args: string[]?, env: table<string, string>?, cwd: string? }?",
            "",
        )],
        returns: &[shaped("", "moon.Run", "")],
        ..TEST
    },
    Func {
        name: "glob",
        summary: "Paths in the game's data folder (files and folders, with `/`) that match: `*` and `?` \
                  match inside one folder name; every folder level is named, there is no `**`.",
        errors: "When the pattern leaves the folder, or has `**`.",
        note: "At most 1000 paths. Read only. In a plugin test, `t.ctx { game_files = {...} }` gives the \
               listing.",
        example: "local paks = ctx.game.glob(\"*/Content/Paks\")[1] -- \"MyGame/Content/Paks\"",
        params: &[a("pattern", "")],
        ..GAME
    },
    Func {
        name: "list",
        summary: "Every mod of the open profile, lowest priority first.",
        note: "A snapshot taken for this call: changes made by `set_enabled` show in the next call.",
        example: "for _, mod in ipairs(ctx.mods.list()) do\n  if mod.enabled then ctx.log.info(mod.name) end\nend",
        ..MODS
    },
    Func {
        name: "get",
        summary: "The mod of that name (letter case ignored), or `nil`.",
        example: "local skyui = ctx.mods.get(\"SkyUI\")\nif skyui then ctx.log.info(skyui.version) end",
        params: &[a("name", "Mod folder name.")],
        ..MODS
    },
    Func {
        name: "enabled",
        summary: "Whether the mod of that name is checked; `false` when there is none.",
        example: "if not ctx.mods.enabled(\"SKSE\") then ctx.ui.notify(\"SKSE is off\") end",
        params: &[a("name", "Mod folder name.")],
        ..MODS
    },
    Func {
        name: "set_enabled",
        summary: "Check or uncheck mods; saved like a click in the mod list.",
        errors: "When a name is not a mod of the open profile (nothing changes then).",
        note: "Applied when the call ends.",
        example: "ctx.mods.set_enabled({ \"SkyUI\", \"SKSE\" }, true)",
        params: &[a("names", "Mod folder names."), a("enabled", "")],
        ..MODS
    },
    Func {
        name: "path",
        summary: "The folder of the mod of that name (it may not exist).",
        example: "local dir = ctx.mods.path(\"SkyUI\")",
        params: &[a("name", "Mod folder name.")],
        ..MODS
    },
    Func {
        name: "find_files",
        summary: "The files whose path matches the glob (`*` stays in a folder, `**` crosses them), of the mods \
                  the call reaches: the installed one in `installed`, every regular one in a `tool`.",
        note: "`nil` when the call reaches none or the user did not allow `permissions.read` for them.",
        errors: "When the pattern is malformed.",
        example: "for _, file in ipairs(ctx.mods.find_files(\"*.ini\") or {}) do\n  \
                  ctx.log.info(file.mod .. \": \" .. file.path)\nend",
        params: &[a("pattern", "Letter case is ignored.")],
        ..MODS
    },
    Func {
        name: "file_version",
        summary: "The version (`5.0.1.0`) of the DLL or EXE the game would load from this path: from the checked \
                  mod with the highest priority, else the data folder. `nil` when there is none.",
        errors: "When the path leaves the data folder.",
        example: "local version = ctx.mods.file_version(\"SKSE/Plugins/po3_Tweaks.dll\")",
        params: &[a("path", "Relative to the data folder, with `/`.")],
        ..MODS
    },
    Func {
        name: "info",
        summary: "A line for the log window.",
        example: "ctx.log.info(\"reading the paks\", { spinner = true })\nctx.log.info(\"done\")",
        ..LOG
    },
    Func { name: "warn", summary: "A warning for the log window.", example: "ctx.log.warn(\"odd\")", ..LOG },
    Func { name: "error", summary: "An error for the log window.", example: "ctx.log.error(\"failed\")", ..LOG },
    Func {
        name: "notify",
        summary: "A short message in the status bar.",
        note: "Shown when the call ends.",
        example: "ctx.ui.notify(\"3 mods renamed\")",
        params: &[a("text", "")],
        ..UI
    },
    Func {
        name: "ask",
        summary: "A form; waits for the user. Every field's value by id, or `nil` when cancelled.",
        note: "The plugin's other calls wait meanwhile (a `before_run` that asks holds the launch).\n\
               The values are typed by kind, which LuaLS cannot see: put `@type my.Answer?` (a class of \
               the plugin) above the `local` that takes the answer.",
        example: "local answer = ctx.ui.ask {\n  title = \"Rename\",\n  fields = { { id = \"prefix\", label = \"Prefix\", default = \"zz_\" } },\n}\nif answer then ctx.log.info(answer.prefix) end",
        params: &[shaped("form", "{ title: string?, fields: moon.Field[] }", "")],
        returns: &[shaped("", "table<string, string|boolean|number>?", "")],
        ..UI
    },
    Func {
        name: "confirm",
        summary: "OK or Cancel; waits for the user. `true` for OK.",
        example: "if ctx.ui.confirm { title = \"Rename\", text = \"Rename 3 mods?\" } then end",
        params: &[shaped("question", "string|{ title: string?, text: string }", "")],
        ..UI
    },
    Func {
        name: "choose",
        summary: "One of the choices; waits for the user. The index (from 1) and the text, or `nil`.",
        errors: "When there are no choices.",
        note: "With `submit`, a searchable list waits for the user to select a choice and press the named button.",
        example: "local i, name = ctx.ui.choose { text = \"Which?\", choices = { \"a\", \"b\" } }",
        params: &[shaped("question", "{ title: string?, text: string?, choices: string[], submit: string? }", "")],
        ..UI
    },
    Func {
        name: "files",
        summary: "Every file, sorted.",
        example: "for _, file in ipairs(tree:files()) do print(file:path()) end",
        ..TREE
    },
    Func {
        name: "entries",
        summary: "Every folder, then every file.",
        example: "for _, e in ipairs(tree:entries()) do if e:is_dir() then print(e:path()) end end",
        ..TREE
    },
    Func {
        name: "find",
        summary: "The file at that path, else the folder, else `nil`.",
        errors: PATH_ERROR,
        example: "local natives = tree:find(\"natives\")",
        params: &[a("path", "")],
        ..TREE
    },
    Func {
        name: "glob",
        summary: "The files whose path matches: `*` and `?` inside a folder, `**` across folders \
                  (`**/` also matches no folder).",
        example: "for _, pak in ipairs(tree:glob(\"**/*.pak\")) do pak:move_to(\"paks/\" .. pak:name()) end",
        params: &[a("pattern", "")],
        ..TREE
    },
    Func {
        name: "merge",
        summary: "Move a folder's content up into its parent (drop a wrapper folder).",
        errors: PATH_ERROR,
        example: "tree:merge(\"MyMod v1.2\")",
        params: &[a("dir", "")],
        ..TREE
    },
    Func {
        name: "move",
        summary: "Move a file, or a folder and all in it.",
        errors: "When nothing is at `from`, or a path leaves the mod (`..`, a drive, an absolute path).",
        example: "tree:move(\"readme.txt\", \"docs/readme.txt\")",
        params: &[a("from", ""), a("to", "")],
        ..TREE
    },
    Func {
        name: "remove",
        summary: "Leave a file, or a folder and all in it, out of the install. Nothing there: nothing happens.",
        errors: PATH_ERROR,
        example: "tree:remove(\"screenshots\")",
        params: &[a("path", "")],
        ..TREE
    },
    Func { name: "name", summary: "The last part of the path.", example: "local n = entry:name()", ..ENTRY },
    Func { name: "path", summary: "The whole path, with `/`.", example: "local p = entry:path()", ..ENTRY },
    Func { name: "is_dir", summary: "Whether it is a folder.", example: "local d = entry:is_dir()", ..ENTRY },
    Func {
        name: "parent",
        summary: "The folder it is in; `nil` at the top.",
        example: "local up = entry:parent()",
        ..ENTRY
    },
    Func {
        name: "children",
        summary: "The folders, then the files, right inside this folder.",
        example: "for _, c in ipairs(entry:children()) do print(c:name()) end",
        ..ENTRY
    },
    Func {
        name: "move_to",
        summary: "Move it (a folder: with all in it) to a new path.",
        errors: PATH_ERROR,
        example: "entry:move_to(\"pak_mods/\" .. entry:name())",
        params: &[a("path", "")],
        ..ENTRY
    },
    Func {
        name: "rename",
        summary: "Rename it in its folder.",
        errors: "When the name has a `/` (use `move_to`).",
        example: "entry:rename(\"natives\")",
        params: &[a("name", "")],
        ..ENTRY
    },
    Func {
        name: "remove",
        summary: "Leave it (a folder: with all in it) out of the install.",
        example: "entry:remove()",
        ..ENTRY
    },
];
