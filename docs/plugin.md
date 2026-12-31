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

## Editor setup

- Open the plugins root in a LuaLS-enabled editor. Use completion and hover for the manifest, callbacks, and API.
- Annotate the manifest as `moon.Plugin` or `moon.Plugin<YourSettings>`. Let LuaLS infer types where it can.
- Declare named constants as `local UPPER_SNAKE_CASE <const> = ...`. Keep clear literals inline.
- `cargo xtask lua-types` regenerates the checked-in definitions from the Rust bindings.

## Migrating process settings

Set CPU affinity and priority in the executable editor. Remove the old `process` permission and `ctx.unsafe.process` calls from existing plugins before reloading them. The `started` event still reports the program and PID, including hooked children. The executable settings apply to the launched program. They are not reapplied to each child.

## Runtime behavior

- **Lua 5.4.** Plugins run in a sandbox on a shared worker thread. A callback gets a fresh context and a five-second budget. An open dialog pauses that budget and delays the next callback.
- **Permissions.** Moon VFS prompts for new requests when a plugin is enabled or updated. A permission is an action and the scope it applies to. Decisions are saved per plugin and scope. Change them in **Settings → Plugins**.
- **MOD actions.** Use **right-click → Actions** on a regular MOD row. Customize its order and visibility per instance in **Settings → MOD Menu**. File access applies to the right-clicked MOD for the duration of the action.
- **Files of installed mods.** `ctx.mods.find_files` and `ctx.unsafe.mod_files.edit` reach the mod just installed or updated in `installed` (`moon.path.INSTALLED_MOD`), and every mod in a `tool` the user clicks (`moon.path.ALL_MODS`). Each scope is a permission of its own. Edits wait until no job or game runs.
- **Localization.** `locales/<lang>.json` lookups fall back from the exact locale to its base language, then English, then the key.

## Tests

| Command | Scope |
| --- | --- |
| `cargo xtask test-plugin` | All sample plugins. Runs in [CI](../.github/workflows/ci.yaml). |
| `cargo xtask test-plugin <plugin-dir>` | One plugin from the source checkout. |
| `moon_vfs --test-plugin <plugin-dir>` | One plugin with the installed executable. |

Tests run headlessly from `tests/*.lua`. A failed case or a plugin with zero cases produces a nonzero exit code.
