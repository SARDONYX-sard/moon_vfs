// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Flagrum (GPL-3.0, https://github.com/Kizari/Flagrum):
// - src/Flagrum.Application/Features/ModManager/Services/FFXVModManager.cs (how mods are applied)

//! [Flagrum](https://github.com/Kizari/Flagrum) support: the mod manager of Final Fantasy XV
//! Windows Edition.
//!
//! Flagrum applies a mod by writing archives into the game's `datas` folder: a patch archive
//! per game archive the mod changes (listed in a patch index the game reads), the mod's own
//! archives and loose files. This crate does that build itself, into a folder of its own that
//! the VFS mounts over `datas`; the game folder stays untouched, and Flagrum's program is not
//! needed:
//!
//! * [`project`]: a mod's `project.fproj` (zstd + MemoryPack).
//! * [`fragment`]: its files (`.ffg`), already compressed the way the archive stores them.
//! * [`earc`]: the archives, read and written.
//! * [`build`]: the enabled mods built into patch archives, patch indexes and loose files.
//! * [`root`] / [`import`]: Flagrum's own folder and taking its mods.
//! * [`fmod`]: a mod package (`.fmod`), as shared on mod sites, unpacked into a mod folder.

pub mod build;
pub mod common_all;
pub mod earc;
pub mod fmod;
pub mod fragment;
pub mod hash;
pub mod import;
pub mod pack;
pub mod project;
pub mod root;

pub use build::{ModDir, Report, build, stamp};
pub use pack::Guid;
pub use project::{PROJECT_FILE, Project};
pub use root::FlagrumDir;
