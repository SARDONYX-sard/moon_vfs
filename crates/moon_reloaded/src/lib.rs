// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Reloaded-II (GPL-3.0, https://github.com/Reloaded-Project/Reloaded-II):
// - source/Reloaded.Mod.Loader.IO/Paths.cs (where the loader keeps its configuration)
// - source/Reloaded.Mod.Loader/Loader.cs (how the loader picks the program's mods)

//! [Reloaded-II](https://github.com/Reloaded-Project/Reloaded-II) support: the mod loader of
//! Persona 3 Reload, Persona 5 Royal, Final Fantasy XVI and many more.
//!
//! Reloaded-II's own loader (`Reloaded.Mod.Loader.dll`, a .NET runtime injected into the game
//! by its bootstrapper) still loads the mods; this crate is what a mod manager needs around it
//! so the mods can live in the manager's VFS instead of Reloaded-II's `Mods` folder:
//!
//! * [`loader`]: `%APPDATA%/Reloaded-Mod-Loader-II/ReloadedII.json`, which names the `Mods`
//!   and `Apps` folders the loader reads. The VFS shows the enabled mods in that `Mods`
//!   folder, each in a folder of its own.
//! * [`mod_config`]: a mod's `ModConfig.json` (its id and dependencies), parsed borrowing from
//!   the file's bytes.
//! * [`discover`]: finding `ModConfig.json` files the way the loader does.
//! * [`order`]: the load order: duplicates dropped, dependencies first (the loader's sort).
//! * [`app_config`]: the program's `AppConfig.json`, whose `EnabledMods` is rewritten for a
//!   run with the manager's order; every other setting is kept.
//! * [`bootstrap`]: whether the bootstrapper that injects the loader is deployed for the game.
//! * [`bundle`]: the loader shipped with moon_vfs (its own Rust bootstrapper), used when
//!   present, so Reloaded-II need not be installed.
//! * [`runtime`]: the .NET runtime the loader needs, and its installer.
//! * [`gamebanana`]: browsing and downloading a game's mods on GameBanana, as Reloaded-II's
//!   "Download Mods" does.
//! * [`import`]: taking a game's mods out of Reloaded-II's own mods folder.
//!
//! Nothing here launches a program or mounts files: the caller does, which keeps the crate
//! testable with plain temporary folders.

pub mod app_config;
pub mod bootstrap;
pub mod bundle;
pub mod curseforge;
pub mod discover;
pub mod gamebanana;
pub mod import;
pub mod loader;
pub mod mod_config;
pub mod order;
pub mod runtime;
pub mod settings;
mod text;

pub use self::{
    loader::LoaderConfig,
    mod_config::ModConfig,
    order::{LoadOrder, load_order},
    text::{Text, fold as fold_id},
};
