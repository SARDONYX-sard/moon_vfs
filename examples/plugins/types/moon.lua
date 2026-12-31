---@meta
-- moon_vfs 0.5.3: written by moon_vfs, changes are overwritten.

---Load a module of the plugin's folder: `name.lua`, `lib/name.lua` or `name/init.lua` (dots are
---folders), run once and kept. `require("init")` is the plugin's table; `require("moon.test")`
---the test module, in tests.
---
---# Errors
---When no such file is in the plugin's folder, or the name leaves it.
---@param name string
---@return any
function require(name) end

---What `init.lua` returns: the plugin's description and its functions.
---
---Annotate the table (`---@type moon.Plugin<S>` above `return`) for completion inside it, `S` being a class of the plugin's settings (`ctx.settings`); a plugin without settings writes `---@type moon.Plugin`.
---
---# Example
---Above `return`, the annotations: a class `my_tool.Settings` with `@field greeting string`, then `@type moon.Plugin<my_tool.Settings>`.
---```lua
---return {
---  id = "my_tool",
---  moon_version = "0.5",
---  license = "MIT OR Apache-2.0",
---  settings = { { id = "greeting", default = "hi" } },
---  tool = { title = "Hello", run = function(ctx) ctx.ui.notify(ctx.settings.greeting) end },
---}
---```
---
---# `installer`
---An installer: asked before the built-in ones, highest priority first. With a FOMOD installer in the archive only priorities above 100 are asked.
---An installer that raises an error is skipped.
---- `priority`: Higher is asked first. Default: 50; the built-in FOMOD installer is 100.
---- `supported`: Whether it takes the archive. Absent: every archive.
---- `install`: Rearrange the tree and return it; `nil` cancels the install.
---
---# `tool`
---An entry in the Tools menu.
---- `title`: The menu entry. Default: the plugin id.
---- `run`: Called when the entry is clicked.
---
---# `mod_action`
---An action for the regular mod whose context menu was opened.
---- `title`: Menu label. Default: the plugin id.
---- `run`: Called after clicking the menu entry.
---
---# `on`
---Functions called on events, for the plugins of the open game.
---- `instance_opened`: An instance was opened.
---- `profile_changed`: Another profile was opened.
---- `installed`: A mod was installed, installed again or updated.
---- `mod_toggled`: Mods were checked or unchecked.
---- `before_run`: A program is about to start: change `run`; return `false` to cancel.
---- `after_run`: A program ended.
---- `started`: Reports each launched program and its PID, including hooked child processes.
---@class moon.Plugin<S>
---@field id string? Unique; settings are stored under it. Default: the folder name.
---@field name string? Shown in Settings › Plugins. Default: the id.
---@field version string?
---@field moon_version string The moon_vfs versions it works with, as in Cargo.toml: `0.5` is 0.5.x, `1.2` is 1.2 up to 2.0. moon_vfs follows SemVer; others do not load it.
---@field author string?
---@field description string?
---@field license string? An SPDX expression, as in Cargo.toml: `MIT OR Apache-2.0` is suggested.
---@field games string[]? Game ids it is for (`skyrimse`, `mhrise`); absent or empty: every game.
---@field settings moon.Field[]? Settings the user edits in Settings › Plugins; read as `ctx.settings`.
---@field installer { priority: integer?, supported: (fun(tree: moon.Tree, ctx: moon.Ctx<S>): boolean)?, install: fun(tree: moon.Tree, ctx: moon.Ctx<S>): moon.Tree? }? Installs archives the built-in installer gets wrong.
---@field tool { title: string?, run: fun(ctx: moon.Ctx<S>) }? An entry in the Tools menu.
---@field mod_action { title: string?, run: fun(ctx: moon.Ctx<S>, target: moon.ModTarget) }? An entry in a mod row's context menu. The id must match the folder name.
---@field on { instance_opened: (fun(ctx: moon.Ctx<S>))?, profile_changed: (fun(ctx: moon.Ctx<S>, old: string, new: string))?, installed: (fun(ctx: moon.Ctx<S>, name: string))?, mod_toggled: (fun(ctx: moon.Ctx<S>, names: string[], enabled: boolean))?, before_run: (fun(ctx: moon.Ctx<S>, run: moon.Run): boolean?)?, after_run: (fun(ctx: moon.Ctx<S>, run: moon.Run, exit_code: integer?))?, started: (fun(ctx: moon.Ctx<S>, run: moon.Run, pid: integer))? }? Functions called on events.
---@field game_db moon.GameDef[]? Games it adds, or fixes; read while the plugin is on.
---@field permissions moon.Permissions? What it does beyond the sandbox. The user is asked once for each new scope. The id must match the folder name.

