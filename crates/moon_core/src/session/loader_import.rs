// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;

use moon_archive::Step;

use super::Session;

/// How far an import from a mod loader is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportProgress {
    /// The mods are linked into the instance, counted as [`Step::files`].
    Linking(Step),
    /// All mods are read again (see [`Session::rescan_all_with`]).
    Rescanning(Step),
}

impl Session {
    pub(super) fn import_loader_plan(
        &mut self,
        plan: impl Iterator<Item = (String, PathBuf, bool)>,
        progress: &(dyn Fn(ImportProgress) + Sync),
    ) -> crate::Result<usize> {
        // Match ModList::find, including collisions between folders in this plan.
        let mut seen = rustc_hash::FxHashSet::default();
        let pending: Vec<_> = plan
            .filter(|(name, _, _)| seen.insert(name.to_ascii_lowercase()) && self.profile.mods.find(name).is_none())
            .collect();
        let mods_dir = self.instance.mods_dir();
        let mut done = 0_usize;
        let mut step = Step { total_files: pending.len() as u64, ..Step::default() };
        if !pending.is_empty() {
            progress(ImportProgress::Linking(step));
        }
        let mut result = Ok(());
        for (name, dir, enabled) in pending {
            if let Err(e) = moon_reloaded::import::link_tree(&dir, &mods_dir.join(&name)) {
                result = Err(crate::Error::Invalid(format!("{}: {e}", dir.display())));
                break;
            }
            self.profile.mods.push(&name, enabled, crate::ModKind::Regular);
            done = done.saturating_add(1);
            step.files = step.files.saturating_add(1);
            progress(ImportProgress::Linking(step));
        }
        if done > 0 {
            self.save()?;
            self.rescan_all_with(&|step| progress(ImportProgress::Rescanning(step)));
        }
        result.map(|()| done)
    }
}
