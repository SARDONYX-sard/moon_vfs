//! OS independent overlay resolution.
//!
//! A mod manager shows many mod directories as one virtual directory. This crate answers the
//! two questions every part of the manager asks about that view:
//!
//! * which mod provides a virtual file ([`Overlay::winner`]), and
//! * which mods fight over the same files ([`Overlay::conflicts`]), for the conflict flags of the
//!   mod grid.
//!
//! The work is split so that the expensive part runs rarely:
//!
//! 1. [`scan`] reads a mod directory once into a [`ModFiles`] index (I/O, parallel per mod).
//! 2. [`Overlay::resolve`] combines the indexes in priority order (pure CPU, no I/O).
//!
//! Reordering or toggling mods in the grid only repeats step 2, so it stays fast even with
//! thousands of mods. Step 1 is repeated only for mods whose files changed.
//!
//! Nothing here touches a VFS backend or the mod list format: the crate only knows "layers" (a
//! directory and its files), which keeps it testable with plain temporary directories.

pub mod path;
pub mod plan;
pub mod resolve;
pub mod scan;

pub use self::{
    plan::{ExtraKind, ExtraLink, MountPlan, PlannedFile},
    resolve::{ConflictState, LayerConflicts, LayerDir, Overlay, Relation, Slot},
    scan::{FileEntry, HIDDEN_SUFFIX, ModFiles, scan_dir, scan_dirs},
};
