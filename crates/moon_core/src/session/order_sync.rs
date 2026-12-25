//! Profiles that follow another profile's mod order (`ProfileSettings::follows`): when the
//! followed profile's order changes, the follower is reordered the same way, keeping its own
//! checks. Followers of a follower are reached too; a loop stops at the first profile seen
//! twice. Also the one-off "order like another profile".
//!
//! Spread on save, only when the order changed since the last spread: a toggle saves too,
//! and reading every profile's settings for it would be wasted work.

use std::{
    hash::{Hash as _, Hasher as _},
    sync::atomic::Ordering,
};

use rustc_hash::{FxHashSet, FxHasher};

use super::Session;
use crate::{Instance, ModList, error::Result, instance::ProfileSettings};

/// The order of a list, enabled states left out.
fn order_hash(list: &ModList) -> u64 {
    let (mut h, mut name) = (FxHasher::default(), String::new());
    for e in list.entries() {
        e.kind.hash(&mut h);
        crate::plugins::lower(&e.name, &mut name).hash(&mut h);
    }
    h.finish()
}

/// Give `list` (the order of profile `from`) to the profiles following `from`, then theirs to
/// their followers. `seen` holds the profiles not to touch: the open one (its list lives in
/// the session) and those already reordered.
fn spread(
    instance: &Instance,
    all: &[(String, ProfileSettings)],
    from: &str,
    list: &ModList,
    seen: &mut FxHashSet<String>,
) -> Result<()> {
    for (name, settings) in all {
        if settings.follows() != Some(from) || !seen.insert(name.clone()) {
            continue;
        }
        let mut follower = instance.load_profile(name)?;
        if follower.mods.order_like(list) {
            follower.save()?;
        }
        spread(instance, all, name, &follower.mods, seen)?;
    }
    Ok(())
}

impl Session {
    /// The current order counts as spread (a freshly opened profile).
    pub(super) fn mark_order_synced(&self) {
        self.synced_order.store(order_hash(self.mods()), Ordering::Relaxed);
    }

    /// Give the open profile's order to the profiles that follow it; `force` also when the
    /// order did not change.
    ///
    /// # Errors
    /// Fails on a store error; profiles before the failing one are already reordered.
    pub fn sync_order(&self, force: bool) -> Result<()> {
        let hash = order_hash(self.mods());
        if self.synced_order.swap(hash, Ordering::Relaxed) == hash && !force {
            return Ok(());
        }
        let all = self.instance.all_profile_settings()?;
        let mut seen = FxHashSet::from_iter([self.profile.name.clone()]);
        spread(&self.instance, &all, &self.profile.name, self.mods(), &mut seen)
    }

    /// Profile `name` started following (or changed whom it follows): it takes that order
    /// now, not at the next move there, and hands it on to its own followers.
    ///
    /// # Errors
    /// Fails when a profile cannot be read or saved.
    pub fn follow_now(&mut self, name: &str) -> Result<()> {
        let Some(from) = self.instance.profile_settings(name)?.follows().map(str::to_owned) else {
            return Ok(());
        };
        if name == self.profile.name {
            // In the session, so the grid shows it; saving spreads it on.
            return self.order_like_profile(&from).map(drop);
        }
        let mut follower = self.instance.load_profile(name)?;
        let moved = if from == self.profile.name {
            follower.mods.order_like(self.mods())
        } else {
            follower.mods.order_like(&self.instance.load_profile(&from)?.mods)
        };
        if moved {
            follower.save()?;
        }
        let all = self.instance.all_profile_settings()?;
        let mut seen = FxHashSet::from_iter([self.profile.name.clone(), name.to_owned()]);
        spread(&self.instance, &all, name, &follower.mods, &mut seen)
    }

    /// Every profile but `from` follows `from` from now on, and takes its order now (the
    /// "all profiles" choice).
    ///
    /// # Errors
    /// Fails when a profile cannot be read or saved.
    pub fn all_follow(&mut self, from: &str) -> Result<()> {
        let instance = &self.instance;
        for name in instance.profile_names()? {
            if name != from {
                let mut settings = instance.profile_settings(&name)?;
                settings.sync_order = true;
                settings.order_from = Some(from.to_owned());
                instance.save_profile_settings(&name, &settings)?;
            }
        }
        if self.profile.name != from {
            self.order_like_profile(from)?;
        }
        let source = if self.profile.name == from { None } else { Some(self.instance.load_profile(from)?) };
        let list = source.as_ref().map_or(self.mods(), |p| &p.mods);
        let all = self.instance.all_profile_settings()?;
        let mut seen = FxHashSet::from_iter([self.profile.name.clone(), from.to_owned()]);
        spread(&self.instance, &all, from, list, &mut seen)
    }

    /// Reorder the open profile like profile `name`, keeping the checks; then save (which
    /// spreads it to its followers). Returns whether anything moved.
    ///
    /// # Errors
    /// Fails when the profile cannot be read or the list saved.
    pub fn order_like_profile(&mut self, name: &str) -> Result<bool> {
        let other = self.instance.load_profile(name)?;
        let moved = self.edit(|list| list.order_like(&other.mods));
        if moved {
            self.save()?;
        }
        Ok(moved)
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        AppHome, GameRegistry, Instance, InstanceConfig, ModKind, ModList, Session, instance::ProfileSettings,
    };

    fn names(list: &ModList) -> Vec<(String, bool)> {
        list.entries().iter().map(|e| (e.name.clone(), e.enabled)).collect()
    }

