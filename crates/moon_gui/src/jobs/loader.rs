// SPDX-License-Identifier: GPL-3.0-or-later

//! Mod loader (Reloaded-II, Flagrum) work in the background.

use std::sync::{Mutex, PoisonError};

use moon_core::{
    Session,
    session::{FlagrumRun, ImportProgress},
};
use moon_i18n::{k, t};
use moon_overlay::Overlay;

use super::{Done, Jobs, Unit};

impl Jobs {
    /// Take the open game's mods from its mod loader (see `Session::import_reloaded`,
    /// `Session::import_flagrum`): thousands of files are linked, so not on the UI thread.
    pub(crate) fn import_from_loader(&mut self, mut session: Session) {
        let mut stages = self.stages();
        stages.next(t(k::status::IMPORT_PLANNING).to_owned());
        self.spawn("loader-import", move || {
            // The scan reports from several threads.
            let stages = Mutex::new((stages, ""));
            let report = |progress| {
                let (text, step) = match progress {
                    ImportProgress::Linking(step) => (t(k::status::IMPORT_LINKING), step),
                    ImportProgress::Rescanning(step) => (t(k::status::IMPORT_RESCAN), step),
                };
                let (stages, now) = &mut *stages.lock().unwrap_or_else(PoisonError::into_inner);
                if *now != text {
                    *now = text;
                    stages.next_counting(text.to_owned(), Unit::Mods);
                }
                stages.progress()(step);
            };
            let result = if session.instance.game.flagrum {
                session.import_flagrum_with_progress(&report)
            } else {
                session.import_reloaded_with_progress(&report)
            };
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