---What a plugin may do, and to what. A path ending with `/` is a folder and all below it; any other is that path alone.
---@class moon.Permissions
---@field read ("%TARGET_MOD%"|"%INSTALLED_MOD%"|"%ALL_MODS%")[]? List files. `moon.path.TARGET_MOD`: the mod of a `mod_action`; `INSTALLED_MOD`: that of `installed`; `ALL_MODS`: every mod, in a `tool`.
---@field write ("%TARGET_MOD%"|"%INSTALLED_MOD%"|"%ALL_MODS%")[]? Move and edit files, of the same mods as in `read`.
---@field redirect string[]? Both sides of `run.path_redirects`, below `moon.path` `DOCUMENTS`, `GAME_DOCUMENTS`, `GAME_PATH`, `PROFILE` or `OVERWRITE`.
---@field launch ("args"|"env"|"cwd")[]? What `before_run` changes of the run.
---@field load string[]? Libraries `force_load` of `game_db` names, as written there.

---A setting, or a field of `ctx.ui.ask`.
---@class moon.Field
---@field id string The key in `ctx.settings` or in the answer.
---@field kind ("text"|"bool"|"number"|"choice")? Default: `text`.
---@field label string? Default: the id.
---@field default (string|boolean|number)? Default: empty, false, 0 (or `min`), the first choice.
---@field min number? `number` only.
---@field max number? `number` only.
---@field choices string[]? `choice` only.

---A snapshot of the regular mod clicked by the user.
---@class moon.ModTarget
---@field name string The mod name.
---@field files string[]? Scanned relative file paths with `/` separators. Requires `permissions.read`.

---File edits on the mods the call reaches (see `moon.Permissions`).
---@class moon.ModFileAccess
local ModFileAccess = {}

---Request a batch of file edits on the mods the call reaches: once per call.
---
---# Note
---The host validates and applies the batch after the callback returns successfully, once no job or game runs. A mod with an invalid edit is left as it was.
---
---# Example
---```lua
---ctx.unsafe.mod_files.edit({ { from = 'old.txt', to = 'new.txt' } }, 'Renamed old.txt')
---```
---@param plan moon.FileEdit[] Moves and optional UTF-8 substitutions.
---@param success string Log text after a successful edit.
function ModFileAccess.edit(plan, success) end

---One mod-relative file move or bounded UTF-8 edit.
---@class moon.FileEdit
---@field mod string? The mod's name. Needed in a `tool`; elsewhere there is only one.
---@field from string An existing path from the mod's file list.
---@field to string? Destination. Defaults to `from`.
---@field replace { from: string, to: string }[]? Ordered literal text replacements.

---What a call sees of moon_vfs, and what it may ask for. Valid for that call only.
---@class moon.Ctx<S>
---@field game moon.Game
---@field instance moon.Instance
---@field profile moon.Profile
---@field mods moon.Mods The mods of the open profile.
---@field settings S The plugin's settings, by id: `S` of `moon.Plugin<S>`, a class the plugin declares.
---@field log moon.Log Lines for the log window.
---@field ui moon.Ui Messages and dialogs.
---@field unsafe moon.Unsafe? What the sandbox cannot offer: only with the permission the plugin asked for.
local Ctx = {}

