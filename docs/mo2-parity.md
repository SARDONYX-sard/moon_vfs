# MO2 parity checklist

What Mod Organizer 2 offers, where it sits in its UI, and where moon_vfs stands. Taken
from MO2's `mainwindow.ui`, its dialogs (`settingsdialog.ui`, `modinfodialog.ui`,
`profilesdialog.ui`, `editexecutablesdialog.ui`, `instancemanagerdialog.ui`,
`createinstancedialog.ui`) and its context menus (`modlistcontextmenu.cpp`,
`pluginlistcontextmenu.cpp`, `filetree.cpp`, `savestab.cpp`, `downloadlistview.cpp`).

Left out on purpose: Nexus endorsements and MO2's own endorsement prompts, tutorials, MOTD,
the instance-change confirmation.

Legend: `[x]` done, `[~]` partial, `[ ]` missing.

for proposed work and changes to MO2's interactions.

## Main window

### Menu bar

- [x] File: manage instances (Change instance), install mod, exit
- [x] File › Visit Nexus
- [x] Tools: profiles, executables, settings
- [x] Tools › Tool plugins (built-in INI editor and third-party Lua tools)
- [x] View › Toolbar toggle, saved across restarts
- [ ] Status bar toggle deferred. The status bar stays visible.
- [x] View › Menu bar toggle, saved across restarts. Tap Alt or use the status bar menu button to restore it.
- [ ] View: toolbar icon sizes, icons/text/both
- [x] Log button and level selector on the status bar
- [x] Run: the executables
- [x] Help: project page

### Tool bar

- [x] Change instance, refresh, executables, settings
- [x] Install mod button, Nexus button, tools menu button (MO2 order)
- [x] Profiles button
- [x] Executable shortcuts aligned left or right above the run pane (click runs, right-click moves or removes)
- [x] Reorder and hide individual toolbar buttons

### Mod list pane (left)

