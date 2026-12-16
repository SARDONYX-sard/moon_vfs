# MO2 parity checklist

What Mod Organizer 2 offers, where it sits in its UI, and where moon_vfs stands. Taken
from MO2's `mainwindow.ui`, its dialogs (`settingsdialog.ui`, `modinfodialog.ui`,
`profilesdialog.ui`, `editexecutablesdialog.ui`, `instancemanagerdialog.ui`,
`createinstancedialog.ui`) and its context menus (`modlistcontextmenu.cpp`,
`pluginlistcontextmenu.cpp`, `filetree.cpp`, `savestab.cpp`, `downloadlistview.cpp`).

Left out on purpose: Nexus endorsements and MO2's own endorsement prompts, tutorials, MOTD,
the instance-change confirmation.

Legend: `[x]` done, `[~]` partial, `[ ]` missing.

## Main window

### Menu bar

- [x] File: manage instances (Change instance), install mod, exit
- [x] File › Visit Nexus
- [x] Tools: profiles, executables, settings
- [~] Tools › Tool plugins (INI editor; no third-party loading yet)
- [ ] View: menu bar, tool bar, status bar toggles; icon sizes; icons/text/both
- [x] View › Log
- [x] Run: the executables
- [x] Help: project page

### Tool bar

- [x] Change instance, refresh, executables, settings
- [x] Install mod button, Nexus button, tools menu button (MO2 order)
- [x] Profiles button
- [x] Executables pinned to the tool bar (icon, click runs, right-click removes)

### Mod list pane (left)

- [x] Profile combo
- [x] List options button (menu: install, create mod / separator, backups, collapse/expand,
      enable/disable visible, refresh, export CSV)
- [x] Open folder button: game, data, My Games, instance, mods, profile, downloads,
      overwrite, home folders
- [x] Mod list backup: save, restore (choose backup), delete
- [x] Active mod counter
- [x] Overwrite row at the bottom (open, create mod, move content to a mod, clear)
- [ ] Category filters panel (tree, And/Or, separators filter, clear, edit categories)
- [ ] Group combo (none, by category, by Nexus id)
- [x] Filter text box
- [~] Columns: enabled, name, conflicts, files, priority, version done; flags, content,
  category, Nexus id, source game, installation date, notes missing
- [ ] Separator colors on the scroll bar; conflict markers on the scroll bar

### Mod list context menu