---The text of `key` in the UI language, from the plugin's `locales/<lang>.json`; else English, else the key. `{name}` in it is replaced by `args.name`.
---
---# Note
---Labels of the manifest, the settings and the dialogs that start with `@` are keys too: `label = "@settings.prefix"`.
---
---# Example
---```lua
---ctx.ui.notify(ctx.tr("renamed", { count = 3 })) -- "{count} mods renamed"
---```
---@param key string Nested objects of the JSON are joined with `.`.
---@param args table<string, string|number>?
---@return string
function Ctx.tr(key, args) end

---The game of the open instance.
---@class moon.Game
---@field id string `skyrimse`, `mhrise`, …
---@field name string
---@field dir string The game folder.
---@field data_dir string Where mods go (`Data` of Bethesda games; else the game folder).
---@field documents_dir string Its folder in Documents (INIs); may be empty.
---@field saves_dir string May be empty.
local Game = {}

---Paths in the game's data folder (files and folders, with `/`) that match: `*` and `?` match inside one folder name; every folder level is named, there is no `**`.
---
---# Errors
---When the pattern leaves the folder, or has `**`.
---
---# Note
---At most 1000 paths. Read only. In a plugin test, `t.ctx { game_files = {...} }` gives the listing.
---
---# Example
---```lua
---local paks = ctx.game.glob("*/Content/Paks")[1] -- "MyGame/Content/Paks"
---```
---@param pattern string
---@return string[]
function Game.glob(pattern) end

---The open instance.
---@class moon.Instance
---@field name string
---@field dir string
---@field mods_dir string
---@field downloads_dir string
---@field overwrite_dir string

---The open profile.
---@class moon.Profile
---@field name string
---@field dir string
---@field local_inis boolean The profile has its own INI files.
---@field local_saves boolean The profile has its own saves.

---A mod of the open profile.
---@class moon.Mod
---@field name string Folder name of the mod.
---@field enabled boolean Checked in the open profile.
---@field priority integer 0 is the lowest; higher wins a file conflict.
---@field version string
---@field nexus_id integer?
---@field kind "regular"|"separator"|"foreign"

---A file of a mod.
---@class moon.ModFile
---@field mod string The mod's name.
---@field path string Relative to the mod, with `/`.

---The mods of the open profile.
---@class moon.Mods
local Mods = {}

---Every mod of the open profile, lowest priority first.
---
---# Note
---A snapshot taken for this call: changes made by `set_enabled` show in the next call.
---
---# Example
---```lua
---for _, mod in ipairs(ctx.mods.list()) do
---  if mod.enabled then ctx.log.info(mod.name) end
---end
---```
---@return moon.Mod[]
function Mods.list() end

---The mod of that name (letter case ignored), or `nil`.
---
---# Example
---```lua
---local skyui = ctx.mods.get("SkyUI")
---if skyui then ctx.log.info(skyui.version) end
---```
---@param name string Mod folder name.
---@return moon.Mod?
function Mods.get(name) end

---Whether the mod of that name is checked; `false` when there is none.
---
---# Example
---```lua
---if not ctx.mods.enabled("SKSE") then ctx.ui.notify("SKSE is off") end
---```
---@param name string Mod folder name.
---@return boolean
function Mods.enabled(name) end

---Check or uncheck mods; saved like a click in the mod list.
---
---# Errors
---When a name is not a mod of the open profile (nothing changes then).
---
---# Note
---Applied when the call ends.
---
---# Example
---```lua
---ctx.mods.set_enabled({ "SkyUI", "SKSE" }, true)
---```
---@param names string[] Mod folder names.
---@param enabled boolean
function Mods.set_enabled(names, enabled) end

---The folder of the mod of that name (it may not exist).
---
---# Example
---```lua
---local dir = ctx.mods.path("SkyUI")
---```
---@param name string Mod folder name.
---@return string
function Mods.path(name) end

