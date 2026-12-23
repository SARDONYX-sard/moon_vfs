// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;

use super::Session;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportProgress {
    Planning,
    Linking { done: usize, total: usize, name: String },
    Rescanning { done: usize, total: usize },
}

impl Session {
    pub(super) fn import_loader_plan(
        &mut self,
        plan: impl Iterator<Item = (String, PathBuf, bool)>,
        mut progress: impl FnMut(ImportProgress),
    ) -> crate::Result<usize> {
        // Match ModList::find, including collisions between folders in this plan.
        let mut seen = rustc_hash::FxHashSet::default();
        let pending: Vec<_> = plan
            .filter(|(name, _, _)| seen.insert(name.to_ascii_lowercase()) && self.profile.mods.find(name).is_none())
            .collect();
        let total = pending.len();
        let mods_dir = self.instance.mods_dir();
        let mut done = 0;
        let mut result = Ok(());
        for (name, dir, enabled) in pending {
            progress(ImportProgress::Linking { done, total, name: name.clone() });
            if let Err(e) = moon_reloaded::import::link_tree(&dir, &mods_dir.join(&name)) {
                result = Err(crate::Error::Invalid(format!("{}: {e}", dir.display())));
                break;
            }
            self.profile.mods.push(&name, enabled, crate::ModKind::Regular);
            done = done.saturating_add(1);
        }
        if done > 0 {
            progress(ImportProgress::Rescanning { done, total });
            self.save()?;
            self.rescan_all();
        }
        result.map(|()| done)
    }
}