- [x] Create empty mod / separator above
- [x] Create empty mod below, separator below
- [x] Create empty mod inside (a separator)
- [x] Install mod above
- [x] Install mod inside (a separator)
- [x] Install mod below
- [x] Rename (in every profile, as MO2), remove (mods and separators), select / reset color
- [x] Enable / disable selected, enable / disable all (visible)
- [ ] Enable / disable all matching mods (filter)
- [x] Send to: top, bottom, priority…, separator…
- [x] Send to: first / last conflict
- [x] Expand all, collapse all
- [x] Collapse others
- [~] Information… (mod info dialog: conflicts with open / reveal / go to winner, general meta)
- [x] Reinstall mod
- [x] Create backup (`<mod>_backup1`, placed after the mod)
- [x] Restore hidden files
- [x] Move content to mod (overwrite)
- [x] Clear overwrite
- [ ] Change categories, primary category
- [x] Open in Explorer
- [x] Export to CSV
- [ ] Ignore missing data, mark as converted
- [x] Visit on Nexus
- [x] Check for updates (list options; newer versions in red, as MO2), and for the
      selected mods (row menu, MO2's forced update check)

### Run area (right, top)

- [x] Executables combo with icons, `<Edit...>` entry
- [x] Run button
- [x] Shortcut button: tool bar, desktop, Start menu (`--instance`, `--run` arguments)

### Plugins tab

- [x] List: enabled, name, origin mod, ESM/ESL flags, index, missing masters
- [x] Sort button (LOOT)
- [x] Load order backup: save, restore
- [x] Active plugin counter
- [x] Tooltip: origin, author, description, masters (loaded or missing), ESL / ESM
- [x] Context menu: enable / disable selected and all, send to top / bottom, open origin
      in Explorer, select origin mod
- [x] Lock or unlock plugin priorities per profile, including MO2 `lockedorder.txt` import and export
- [ ] Context menu: priority…, open origin info
- [ ] Columns: flags (has INI, has BSA, …), mod index, priority

### Archives tab

- [x] BSA / BA2 of the game and the mods, the providing mod, the plugin that loads each
- [ ] Archives the game INI lists (shown as not loaded by a plugin)

### Data tab

- [x] Virtual file tree with the origin of each file, refresh, filter
- [~] Show only conflicts, show files from archives, show hidden files (only conflicts)
- [~] Context menu: open, open with VFS, execute, execute with VFS, add as executable,
  preview, reveal in Explorer, open mod info, hide / un-hide, save tree to text file,
  expand / collapse all

### Saves tab

- [x] Save list (character, level, location, date, screenshot tooltip)
- [x] Missing plugins of a save (tooltip), "Fix enabled mods…" (a providing mod per plugin)
- [x] Delete (recycle bin)

### Downloads tab

- [x] List, install / reinstall, refresh, filter, open folder, install from file
- [x] Nexus downloads from `nxm://` links: progress, cancel, MO2's `.meta`; the link goes to
      the open window, or opens the instance of its game
- [x] Show hidden checkbox
- [ ] Query info (Nexus lookup by MD5)
- [x] Context menu: install, visit on Nexus, open file, open meta file,
      reveal in Explorer, delete (one / installed / uninstalled), hide / un-hide (one /
      installed / uninstalled / all)
- [x] Columns: name, size, status, date

### Status bar and log

- [x] Status line
- [x] Log window (View → Log): every message of the run, copy, clear

## Dialogs

### Settings (MO2 tabs)

- [~] General: confirmations, download notifications, center dialogs …
- [x] Theme (look)
- [ ] Mod list: separator colors on scroll bar, display mods installed outside,
      remember filters, collapse on drag, icons on separators, profile-specific collapse
- [x] Paths (instance settings): base, downloads, mods, profiles, overwrite, game
- [ ] Paths: caches directory
- [x] Nexus: API key (OS credential store, or MO2's), account, requests left,
      `nxm://` handler registration
- [ ] Plugins: enable / configure tool plugins
- [ ] Workarounds: force load libraries, lock GUI while running, archive invalidation …
- [ ] Diagnostics: log level, crash dumps

### Executables (editor)

- [x] Add, remove, up, down
- [x] Title, binary, start in, arguments, Steam App ID, create files in mod, hide
- [ ] Reset to the game's defaults
- [ ] Force load libraries
- [ ] Minimize while running

### Profiles

- [x] Create, copy, rename, remove, select
- [x] Profile-specific save games, profile-specific game INI files
- [x] Automatic archive invalidation
- [ ] Transfer saves

### Mod information

- [~] Tabs: conflicts and general (meta) done; text files, INI files, images, optional
  plugins, categories, Nexus info, file tree, previous / next mod missing

### Instances

- [x] Create (game, paths, MO2 import)
- [x] MO2 global instances (`%LOCALAPPDATA%/ModOrganizer`) listed for one-click import;
      games known only to MO2 plugins get a guessed definition to check
- [x] Instance manager: list, rename, game / base locations, delete (folders stay), explore,
      switch; Steam games are listed as candidates, never created unasked

### Install

- [x] Archive install with name guess, replace
- [x] FOMOD installer (extraction progress in the status bar)
- [x] Drop archives on the mod list: installed at the row under the pointer (insertion
      line), at the bottom elsewhere
- [x] Merge / replace / rename choice when the mod exists

## Beyond MO2 (asked for by users)

- [x] Columns of the mod list and the side lists: resize at any border, reorder by
      dragging, show / hide; remembered
- [x] Window place and size remembered; version in the title bar
- [x] UI size (compact, normal, large)
- [x] Translations (JSON with nested keys, typed keys checked at build, English fallback,
      Japanese built in; an edited translation file shows while the program runs; Settings
      exports `locales/custom.json` to start one)
- [x] Side tabs that do not apply to the game are hidden (Plugins without plugins)
- [x] "Use as is" for an MO2 instance: its directories in place, profiles copied
- [x] Data tree: expand / collapse from the context menu, reveal files and folders
- [x] Morrowind: plugins tab from `Morrowind.ini`, load order by file times (also for the
      older games that order plugins by them)
- [x] Conflict jump: ▲ n/m ▼ beside the filter steps through the picked mod's conflicts
- [x] Side tabs can be hidden (right-click the tab bar)
- [x] Links show their URL on hover
- [x] Theme editor in its own window (live preview), background image
- [x] Data folder beside the program or in the user's data folder, moved on request; the
      data exported and imported as JSON
- [x] Install placement rules: Unreal Engine paks to `<Project>/Content/Paks`, DLLs to
      `Binaries/Win64`; loose files of an unknown type are asked about once per game
- [x] Packaging: `cargo xtask dist` ships the x64 / x86 usvfs DLLs and proxies
