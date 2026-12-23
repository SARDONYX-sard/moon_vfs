//! The folder tree of the Files tab: built from the tab's lines when they change, the
//! visible rows walked from the open folders only.
//!
//! A mod has at most a few thousand files, so the tree is simply rebuilt from the sorted
//! lines (a hash lookup per folder level); files keep the lines' order, folders sort by name.

use rustc_hash::{FxHashMap, FxHashSet};

use super::{Line, State};

/// One folder. Node 0 is the mod's root.
#[derive(Debug)]
pub(super) struct Dir {
    pub(super) name: Box<str>,
    /// Lowercase path, `/` separated: the open state is remembered by it.
    pub(super) key: Box<str>,
    /// Display path.
    pub(super) rel: Box<str>,
    pub(super) depth: u16,
    dirs: Vec<u32>,
    files: Vec<u32>,
    /// Files below that win over, or lose to, another mod.
    pub(super) wins: u32,
    pub(super) loses: u32,
}

/// A visible row.
#[derive(Debug, Clone, Copy)]
pub(super) enum Row {
    Dir(u32),
    /// A line of the tab at `depth`; 0 in the flat list, where the full path is shown.
    File {
        line: u32,
        depth: u16,
    },
}

#[derive(Debug, Default)]
pub(super) struct Tree {
    pub(super) dirs: Vec<Dir>,
}

impl Tree {
    pub(super) fn build(lines: &[Line]) -> Self {
        let mut tree = Self { dirs: vec![dir("", "", "", 0)] };
        let mut by_key: FxHashMap<String, u32> = FxHashMap::default();
        let mut key = String::new();
        for (i, line) in lines.iter().enumerate() {
            let (wins, loses) = (u32::from(line.state == State::Wins), u32::from(line.state == State::Loses));
            tree.dirs[0].wins = tree.dirs[0].wins.saturating_add(wins);
            tree.dirs[0].loses = tree.dirs[0].loses.saturating_add(loses);
            let mut parent = 0u32;
            key.clear();
            let folders = line.path.rsplit_once('/').map_or("", |(folders, _)| folders);
            let mut end = 0usize;
            for name in folders.split('/').filter(|s| !s.is_empty()) {
                end = end.saturating_add(name.len()).saturating_add(usize::from(end != 0));
                if !key.is_empty() {
                    key.push('/');
                }
                key.push_str(&name.to_lowercase());
                parent = match by_key.get(&key) {
                    Some(&node) => node,
                    None => {
                        let node = tree.dirs.len() as u32;
                        let depth = tree.dirs[parent as usize].depth.saturating_add(1);
                        tree.dirs.push(dir(name, &key, &line.path[..end], depth));
                        tree.dirs[parent as usize].dirs.push(node);
                        by_key.insert(key.clone(), node);
                        node
                    }
                };
                let folder = &mut tree.dirs[parent as usize];
                folder.wins = folder.wins.saturating_add(wins);
                folder.loses = folder.loses.saturating_add(loses);
            }
            tree.dirs[parent as usize].files.push(i as u32);
        }
        // Folders by name; the keys are lowercase already.
        let keys: Vec<Box<str>> = tree.dirs.iter().map(|d| d.key.clone()).collect();
        for d in &mut tree.dirs {
            d.dirs.sort_by(|a, b| keys[*a as usize].cmp(&keys[*b as usize]));
        }
        tree
    }

    /// Whether folder `node` is open: `open_default` unless the user flipped it.
    pub(super) fn is_open(&self, node: u32, open_default: bool, flipped: &FxHashSet<Box<str>>) -> bool {
        open_default != flipped.contains(&self.dirs[node as usize].key)
    }

    /// The rows of the open folders, folders first in each.
    pub(super) fn rows(&self, open_default: bool, flipped: &FxHashSet<Box<str>>, out: &mut Vec<Row>) {
        out.clear();
        self.walk(0, open_default, flipped, out);
    }

    fn walk(&self, node: u32, open_default: bool, flipped: &FxHashSet<Box<str>>, out: &mut Vec<Row>) {
        let d = &self.dirs[node as usize];
        for &child in &d.dirs {
            out.push(Row::Dir(child));
            if self.is_open(child, open_default, flipped) {
                self.walk(child, open_default, flipped, out);
            }
        }
        out.extend(d.files.iter().map(|&line| Row::File { line, depth: d.depth }));
    }

    /// Open or close every folder: `flipped` then holds the folders that differ from
    /// `open_default`.
    pub(super) fn set_all(&self, open: bool, open_default: bool, flipped: &mut FxHashSet<Box<str>>) {
        flipped.clear();
        if open != open_default {
            flipped.extend(self.dirs.iter().skip(1).map(|d| d.key.clone()));
        }
    }
}

fn dir(name: &str, key: &str, rel: &str, depth: u16) -> Dir {
    Dir {
        name: name.into(),
        key: key.into(),
        rel: rel.into(),
        depth,
        dirs: Vec::new(),
        files: Vec::new(),
        wins: 0,
        loses: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(path: &str, state: State) -> Line {
        Line { path: path.into(), state, others: Vec::new(), names: String::new() }
    }

    #[test]
    fn folders_first_then_files_with_counts() {
        let lines = [
            line("b.txt", State::Unique),
            line("Meshes/a.nif", State::Wins),
            line("meshes/sub/c.nif", State::Loses),
            line("Alpha/x", State::Unique),
        ];
        let tree = Tree::build(&lines);
        let mut rows = Vec::new();
        let flipped = FxHashSet::default();
        tree.rows(true, &flipped, &mut rows);
        let shown: Vec<String> = rows
            .iter()
            .map(|r| match *r {
                Row::Dir(d) => format!("{}/", tree.dirs[d as usize].rel),
                Row::File { line, .. } => lines[line as usize].path.to_string(),
            })
            .collect();
        // One "meshes" folder whatever the case; the first spelling names it.
        assert_eq!(shown, ["Alpha/", "Alpha/x", "Meshes/", "meshes/sub/", "meshes/sub/c.nif", "Meshes/a.nif", "b.txt"]);
        let meshes = tree.dirs.iter().find(|d| &*d.key == "meshes").unwrap();
        assert_eq!((meshes.wins, meshes.loses), (1, 1));

        // Collapsed by default: the folders of the root and its files only.
        tree.rows(false, &flipped, &mut rows);
        assert_eq!(rows.len(), 3);
    }
}
