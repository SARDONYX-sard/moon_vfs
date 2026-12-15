// SPDX-License-Identifier: GPL-3.0-or-later

//! Mod loader (Reloaded-II, Flagrum) work in the background.

use moon_core::{Session, session::FlagrumRun};
use moon_overlay::Overlay;

use super::{Done, Jobs};

impl Jobs {
    /// Take the open game's mods from its mod loader (see `Session::import_reloaded`,
    /// `Session::import_flagrum`): thousands of files are linked, so not on the UI thread.
    pub(crate) fn import_from_loader(&mut self, mut session: Session) {
        self.spawn("loader-import", move || {
            let result =
                if session.instance.game.flagrum { session.import_flagrum() } else { session.import_reloaded() };
            Done::LoaderImported(Box::new(session), result.map_err(|e| e.to_string()))
        });
    }
}

/// The overlay to mount: for a Flagrum game, its mods built first (in the launch job: the
/// build can take seconds), with what could not be built added to `notes`; else `overlay`.
pub(super) fn build_flagrum(
    run: Option<&FlagrumRun>,
    overlay: Overlay,
    notes: &mut Vec<String>,
) -> Result<Overlay, String> {
    let Some(run) = run else { return Ok(overlay) };
    let (built, skipped) = run.build()?;
    notes.extend(skipped);
    Ok(built)
}
