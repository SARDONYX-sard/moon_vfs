// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Reloaded-II (GPL-3.0, https://github.com/Reloaded-Project/Reloaded-II):
// - source/Reloaded.Mod.Loader.Bootstrapper/dllmain.cpp (what the bootstrapper does when loaded)
// - source/Reloaded.Mod.Loader.Bootstrapper/CoreCLR.cpp (starting .NET through hostfxr)
// - source/Reloaded.Mod.Loader.Bootstrapper/LoaderConfig.cpp (where the loader is)
// - source/Reloaded.Mod.Shared/EntryPointParameters.cs (what `Initialize` is given)

//! A bootstrapper for Reloaded-II's mod loader, written in Rust.
//!
//! Loaded into a game (by the VFS's force-load, or as an ASI plugin), it starts the .NET
//! runtime through `hostfxr` and calls `Reloaded.Mod.Loader.EntryPoint.Initialize` in
//! `Reloaded.Mod.Loader.dll`, as Reloaded-II's C++ bootstrapper does. The loader is the one
//! next to this DLL (shipped with moon_vfs); else the one Reloaded-II's `ReloadedII.json`
//! names.
//!
//! Unlike Reloaded-II's launcher, nothing keeps the game suspended while the loader starts
//! mods. So the game's entry point is held instead (see `gate` in the Windows part): its main
//! thread waits for the loader before the game's own code runs, as it would under the launcher.

pub mod paths;

#[cfg(windows)]
mod win;

#[cfg(windows)]
pub use win::InitializeASI;