---The files whose path matches the glob (`*` stays in a folder, `**` crosses them), of the mods the call reaches: the installed one in `installed`, every regular one in a `tool`.
---
---# Errors
---When the pattern is malformed.
---
---# Note
---`nil` when the call reaches none or the user did not allow `permissions.read` for them.
---
---# Example
---```lua
---for _, file in ipairs(ctx.mods.find_files("*.ini") or {}) do
---  ctx.log.info(file.mod .. ": " .. file.path)
---end
---```
---@param pattern string Letter case is ignored.
---@return moon.ModFile[]?
function Mods.find_files(pattern) end

---The version (`5.0.1.0`) of the DLL or EXE the game would load from this path: from the checked mod with the highest priority, else the data folder. `nil` when there is none.
---
---# Errors
---When the path leaves the data folder.
---
---# Example
---```lua
---local version = ctx.mods.file_version("SKSE/Plugins/po3_Tweaks.dll")
---```
---@param path string Relative to the data folder, with `/`.
---@return string?
function Mods.file_version(path) end

---Lines for the log window, prefixed with the plugin id.
---@class moon.Log
local Log = {}

---A line for the log window.
---
---# Example
---```lua
---ctx.log.info("reading the paks", { spinner = true })
---ctx.log.info("done")
---```
---@param text string
---@param options { spinner: boolean? }? `spinner`: show the line at once, here and in the status bar, with a spinner until the next such line or the end of the call.
function Log.info(text, options) end

---A warning for the log window.
---
---# Example
---```lua
---ctx.log.warn("odd")
---```
---@param text string
---@param options { spinner: boolean? }? `spinner`: show the line at once, here and in the status bar, with a spinner until the next such line or the end of the call.
function Log.warn(text, options) end

---An error for the log window.
---
---# Example
---```lua
---ctx.log.error("failed")
---```
---@param text string
---@param options { spinner: boolean? }? `spinner`: show the line at once, here and in the status bar, with a spinner until the next such line or the end of the call.
function Log.error(text, options) end

---Messages and dialogs.
---@class moon.Ui
local Ui = {}

---A short message in the status bar.
---
---# Note
---Shown when the call ends.
---
---# Example
---```lua
---ctx.ui.notify("3 mods renamed")
---```
---@param text string
function Ui.notify(text) end

---A form; waits for the user. Every field's value by id, or `nil` when cancelled.
---
---# Note
---The plugin's other calls wait meanwhile (a `before_run` that asks holds the launch).
---The values are typed by kind, which LuaLS cannot see: put `@type my.Answer?` (a class of the plugin) above the `local` that takes the answer.
---
---# Example
---```lua
---local answer = ctx.ui.ask {
---  title = "Rename",
---  fields = { { id = "prefix", label = "Prefix", default = "zz_" } },
---}
---if answer then ctx.log.info(answer.prefix) end
---```
---@param form { title: string?, fields: moon.Field[] }
---@return table<string, string|boolean|number>?
function Ui.ask(form) end

---OK or Cancel; waits for the user. `true` for OK.
---
---# Example
---```lua
---if ctx.ui.confirm { title = "Rename", text = "Rename 3 mods?" } then end
---```
---@param question string|{ title: string?, text: string }
---@return boolean
function Ui.confirm(question) end

---One of the choices; waits for the user. The index (from 1) and the text, or `nil`.
---
---# Errors
---When there are no choices.
---
---# Note
---With `submit`, a searchable list waits for the user to select a choice and press the named button.
---
---# Example
---```lua
---local i, name = ctx.ui.choose { text = "Which?", choices = { "a", "b" } }
---```
---@param question { title: string?, text: string?, choices: string[], submit: string? }
---@return integer?
---@return string?
function Ui.choose(question) end

---Modules of the permissions the plugin has (`permissions` of the plugin table).
---@class moon.Unsafe
---@field mod_files moon.ModFileAccess? With `permissions.write` for the mods of the call.

