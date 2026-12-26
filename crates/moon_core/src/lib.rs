//! The mod manager's model, independent of any UI or VFS backend.
//!
//! * [`home`]: the portable manager directory (`<exe dir>/.moon_vfs`).
//! * [`game`]: which games are supported and where their data directory is.
//! * [`instance`]: one game setup (its mods, profiles, overwrite may live on other drives).
//! * [`mod_list`]: the priority-ordered mod list of a profile and the edits the grid makes.
//! * [`mo2`]: import from and export to Mod Organizer 2.
//! * [`session`]: an opened profile with its scanned mods and resolved overlay.
//!
//! The CLI and the GUI are thin layers over this crate, so every behaviour is testable here
//! without a window.

pub mod disposal;
pub mod error;
pub mod file_path;
pub mod game;
pub mod home;
pub mod home_mode;
pub mod install;
pub mod instance;
pub mod mo2;
pub mod mod_edit;
pub mod mod_list;
pub mod mod_meta;
pub mod parless;
pub mod plugins;
pub mod session;
pub mod version;

pub use self::{
    disposal::Disposal,
    error::{Error, Result},
    game::{GameDef, GameRegistry},
    home::AppHome,
    instance::{Instance, InstanceConfig, InstanceMode, ModMenuItem, Profile},
    mod_list::{ModEntry, ModId, ModKind, ModList, Side},
    mod_meta::ModMeta,
    session::{Archive, BackupKind, MasterState, Problem, Session, backup_label, copy_dir, utc_label},
};
/// Flagrum support, for the layers that launch Final Fantasy XV.
pub use moon_flagrum;
/// Reloaded-II support, for the layers that launch its games.
pub use moon_reloaded;
