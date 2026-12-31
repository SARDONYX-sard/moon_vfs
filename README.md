# moon_vfs

<div align="center">
  <a href="https://github.com/SARDONYX-sard/moon_vfs/releases">
    <img src="./assets/icon.svg" alt="moon_vfs" width="160"/>
  </a>

  <p>
    <a href="https://github.com/SARDONYX-sard/moon_vfs/releases/latest">
      <img src="https://img.shields.io/github/v/release/SARDONYX-sard/moon_vfs?style=flat-square" alt="Latest Release">
    </a>
    <a href="https://opensource.org/licenses/GPL-3.0">
      <img src="https://img.shields.io/badge/License-GPLv3-blue.svg?style=flat-square" alt="License: GPL v3">
    </a>
  </p>
</div>

A fast, portable mod manager with a virtual file system, in the spirit of
[Mod Organizer 2](https://github.com/ModOrganizer2/modorganizer), written in Rust.

## Features

- Keep mods in separate folders and merge them for the game.
- Drag mods to set priority, filter the list and inspect file conflicts.
- Auto-detect supported games registered with Steam, MO2 or Reloaded-II, or choose any game folder.
- View the mode of each instance (MO2, Reloaded-II, Flagrum or Parless) in the instance manager.
- Update mods from Nexus Mods: replace or merge, with the old version in the recycle bin.
- Import and export Mod Organizer 2 instances.
- Customize menus and themes, and extend the app with Lua plugins.

## Steam on Windows

Select **Steam (link deployment)** in Settings to launch the registered
game through Steam with its active account and launch options. Mods are
temporarily placed in the installation. The default uses hard links and
falls back to copying when linking fails, including across volumes.

Automatic, usvfs and Links still launch executables directly. Use these for
tools such as SKSE or custom launch arguments. Choose usvfs for profile-local
INIs and saves or DLL injection.

## Data layout

```text
<exe dir>/.moon_vfs/
  moon_vfs.db       instances, profiles, games made in the GUI, settings (SQLite)
  games.toml        hand-written game definitions to share (optional)
  themes/*.toml     hand-written themes (optional)
  cache/            what can be made again, such as program icons (may be deleted)
  instances/<name>/ default place of an instance's mods, overwrite and downloads
```

## Documentation

- [Lua plugins](docs/plugin.md)
- [Development](docs/dev.md)

## License

GPL-3.0-or-later. `moon_store` is MIT OR Apache-2.0.

Files written with reference to other projects carry an SPDX header naming them:

- [Mod Organizer 2](https://github.com/ModOrganizer2/modorganizer) (GPL-3.0): MO2 file formats.
- [usvfs](https://github.com/ModOrganizer2/usvfs) (GPL-3.0): the usvfs ABI.