---A program about to start, or that ended.
---@class moon.Run
---@field program string Read only: what the user chose to run.
---@field args string[] Changing it needs `permissions.launch`: `args`.
---@field env table<string, string> Variables added to the environment. Changing it needs `permissions.launch`: `env`.
---@field cwd string Empty: the program's folder. Changing it needs `permissions.launch`: `cwd`.
---@field path_redirects table<string, string> Map the file or folder opened by the program to the one that backs it (usvfs). Both need `permissions.redirect`. End both paths with / to redirect a folder.

---An archive's files as paths (`/` between folders; letter case ignored). Moving them changes where they are installed; nothing on disk changes while the plugin runs.
---@class moon.Tree
local Tree = {}

---Every file, sorted.
---
---# Example
---```lua
---for _, file in ipairs(tree:files()) do print(file:path()) end
---```
---@return moon.Entry[]
function Tree:files() end

---Every folder, then every file.
---
---# Example
---```lua
---for _, e in ipairs(tree:entries()) do if e:is_dir() then print(e:path()) end end
---```
---@return moon.Entry[]
function Tree:entries() end

---The file at that path, else the folder, else `nil`.
---
---# Errors
---When a path leaves the mod (`..`, a drive, an absolute path).
---
---# Example
---```lua
---local natives = tree:find("natives")
---```
---@param path string
---@return moon.Entry?
function Tree:find(path) end

---The files whose path matches: `*` and `?` inside a folder, `**` across folders (`**/` also matches no folder).
---
---# Example
---```lua
---for _, pak in ipairs(tree:glob("**/*.pak")) do pak:move_to("paks/" .. pak:name()) end
---```
---@param pattern string
---@return moon.Entry[]
function Tree:glob(pattern) end

---Move a folder's content up into its parent (drop a wrapper folder).
---
---# Errors
---When a path leaves the mod (`..`, a drive, an absolute path).
---
---# Example
---```lua
---tree:merge("MyMod v1.2")
---```
---@param dir string
function Tree:merge(dir) end

---Move a file, or a folder and all in it.
---
---# Errors
---When nothing is at `from`, or a path leaves the mod (`..`, a drive, an absolute path).
---
---# Example
---```lua
---tree:move("readme.txt", "docs/readme.txt")
---```
---@param from string
---@param to string
function Tree:move(from, to) end

---Leave a file, or a folder and all in it, out of the install. Nothing there: nothing happens.
---
---# Errors
---When a path leaves the mod (`..`, a drive, an absolute path).
---
---# Example
---```lua
---tree:remove("screenshots")
---```
---@param path string
function Tree:remove(path) end

---A file or a folder of a [moon.Tree].
---@class moon.Entry
local Entry = {}

---The last part of the path.
---
---# Example
---```lua
---local n = entry:name()
---```
---@return string
function Entry:name() end

---The whole path, with `/`.
---
---# Example
---```lua
---local p = entry:path()
---```
---@return string
function Entry:path() end

---Whether it is a folder.
---
---# Example
---```lua
---local d = entry:is_dir()
---```
---@return boolean
function Entry:is_dir() end

---The folder it is in; `nil` at the top.
---
---# Example
---```lua
---local up = entry:parent()
---```
---@return moon.Entry?
function Entry:parent() end

---The folders, then the files, right inside this folder.
---
---# Example
---```lua
---for _, c in ipairs(entry:children()) do print(c:name()) end
---```
---@return moon.Entry[]
function Entry:children() end

---Move it (a folder: with all in it) to a new path.
---
---# Errors
---When a path leaves the mod (`..`, a drive, an absolute path).
---
---# Example
---```lua
---entry:move_to("pak_mods/" .. entry:name())
---```
---@param path string
function Entry:move_to(path) end

---Rename it in its folder.
---
---# Errors
---When the name has a `/` (use `move_to`).
---
---# Example
---```lua
---entry:rename("natives")
---```
---@param name string
function Entry:rename(name) end

