//! The priority-ordered mod list of a profile.
//!
//! Priority is the position: index 0 is the lowest priority, the last entry wins conflicts. This
//! is MO2's model too, which keeps import/export a plain reordering of lines.
//!
//! Entries get a [`ModId`] that stays the same while the list is edited. The grid refers to rows
//! by id, not by index, because an index changes with every drag while a selection or a drag in
//! progress must keep pointing at the same mods.

mod ops;

use std::borrow::Cow;

use rustc_hash::{FxHashMap, FxHashSet};

pub use self::ops::Side;

/// Stable identity of an entry within one loaded [`ModList`]. Not persisted: ids are assigned
/// again when the list is loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ModId(pub u32);

/// What an entry stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ModKind {
    /// A directory in the instance's mods directory.
    Regular,
    /// A visual group header. Stored as an empty `<name>_separator` directory, as in MO2, so the
    /// mods directory stays usable by MO2.
    Separator,
    /// Content the manager does not own (DLC, files installed by hand). Always active and not a
    /// layer of the overlay; listed only so the user sees it (MO2's `*` lines).
    Foreign,
}

/// One row of the mod list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModEntry {
    pub id: ModId,
    /// Directory name below the mods directory; for separators without the `_separator` suffix.
    pub name: String,
    pub enabled: bool,
    pub kind: ModKind,
}

impl ModEntry {
    /// Whether the entry is a layer of the overlay right now.
    pub fn is_active_layer(&self) -> bool {
        self.enabled && self.kind == ModKind::Regular
    }

    /// The directory name of the entry inside the mods directory.
    ///
    /// Borrowed for regular entries (the common case, called per row and per resolve); only
    /// separators need the suffix appended.
    pub fn dir_name(&self) -> Cow<'_, str> {
        match self.kind {
            ModKind::Separator => Cow::Owned(format!("{}{}", self.name, SEPARATOR_SUFFIX)),
            ModKind::Regular | ModKind::Foreign => Cow::Borrowed(&self.name),
        }
    }
}

/// Suffix that marks a separator directory (MO2 convention).
pub const SEPARATOR_SUFFIX: &str = "_separator";

/// The mod list of a profile, lowest priority first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModList {
    entries: Vec<ModEntry>,
    next_id: u32,
}

impl ModList {
    pub fn new() -> Self {
        Self::default()
    }

    /// Append an entry with the highest priority and return its id.
    ///
    /// A directory name ending in [`SEPARATOR_SUFFIX`] becomes a separator, so callers that
    /// read directory names do not need to know the convention.
    pub fn push(&mut self, name: &str, enabled: bool, kind: ModKind) -> ModId {
        let (name, kind) = match name.strip_suffix(SEPARATOR_SUFFIX) {
            Some(stem) if kind == ModKind::Regular => (stem, ModKind::Separator),
            _ => (name, kind),
        };
        let id = ModId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let enabled = enabled && kind != ModKind::Separator;
        self.entries.push(ModEntry { id, name: name.to_owned(), enabled, kind });
        id
    }

    pub fn entries(&self) -> &[ModEntry] {
        &self.entries
    }

    pub const fn len(&self) -> usize {
        self.entries.len()
    }

    pub const fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Priority (index) of an entry. Linear: lists hold a few thousand entries at most and
    /// the grid calls it per edit, not per frame. Keeping no index map means no map to keep in
    /// sync after each move.
    pub fn position(&self, id: ModId) -> Option<usize> {
        self.entries.iter().position(|e| e.id == id)
    }

    pub fn get(&self, id: ModId) -> Option<&ModEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    pub fn get_mut(&mut self, id: ModId) -> Option<&mut ModEntry> {
        self.entries.iter_mut().find(|e| e.id == id)
    }

    /// Find a regular or foreign entry by directory name (case-insensitive, like the file
    /// systems of the target games).
    pub fn find(&self, name: &str) -> Option<&ModEntry> {
        self.entries.iter().find(|e| e.kind != ModKind::Separator && e.name.eq_ignore_ascii_case(name))
    }

    /// Active layers in ascending priority: what the overlay is built from.
    pub fn active_layers(&self) -> impl Iterator<Item = &ModEntry> {
        self.entries.iter().filter(|e| e.is_active_layer())
    }

    /// Bring the list in line with the directories that exist on disk.
    ///
    /// Entries whose directory is gone are dropped (foreign entries are kept: they are not
    /// directories). New directories are appended with the highest priority and disabled, so
    /// installing a mod never silently changes what the game sees.
    ///
    /// Hash sets of lowercased names keep this linear: it runs on every profile load, with
    /// thousands of entries on both sides.
    pub fn reconcile<'a>(&mut self, installed: impl IntoIterator<Item = &'a str>) {
        let installed: Vec<&str> = installed.into_iter().collect();
        let on_disk: FxHashSet<String> = installed.iter().map(|d| d.to_lowercase()).collect();
        self.entries.retain(|e| e.kind == ModKind::Foreign || on_disk.contains(&e.dir_name().to_lowercase()));

        let mut known: FxHashSet<String> = self.entries.iter().map(|e| e.dir_name().to_lowercase()).collect();
        for dir in installed {
            if known.insert(dir.to_lowercase()) {
                self.push(dir, false, ModKind::Regular);
            }
        }
    }

    /// Give the mods that `other` (the list of another profile) has too the ids they have
    /// there, so what is known by id stays valid. The rest get ids `other` does not use.
    pub(crate) fn adopt_ids(&mut self, other: &Self) {
        let key = |e: &ModEntry| (e.kind == ModKind::Foreign, e.dir_name().to_lowercase());
        let mut known: FxHashMap<_, ModId> = other.entries.iter().map(|e| (key(e), e.id)).collect();
        self.next_id = other.next_id;
        for entry in &mut self.entries {
            // Removed: a name listed twice must not get one id twice.
            entry.id = known.remove(&key(entry)).unwrap_or_else(|| {
                let id = ModId(self.next_id);
                self.next_id = self.next_id.saturating_add(1);
                id
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconcile_drops_missing_and_appends_new_disabled() {
        let mut l = ModList::new();
        l.push("kept", true, ModKind::Regular);
        l.push("gone", true, ModKind::Regular);
        l.push("DLC: Dawnguard", true, ModKind::Foreign);
        l.reconcile(["Kept", "new_mod", "Group_separator"]);

        assert_eq!(
            l.entries().iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["kept", "DLC: Dawnguard", "new_mod", "Group"]
        );
        assert!(!l.find("new_mod").unwrap().enabled);
    }
}