    #[test]
    fn order_like_keeps_checks_and_places_unknown_entries_after_their_neighbor() {
        let mut mine = ModList::new();
        for (n, on) in [("a", true), ("b", false), ("x", true), ("c", true)] {
            mine.push(n, on, ModKind::Regular);
        }
        let mut other = ModList::new();
        for n in ["C", "a", "b"] {
            other.push(n, false, ModKind::Regular);
        }
        assert!(mine.order_like(&other));
        // x followed b: it stays after b.
        let want = [("c", true), ("a", true), ("b", false), ("x", true)];
        assert_eq!(names(&mine), want.map(|(n, on)| (n.to_owned(), on)));
        assert!(!mine.order_like(&other), "already in order");
    }

    /// An instance with mods `a`, `b` and profiles of the given lists.
    fn setup(tmp: &std::path::Path, profiles: &[(&str, &[(&str, bool)])]) -> Instance {
        let home = AppHome::open(tmp.join(".moon_vfs")).unwrap();
        let config = InstanceConfig::new("skyrimse", tmp.join("game"));
        let instance = Instance::create(&home, &GameRegistry::default(), "I", config).unwrap();
        for m in ["a", "b"] {
            std::fs::create_dir_all(instance.mods_dir().join(m)).unwrap();
        }
        for (name, list) in profiles {
            let mut mods = ModList::new();
            for &(n, on) in *list {
                mods.push(n, on, ModKind::Regular);
            }
            instance.create_profile(name, mods).unwrap();
        }
        instance
    }

    fn follow(from: &str) -> ProfileSettings {
        ProfileSettings { sync_order: true, order_from: Some(from.to_owned()), ..ProfileSettings::default() }
    }

    fn pairs(list: &[(&str, bool)]) -> Vec<(String, bool)> {
        list.iter().map(|&(n, on)| (n.to_owned(), on)).collect()
    }

    #[test]
    fn a_move_reaches_followers_and_their_followers_only() {
        let tmp = tempfile::tempdir().unwrap();
        let ab: &[(&str, bool)] = &[("a", true), ("b", false)];
        let instance = setup(tmp.path(), &[("P", ab), ("Q", ab), ("R", ab), ("S", ab)]);
        // Q follows P, R follows Q (a chain), S follows nobody; P follows R (a loop).
        instance.save_profile_settings("Q", &follow("P")).unwrap();
        instance.save_profile_settings("R", &follow("Q")).unwrap();
        instance.save_profile_settings("P", &follow("R")).unwrap();

        let mut session = Session::open(instance.clone(), "P").unwrap();
        session.edit(|l| {
            let a = l.find("a").unwrap().id;
            l.move_to(&[a], 1)
        });
        session.save().unwrap();

        let order = |p: &str| names(&instance.load_profile(p).unwrap().mods);
        assert_eq!(order("Q"), pairs(&[("b", false), ("a", true)]));
        assert_eq!(order("R"), pairs(&[("b", false), ("a", true)]), "follower of a follower");
        assert_eq!(order("S"), pairs(ab), "S follows nobody");
    }

    #[test]
    fn following_takes_the_order_at_once_and_all_follow_one() {
        let tmp = tempfile::tempdir().unwrap();
        let ab: &[(&str, bool)] = &[("a", true), ("b", true)];
        let ba: &[(&str, bool)] = &[("b", false), ("a", false)];
        let instance = setup(tmp.path(), &[("P", ab), ("Q", ab), ("R", ba)]);
        let order = |p: &str| names(&instance.load_profile(p).unwrap().mods);

        // P is open; Q starts following R (neither open): Q takes R's order, P stays.
        let mut session = Session::open(instance.clone(), "P").unwrap();
        instance.save_profile_settings("Q", &follow("R")).unwrap();
        session.follow_now("Q").unwrap();
        assert_eq!(order("Q"), pairs(&[("b", true), ("a", true)]));
        assert_eq!(names(session.mods()), pairs(ab));

        // The open profile itself starts following: the session's list changes.
        instance.save_profile_settings("P", &follow("R")).unwrap();
        session.follow_now("P").unwrap();
        assert_eq!(names(session.mods()), pairs(&[("b", true), ("a", true)]));

        // "All profiles" follow Q.
        session.all_follow("Q").unwrap();
        for p in ["P", "R"] {
            assert_eq!(instance.profile_settings(p).unwrap().follows(), Some("Q"));
        }
        assert_eq!(instance.profile_settings("Q").unwrap().follows(), Some("R"), "Q keeps its own choice");
    }

    #[test]
    fn rename_copy_and_delete_carry_the_settings_and_the_references() {
        let tmp = tempfile::tempdir().unwrap();
        let ab: &[(&str, bool)] = &[("a", true), ("b", true)];
        let mut instance = setup(tmp.path(), &[("P", ab), ("Q", ab)]);
        instance.save_profile_settings("Q", &follow("P")).unwrap();

        instance.rename_profile("P", "P2").unwrap();
        assert_eq!(instance.profile_settings("Q").unwrap().follows(), Some("P2"), "follows the new name");
        instance.rename_profile("Q", "Q2").unwrap();
        assert_eq!(instance.profile_settings("Q2").unwrap().follows(), Some("P2"));
        assert_eq!(instance.profile_settings("Q").unwrap(), ProfileSettings::default(), "old name forgotten");
        instance.copy_profile("Q2", "Q3").unwrap();
        assert_eq!(instance.profile_settings("Q3").unwrap().follows(), Some("P2"));

        instance.remove_profile("P2").unwrap();
        assert_eq!(instance.profile_settings("Q2").unwrap().follows(), None, "its source is gone");
    }
}