---Leave it (a folder: with all in it) out of the install.
---
---# Example
---```lua
---entry:remove()
---```
function Entry:remove() end

---`require("moon.test")` in a plugin's `tests/*.lua`; run them with `moon_vfs --test-plugin <plugin folder>`. `require("init")` gives the plugin's table.
---@class moon.Test
local Test = {}

---A test: `f` runs with the time budget; an error in it fails the test.
---
---# Example
---```lua
---t.case("adds the arguments", function() t.ok(true) end)
---```
---@param name string
---@param f fun()
function Test.case(name, f) end

---Fail unless `actual` equals `expected`; tables are compared by content, deeply.
---
---# Errors
---When they differ: the message shows both.
---
---# Example
---```lua
---t.eq(run.args, { "-skipintro" })
---```
---@param actual any
---@param expected any
---@param message string? Put before the difference.
function Test.eq(actual, expected, message) end

---Fail when `value` is `nil` or `false`.
---
---# Errors
---When it is.
---
---# Example
---```lua
---t.ok(plugin.installer.supported(tree, ctx), "takes pak archives")
---```
---@param value any
---@param message string?
function Test.ok(value, message) end

---A `ctx` over a made-up instance; what the plugin asks for is listed in `calls`, not done.
---
---# Example
---```lua
---local ctx = t.ctx { mods = { "A", { name = "B", enabled = false } }, answers = { true } }
---```
---@param spec moon.TestSpec?
---@return moon.TestCtx
function Test.ctx(spec) end

---An installer's tree of these archive files.
---
---# Example
---```lua
---local tree = t.tree { "MyMod/a.pak", "readme.txt" }
---```
---@param files string[] Paths with `/`.
---@return moon.Tree
function Test.tree(files) end

---A run table for `before_run` and `after_run`: `game.exe`, no arguments, unless `spec` says.
---
---# Example
---```lua
---local run = t.run { args = { "-windowed" } }
---```
---@param spec { program: string?, args: string[]?, env: table<string, string>?, cwd: string? }?
---@return moon.Run
function Test.run(spec) end

---A `ctx` of `t.ctx`: nothing it asks for is done, it is listed in `calls`.
---@class moon.TestCtx: moon.Ctx
---@field calls (string|boolean|integer|string[]|moon.FileEdit[])[][] What the plugin asked for, in order: `{ "notify", text }`, `{ "log", level, text }`, `{ "set_enabled", names, on }`, `{ "ask", title }`, `{ "edit", plan, success }`.

---The made-up instance of `t.ctx`; everything is optional.
---@class moon.TestSpec
---@field game table<string, string>? Fields of `ctx.game`; `id` defaults to the plugin's first game.
---@field instance table<string, string>? Fields of `ctx.instance`.
---@field profile table<string, string>? Fields of `ctx.profile`.
---@field mods (string|{ name: string, enabled: boolean?, version: string?, nexus_id: integer?, files: string[]? })[]? Lowest priority first; a name is an enabled mod.
---@field settings table<string, string|boolean|number>? Over the defaults of the plugin's settings.
---@field answers (table<string, string|boolean|number>|boolean|integer)[]? The dialogs' answers in order: a form's values, `true` for OK, a choice's index; `false` cancels.
---@field game_files string[]? What `ctx.game.glob` sees in the data folder.
---@field file_versions table<string, string>? What `ctx.mods.file_version` answers, by path.
---@field installed string? The mod whose files an `installed` event reaches. Default: a tool, which reaches all.
---@field lang string? The UI language for `ctx.tr` and `@key` labels. Default: `en`.
---@field permissions moon.Permissions? Permissions the test grants (the plugin must ask for them too).

