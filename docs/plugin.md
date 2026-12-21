# Lua plugins

## Install and reload

**Settings → Plugins → Open folder** → copy a plugin directory → enable it. Use **Reload** after edits. Load errors appear on the plugin's card. Callback errors appear in the log.

```text
<home>/plugins/
├── .luarc.json          # Generated when missing
├── types/               # Generated LuaLS library
└── <plugin>/
    ├── init.lua         # Returns the manifest
    ├── lib/             # Optional Lua modules
    ├── locales/         # Optional <lang>.json files
    └── tests/           # Optional *.lua files
```

Working examples, comments, and tests are kept together in [examples/plugins](../examples/plugins).

## Redirect file reads and writes

Declare the `file_redirect` permission and use usvfs. In `before_run`, map the path the program opens to the physical file it should read and write.

```lua
run.file_redirects["%GAME_PATH%/config/settings.json"] = "%PROFILE%/custom/options.json"
```

Both paths start with `%DOCUMENTS%`, `%GAME_DOCUMENTS%`, `%GAME_PATH%`, `%PROFILE%` or `%OVERWRITE%`.
Use a complete filename on each side. Nested folders and different filenames are supported.
The host rejects traversal, symbolic links, duplicate virtual paths and chained redirects.
It creates missing parent directories for the backing file. Existing files stay in place.
Disabling the plugin restores normal access on the next launch. Writes to the backing file persist.

The host ignores requests without a grant. Other backends stop before launch if a redirect is requested.
Plugins using the old `ini_redirect` permission must request `file_redirect` and switch to full paths.

The [Skyrim SE example](../examples/plugins/skyrim_ini_redirect) redirects
`%DOCUMENTS%/My Games/Skyrim.INI` to `%GAME_DOCUMENTS%/SKSE/Skyrim.INI` for Skyrim SE only.

## Editor setup

- Open the plugins root in a LuaLS-enabled editor. Use completion and hover for the manifest, callbacks, and API.
- Annotate the manifest as `moon.Plugin` or `moon.Plugin<YourSettings>`. Let LuaLS infer types where it can.
- Declare named constants as `local UPPER_SNAKE_CASE <const> = ...`. Keep clear literals inline.
- `cargo xtask lua-types` regenerates the checked-in definitions from the Rust bindings.

## Migrating process settings

Set CPU affinity and priority in the executable editor. Remove the old `process` permission and `ctx.unsafe.process` calls from existing plugins before reloading them. The `started` event still reports the program and PID, including hooked children. The executable settings apply to the launched program. They are not reapplied to each child.

## Runtime behavior

- **Lua 5.4.** Plugins run in a sandbox on a shared worker thread. A callback gets a fresh context and a five-second budget. An open dialog pauses that budget and delays the next callback.
- **Permissions.** Moon VFS prompts for new requests when a plugin is enabled or updated. Decisions are saved per plugin and permission. Change them in **Settings → Plugins**.
- **MOD actions.** Use **right-click → Actions** on a regular MOD row. Customize its order and visibility per instance in **Settings → MOD Menu**. File access applies to the right-clicked MOD for the duration of the action.
- **Localization.** `locales/<lang>.json` lookups fall back from the exact locale to its base language, then English, then the key.

## Tests

| Command | Scope |
| --- | --- |
| `cargo xtask test-plugin` | All sample plugins. Runs in [CI](../.github/workflows/ci.yaml). |
| `cargo xtask test-plugin <plugin-dir>` | One plugin from the source checkout. |
| `moon_vfs --test-plugin <plugin-dir>` | One plugin with the installed executable. |

Tests run headlessly from `tests/*.lua`. A failed case or a plugin with zero cases produces a nonzero exit code.
