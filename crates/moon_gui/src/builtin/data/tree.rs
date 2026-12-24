//! The tree model of the Data tab: folders as nodes built once per overlay (see `build`),
//! the visible rows walked from the open folders only.
//!
//! An instance of 50k+ files must stay responsive: the tree is built in one pass over the
//! overlay (a hash lookup per folder level, no path sorting), each folder sorts only its own
//! children, and when only the winners change (a mod toggled or moved but the file set is
//! the same) the existing tree is patched instead of rebuilt.

use std::sync::Arc;

use rustc_hash::FxHashMap;

/// The layer of a file of the game's own data folder (real data view): below every mod.
pub(super) const GAME: u32 = u32::MAX;

/// One virtual file.
#[derive(Debug)]
pub(super) struct Item {
    /// Folded path, also what the filter matches against (it is already lowercase).
    pub(super) key: Arc<str>,
    /// Display path, `/` separated.
    pub(super) rel: Arc<str>,
    pub(super) winner: u32,
    /// Layers that also have the file and lose it ([`GAME`] last: the game's own copy).
    pub(super) hidden: Box<[u32]>,
    /// The game's data folder has this file too (real data view).
    pub(super) in_game: bool,
    pub(super) parent: u32,
}

impl Item {
    pub(super) fn name(&self) -> &str {
        self.rel.rsplit('/').next().unwrap_or_default()
    }
}

/// One folder. Node 0 is the root (the data directory itself).
#[derive(Debug)]
pub(super) struct Node {
    pub(super) name: Box<str>,
    /// Folded path; the open state is remembered by it across rebuilds.
    pub(super) key: Box<str>,
    /// Display path of the folder.
    pub(super) rel: Box<str>,
    pub(super) depth: u16,
    pub(super) open: bool,
    /// Files in this folder and below that more than one mod provides.
    pub(super) conflicts: u32,
    /// The winner of a file below: the mod whose copy of the folder is shown on "open".
    pub(super) sample: u32,
    pub(super) parent: u32,
    pub(super) dirs: Vec<u32>,
    pub(super) files: Vec<u32>,
}

/// A visible row.
#[derive(Debug, Clone, Copy)]
pub(super) enum Row {
    Dir(u32),
    /// A file at `depth` (0 with a filter: the full path is shown).
    File {
        item: u32,
        depth: u16,
    },
}

#[derive(Debug, Default)]
pub(super) struct Tree {
    pub(super) nodes: Vec<Node>,
    pub(super) items: Vec<Item>,
    /// Item index by folded key, for patching winners in place.
    pub(super) by_key: FxHashMap<Arc<str>, u32>,
    /// Items only the game's data folder has (real data view).
    pub(super) game_only: usize,
    pub(super) sources: Vec<super::packed::Source>,
}

impl Tree {
    /// Order each folder's children by name ignoring case (folders and files apart: folders
    /// are listed first, as file browsers do).
    pub(super) fn sort(&mut self) {
        self.order(false, |_| String::new());
    }

    /// Order each folder's files by `file_key`, then name; folders by name. `descending`
    /// reverses both (the header's second click).
    pub(super) fn order(&mut self, descending: bool, file_key: impl Fn(&Item) -> String) {
        let Self { nodes, items, .. } = self;
        let names: Vec<String> = nodes.iter().map(|n| n.name.to_lowercase()).collect();
        for node in nodes.iter_mut() {
            node.dirs.sort_unstable_by(|&a, &b| names[a as usize].cmp(&names[b as usize]));
            node.files.sort_by_cached_key(|&i| {
                let item = &items[i as usize];
                (file_key(item), item.name().to_lowercase())
            });
            if descending {
                node.dirs.reverse();
                node.files.reverse();
            }
        }
    }

    pub(super) fn count_conflicts(&mut self) {
        for node in &mut self.nodes {
            node.conflicts = 0;
        }
        for item in &self.items {
            if item.hidden.is_empty() {
                continue;
            }
            let mut node = item.parent;
            loop {
                let folder = &mut self.nodes[node as usize];
                folder.conflicts = folder.conflicts.saturating_add(1);
                if node == 0 {
                    break;
                }
                node = folder.parent;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use rustc_hash::FxHashSet;

    use moon_filter::Filter;

    use super::*;

    fn names(tree: &Tree, rows: &[Row]) -> Vec<String> {
        rows.iter()
            .map(|row| match *row {
                Row::Dir(n) => format!("{}/", tree.nodes[n as usize].rel),
                Row::File { item, .. } => tree.items[item as usize].rel.to_string(),
            })
            .collect()
    }

    fn sample() -> Tree {
        let mut tree = Tree::default();
        tree.nodes.push(Node {
            name: "".into(),
            key: "".into(),
            rel: "".into(),
            depth: 0,
            open: true,
            conflicts: 0,
            sample: 0,
            parent: 0,
            dirs: vec![1],
            files: vec![1],
        });
        tree.nodes.push(Node {
            name: "Meshes".into(),
            key: "meshes".into(),
            rel: "Meshes".into(),
            depth: 1,
            open: false,
            conflicts: 0,
            sample: 0,
            parent: 0,
            dirs: Vec::new(),
            files: vec![0],
        });
        let item = |rel: &str, parent, hidden: &[u32]| Item {
            key: rel.to_lowercase().into(),
            rel: rel.into(),
            winner: 1,
            hidden: hidden.into(),
            in_game: false,
            parent,
        };
        tree.items = vec![item("Meshes/a.nif", 1, &[0]), item("b.esp", 0, &[])];
        tree.count_conflicts();
        tree
    }

    #[test]
    fn closed_folders_hide_their_files_and_filters_list_flat() {
        let mut tree = sample();
        let mut rows = Vec::new();
        tree.rows(&Filter::new(""), false, &mut rows);
        assert_eq!(names(&tree, &rows), ["Meshes/", "b.esp"]);

        let mut open = FxHashSet::default();
        tree.set_open(0, true, true, &mut open);
        tree.rows(&Filter::new(""), false, &mut rows);
        assert_eq!(names(&tree, &rows), ["Meshes/", "Meshes/a.nif", "b.esp"]);
        assert!(open.contains("meshes"));

        tree.rows(&Filter::new(""), true, &mut rows);
        assert_eq!(names(&tree, &rows), ["Meshes/", "Meshes/a.nif"]);
        tree.rows(&Filter::new("b.e"), false, &mut rows);
        assert_eq!(names(&tree, &rows), ["b.esp"]);
    }

    #[test]
    fn conflicts_count_up_to_the_root() {
        let tree = sample();
        assert_eq!(tree.nodes[0].conflicts, 1);
        assert_eq!(tree.nodes[1].conflicts, 1);
    }
}