---A game the plugin adds (`game_db`). The user's own definitions (`games.toml`, the game editor) replace a plugin's game with the same id; a plugin's replaces a built-in one.
---
---`documents_dir` and `saves_dir` start with a `moon.path` constant (`%LOCALAPPDATA%`, ...); in `saves_dir`, `*` and `?` match the folder written last.
---
---# Example
---```lua
---game_db = {
---  {
---    id = "mygame",
---    name = "My Game",
---    steam_ids = { 123456 },
---    data_dir = "MyGame/Content/Paks/~mods",
---    executables = { { title = "My Game", binary = "MyGame.exe" } },
---    saves_dir = moon.path.LOCALAPPDATA .. "/MyGame/Saved/SaveGames/*",
---  },
---},
---```
---@class moon.GameDef
---@field id string Short, stable: instances store it (`skyrimse`).
---@field name string Display name.
---@field steam_ids integer[]? Steam app ids, to find the game in Steam libraries.
---@field data_dir string? Where mods go, below the game folder. Default: the game folder.
---@field mo2_names string[]? MO2's `gameName`, to import MO2 instances.
---@field nexus_domain string? `nexusmods.com/<domain>/mods`. Default: the id.
---@field nexus_id integer? The game's numeric id on Nexus Mods.
---@field executables moon.Executable[]? Programs to run; the one named like the game is the game.
---@field documents_dir string? The game's folder of INIs and saves: `moon.path.DOCUMENTS .. "/My Games/MyGame"`.
---@field saves_dir string? Where saves are: `moon.path.GAME_DOCUMENTS .. "/Saves"`; `*` `?` match the folder written last.
---@field save_ext string? File extension of a save, without the dot. Default: any file.
---@field save_glob string? File name glob including the extension. Overrides save_ext when set.
---@field force_load moon.ForceLoad[]? Libraries loaded into a program as soon as the VFS hooks it. Needs `permissions.load`.
---@field plugins table? How a Bethesda game loads plugins: `plugins` of the TOML game format.
---@field parless boolean? Mods are read through Parless (the Yakuza / Like a Dragon games).

---A program of the game.
---@class moon.Executable
---@field title string Shown in the run menu.
---@field binary string Relative to the game folder (`bin/x64/MyGame.exe`).

---Libraries a program imports before the VFS can show them (proxy DLLs not in its import table).
---@class moon.ForceLoad
---@field process string The program's file name; `*` and `?` match (`*-Win64-Shipping.exe`).
---@field libraries string[] Relative to the game folder (a mod's file is fine), or absolute.

---The variables a path may start with. Name the paths a plugin uses once, above `return`:
---`local LOGS <const> = moon.path.GAME_DOCUMENTS .. "/SKSE/"`.
---@class moon.Paths
---@field GAME_PATH "%GAME_PATH%" The game's folder, where it is installed.
---@field GAME_DOCUMENTS "%GAME_DOCUMENTS%" The game's `documents_dir` (in `saves_dir`).
---@field DOCUMENTS "%DOCUMENTS%" The user's Documents folder.
---@field USERPROFILE "%USERPROFILE%" The user's folder (`C:/Users/<name>`).
---@field LOCALAPPDATA "%LOCALAPPDATA%" `AppData/Local`; most Unreal games save in `<Project>/Saved` there.
---@field APPDATA "%APPDATA%" `AppData/Roaming`.
---@field STEAM "%STEAM%" The Steam client's folder.
---@field PROFILE "%PROFILE%" The open profile's folder (`permissions.redirect`).
---@field OVERWRITE "%OVERWRITE%" The instance's overwrite folder (`permissions.redirect`).
---@field TARGET_MOD "%TARGET_MOD%" The mod whose context menu was opened (`permissions.read`, `permissions.write`).
---@field INSTALLED_MOD "%INSTALLED_MOD%" The mod just installed or updated, during `installed` (`permissions.read`, `permissions.write`).
---@field ALL_MODS "%ALL_MODS%" Every regular mod, while the plugin's `tool` runs (`permissions.read`, `permissions.write`).

---moon_vfs's constants, in every plugin.
moon = {
  ---@type moon.Paths
  ---@diagnostic disable-next-line: missing-fields
  path = {},
}