- [x] Profile combo
- [x] Mod List Actions menu (install, create mod / separator, export CSV, copy another profile's order)
- [x] Header buttons for backup, restore, expand all and collapse all
- [x] Header checkbox to enable or disable visible mods, including matches inside collapsed groups when filtered
- [x] Configurable mod double-click (information by default, open folder, toggle enabled, or no action)
- [x] Open folder button: game, data, My Games, instance, mods, profile, downloads,
      overwrite, home folders
- [x] Mod list backup: save, restore (choose backup), delete
- [x] Active mod counter
- [x] Enabled and total mods of each separator's group, at the right end of its row (not in MO2)
- [x] Overwrite row at the bottom (open, create mod, move content to a mod, clear)
- [x] Send one file or folder of the overwrite to a mod from the Files tab; the last mod is preselected (not in MO2)
- [ ] Category filters panel (tree, And/Or, separators filter, clear, edit categories)
- [ ] Group combo (none, by category, by Nexus id)
- [x] Filter by name (text, wildcards, `re:` regular expression), enabled state and version status
- [x] Columns: enabled, name, conflicts, files, priority, version
- [x] Optional sortable columns: latest version, Nexus ID and notes (right-click a header)
- [x] Flags column with a clickable hidden files icon, sortable by hidden item count
- [x] Optional installation date column using the mod directory creation time, as in MO2
- [x] Optional sortable content and flags columns, hidden by default
- [ ] Columns: category, source game
- [ ] Separator colors on the scroll bar; conflict markers on the scroll bar

### Mod list context menu

- [x] Create empty mod / separator above
- [x] Create empty mod below, separator below
- [x] Create empty mod inside (a separator)
- [x] Install mod above
- [x] Install mod inside (a separator)
- [x] Install mod below
- [x] Rename (in every profile, as MO2), remove (mods, separators, a separator with
      its mods; to the recycle bin or permanently), select / reset color
- [x] Enable / disable selected mods
- [x] With a filter, enable / disable all visible acts on matches even inside collapsed groups
- [x] Send to: top, bottom, priority…, separator…
- [x] Send to: first / last conflict
- [x] Expand all, collapse all
- [x] Collapse others
- [x] Information… opens the mod information dialog (see Mod information below)
- [x] Reinstall mod: from an archive it was installed from before, or another one; merge or replace
- [x] Create backup (`<mod>_backup1`, placed after the mod)
- [x] Unhide all files and folders in selected mods from the top level of both default menus
- [x] Move content to mod (overwrite), picked from a filtered list
- [x] Clear overwrite
- [ ] Change categories, primary category
- [x] Open in Explorer
- [x] Export to CSV
- [ ] Ignore missing data, mark as converted
- [x] Visit on Nexus
- [x] Query Nexus information from the installation archive
- [x] Check all mods for updates from the list header or check selected mods from the row menu.
      Newer versions appear in red.

### Run area (right, top)

- [x] Executables combo with icons, `<Edit...>` entry
- [x] Run button
- [x] Shortcut button: tool bar, desktop, Start menu (`--instance`, `--run` arguments)

### Plugins tab

- [x] List: enabled, name, origin mod, ESM/ESL flags, index, missing masters
- [x] Missing masters and plugins without a file: counted in the status bar, listed in a panel
      above it; a click goes to the plugin (MO2: the notifications button)
- [x] Sort button (LOOT)
- [x] Load order backup: save, restore
- [x] Active plugin counter
- [x] Plugins of the mods selected in the mod list are highlighted, without scrolling
- [x] Tooltip: origin, author, description, masters (loaded or missing), ESL / ESM
- [x] Context menu: enable / disable selected and all, send to top / bottom, open origin
      in Explorer, select origin mod
- [x] Lock or unlock plugin priorities per profile, including MO2 `lockedorder.txt` import and export
- [x] Context menu: send to a numeric priority, open the origin mod's information
- [x] Columns: priority and load order index, including light plugins
- [x] INI, BSA and BA2 in the Flags column, with associated filenames in the tooltip

### Archives tab

- [x] BSA / BA2 of the game and the mods, the providing mod, the plugin that loads each
- [ ] Archives the game INI lists (shown as not loaded by a plugin)

### Data tab

- [x] Virtual file tree with the origin of each file, refresh, filter
- [x] Show only conflicts, include the game's own files in the real data view
- [x] Context menu: open, reveal in Explorer, open the winning mod's information, hide a file
- [x] Expand / collapse all from the header and individual subtrees from the context menu
- [x] Export the tree to text with file origins, including collapsed folders and respecting filters
- [x] Show files from BSA and BA2 archives in Data (optional, read-only, includes archives without a matching plugin)
- [ ] Show hidden files and un-hide them here (available in Mod Files)
- [x] Add the winning executable from Data with its working directory and launch arguments
- [ ] Open with VFS, execute, execute with VFS, preview

### Saves tab

- [x] Save list (character, level, location, local date and time, screenshot tooltip)
- [x] Sortable plugin status for supported saves, checking regular and light plugins
- [x] Missing plugins of a save (tooltip), "Fix enabled mods…" (a providing mod per plugin)
- [x] Delete (recycle bin)

### Downloads tab

- [x] List, install / reinstall, refresh, filter, open folder, install from file
- [x] Nexus downloads from `nxm://` links: progress, cancel, MO2's `.meta`; the link goes to
      the open window, or opens the instance of its game
- [x] Show hidden checkbox
- [x] Query info (Nexus lookup by MD5)
- [x] Context menu: install, visit on Nexus, open file, open meta file,
      reveal in Explorer, delete (one / installed / uninstalled), hide / un-hide (one /
      installed / uninstalled / all)
- [x] Columns: name, size, status, date

### Status bar and log

- [x] Status line
- [x] Separate resizable log window with level filtering, copy and clear
- [x] Changing the level filters current history and applies to new application log file entries
- [x] USVFS uses the selected capture level on the next launch
- [x] Live USVFS messages in the log window and daily files when the DLL supports logging

## Dialogs

### Settings (MO2 tabs)

- [x] General: language, window appearance, Vim navigation
- [ ] General: confirmation preferences, download notifications, center dialogs
- [x] Theme (look)
- [x] Mod list: filters saved in view settings, collapsed separators remembered per profile
- [~] External mods: imported MO2 foreign entries are shown, automatic discovery is missing
- [ ] Mod list options: toggle filter persistence, collapse on drag, icons on separators
- [x] Paths (instance settings): base, downloads, mods, profiles, overwrite, game
- [ ] Paths: caches directory
- [x] Nexus: API key (OS credential store, or MO2's), account, requests left,
      `nxm://` handler registration
- [x] Plugins: enable, disable, configure and reload Lua plugins
- [ ] Workarounds settings: lock GUI while running, archive invalidation
- [x] Diagnostics: persistent log level (Debug, Info, Warning, Error)
- [ ] Diagnostics: crash dumps

### Executables (editor)

- [x] Add, remove, up, down, drag to reorder with edge scrolling
- [x] Title, binary, start in, arguments, Steam App ID, create files in mod, hide
- [x] Keep the files of other mods: what the program changes goes to copies in the output mod
      (not in MO2; needs a DLL with `LINKFLAG_COPYONWRITE`)
- [x] Changes are saved by themselves, Revert undoes those since the window opened (MO2: OK, Apply)
- [ ] Reset to the game's defaults
- [x] Force load libraries: per program and profile in the editor, on top of the game definition's
- [x] Minimize after a successful launch and restore on exit (per executable, off by default)

### Profiles

- [x] Create, copy, rename, remove, select
- [x] Profile-specific save games, profile-specific game INI files
- [~] Automatic archive invalidation: import and store the option, game-side application pending
- [x] Copy or move character saves and co-saves between shared and profile folders, with optional replacement

### Mod information

- [x] Hidden files tab with path filter and per-item unhide, including disabled mods

- [x] Conflicts (open, reveal, go to winner) and General (metadata)
- [x] Previous / next mod in visible grid order
- [x] Nexus tab with local metadata, page link and on-demand version, author and summary
- [x] Optional File tree tab (enable from the tab menu), with its own layout, search and file actions
- [x] Delete a file or folder of a mod or of the overwrite in Mod Files, to the recycle bin or for good
- [x] Read-only text, INI and image previews from file menus in Conflicts, Hidden files and File tree
- [x] Text preview with encoding detection and override, line numbers, search, minimap and INI/XML/JSON highlighting, with the plain or Vim keys of the INI editor
- [ ] Tabs: optional plugins, categories

### Instances

- [x] Create (game, paths, MO2 import)
- [x] MO2 global instances (`%LOCALAPPDATA%/ModOrganizer`) listed for one-click import;
      games known only to MO2 plugins get a guessed definition to check
- [x] Instance manager: list, rename, game / base locations, delete (folders stay
      unless picked: mods, profiles, overwrite, downloads), explore, switch; Steam games are listed as candidates, never created unasked

### Install

- [x] Archive install with name guess, replace
- [x] FOMOD installer (extraction progress in the status bar)
- [x] Drop archives on the mod list: installed at the row under the pointer (insertion
      line), at the bottom elsewhere
- [x] Merge / replace / rename choice when the mod exists

## Beyond MO2 (asked for by users)

- [x] Customize mod context menus with submenus, quick actions and drag-and-drop
- [x] Drag near the top or bottom to scroll the mod list, plugin list or menu contents
- [x] Columns of the mod list and the side lists: resize at any border, reorder by
      dragging, show / hide; remembered
- [x] Window place and size remembered; version in the title bar
- [x] UI size (compact, normal, large)
- [x] Translations (JSON with nested keys, typed keys checked at build, English fallback,
      Japanese built in; an edited translation file shows while the program runs; Settings
      exports `locales/custom.json` to start one)
- [x] Side tabs that do not apply to the game are hidden (Plugins without plugins)
- [x] "Use as is" for an MO2 instance: its directories in place, profiles copied
- [x] Alt+click to open folders or reveal files in Explorer across mod and file lists
- [x] Ctrl+A selects filtered rows in Mods and Plugins. In Data, Mod Files, Archives,
      Saves and Downloads, Ctrl+A then Ctrl+C copies the listed paths or names.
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
