//! VFS backends: how the resolved overlay reaches a game.
//!
//! Two strategies, behind one [`Backend`] trait so the UI does not care which runs:
//!
//! * [`usvfs::UsvfsBackend`] (Windows): loads a DLL with the usvfs ABI (SARDONYX-sard/vfs, or
//!   MO2's own usvfs) and starts the game hooked. Nothing is written into the game directory;
//!   each launch sees the current order. Loaded at run time instead of linked, because the hook
//!   DLL must exist as a file that is injected into the game process anyway, and so the user can
//!   swap implementations without rebuilding the manager.
//! * [`link::LinkBackend`] (every OS): places hard links (or symlinks / copies) of the winning
//!   files into the game directory and records what it did so it can be undone exactly. The
//!   portable fallback for Linux, macOS and games that hooks cannot reach.

pub mod early;
mod error;
mod launch;
pub mod link;
pub mod root;
mod tune;
#[cfg(windows)]
pub mod usvfs;

use std::{ffi::OsString, path::PathBuf};

use moon_overlay::{MountPlan, Overlay};

pub use self::{
    error::{Error, Result},
    launch::{Descendants, Running},
    launch::{terminate_tree, wait_any},
    tune::{Priority, tune},
};

/// A program to start with the overlay visible.
#[derive(Debug, Clone, Default)]
pub struct LaunchSpec {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// Working directory; `None` = the program's directory (what games expect).
    pub cwd: Option<PathBuf>,
    /// Environment variables set for the program, on top of the inherited ones.
    pub env: Vec<(OsString, OsString)>,
}

impl LaunchSpec {
    /// The working directory to use.
    pub fn working_dir(&self) -> Option<PathBuf> {
        self.cwd.clone().or_else(|| self.program.parent().map(PathBuf::from))
    }
}

/// A way to show a [`MountPlan`] to a game.
pub trait Backend: std::fmt::Debug {
    /// Short name for logs and settings (`usvfs`, `link`).
    fn name(&self) -> &'static str;

    /// Make the plan visible. `overlay` must be resolved from `plan.all_layers()`; backends that
    /// resolve by themselves (usvfs) ignore it.
    ///
    /// # Errors
    /// Fails when the backend cannot apply the plan; it then leaves no partial state behind that
    /// [`Backend::unmount`] could not remove.
    fn mount(&mut self, plan: &MountPlan, overlay: &Overlay) -> Result<()>;

    /// Start a program that sees the mounted plan.
    ///
    /// # Errors
    /// Fails when the process cannot be started.
    fn launch(&mut self, spec: &LaunchSpec) -> Result<Running>;

    /// Remove what [`Backend::mount`] did.
    ///
    /// # Errors
    /// Fails when the backend's state cannot be cleaned up.
    fn unmount(&mut self) -> Result<()>;

    /// Processes that see the mounted plan now, besides ours (usvfs knows every process it
    /// hooked: a launcher's game started as its child is one). Empty when the backend cannot
    /// tell; links need no process to stay alive.
    fn hooked_processes(&self) -> Vec<u32> {
        Vec::new()
    }

    /// Have every process named `process` load `libraries` once it is hooked, before its own
    /// code runs (MO2's "force load libraries"). Paths may be virtual. `false` when the
    /// backend cannot: the caller then has to make them real files.
    fn force_load(&mut self, _process: &std::ffi::OsStr, _libraries: &[std::path::PathBuf]) -> bool {
        false
    }
}
