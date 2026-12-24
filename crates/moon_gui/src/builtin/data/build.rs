//! Building the Data tree from the overlay (and, in the real data view, the game's own data
//! folder), and patching it when only the winners changed.

use std::sync::Arc;

use moon_core::Session;
use moon_overlay::ModFiles;
use rustc_hash::{FxHashMap, FxHashSet};

use super::packed;
use super::tree::{GAME, Item, Node, Tree};

impl Tree {
    /// Build the tree of the session's overlay; `open` lists the open folders' keys. With
    /// `game` (the real data view), the game's own data folder lies under the mods: its files
    /// that no mod has are added, and those a mod replaces count as conflicts.
    pub(super) fn build(
        session: &Session,
        open: &FxHashSet<Box<str>>,
        game: Option<&ModFiles>,
        packed: &packed::Index,
    ) -> Self {
        let overlay = session.overlay();
        let capacity = overlay.len().saturating_add(game.map_or(0, ModFiles::len));
        let mut tree = Self {
            nodes: vec![Node {
                name: "".into(),
                key: "".into(),
                rel: "".into(),
                depth: 0,
                open: true,
                conflicts: 0,
                sample: 0,
                parent: 0,
                dirs: Vec::new(),
                files: Vec::new(),
            }],
            items: Vec::with_capacity(capacity),
            by_key: FxHashMap::with_capacity_and_hasher(capacity, Default::default()),
            game_only: 0,
            sources: Vec::new(),
        };
        let mut dirs: FxHashMap<Box<str>, u32> = FxHashMap::default();
        for (key, slot) in overlay.iter() {
            let in_game = game.is_some_and(|g| g.get(&key).is_some());
            let mut hidden: Vec<u32> = slot.hidden.iter().copied().collect();
            if in_game {
                hidden.push(GAME);
            }
            tree.add(&mut dirs, open, &key, &slot.path_arc(), slot.winner, hidden.into(), in_game);
        }
        for file in game.map(ModFiles::iter).into_iter().flatten() {
            if !tree.by_key.contains_key(&file.key) {
                tree.add(&mut dirs, open, &file.key, &file.rel, GAME, Box::default(), true);
                tree.game_only = tree.game_only.saturating_add(1);
            }
        }
        for (index, (source, paths)) in packed.files.iter().enumerate() {
            tree.sources.push(source.clone());
            let layer = packed::layer(index);
            for rel in paths {
                let key: Arc<str> = moon_overlay::path::fold(rel).into();
                if let Some(&item) = tree.by_key.get(&key) {
                    let item = &mut tree.items[item as usize];
                    if item.winner != layer && item.hidden.last() != Some(&layer) {
                        let mut hidden = std::mem::take(&mut item.hidden).into_vec();
                        hidden.push(layer);
                        item.hidden = hidden.into();
                    }
                } else {
                    tree.add(&mut dirs, open, &key, rel, layer, Box::default(), false);
                }
            }
        }
        tree.sort();
        tree.count_conflicts();
        tree
    }

    /// Add one file, creating its folders on the way.
    #[expect(clippy::too_many_arguments, reason = "one call site per source, all fields differ")]
    fn add(
        &mut self,
        dirs: &mut FxHashMap<Box<str>, u32>,
        open: &FxHashSet<Box<str>>,
        key: &Arc<str>,
        rel: &Arc<str>,
        winner: u32,
        hidden: Box<[u32]>,
        in_game: bool,
    ) {
        let mut parent = 0u32;
        // Walk the folded key and the display path together: same separators.
        let mut end = 0usize;
        let mut rel_end = 0usize;
        let (mut kparts, mut rparts) = (key.split('/'), rel.split('/'));
        for _ in 0..key.matches('/').count() {
            let (k, r) = (kparts.next().unwrap_or_default(), rparts.next().unwrap_or_default());
            end = end.saturating_add(k.len()).saturating_add(usize::from(end != 0));
            rel_end = rel_end.saturating_add(r.len()).saturating_add(usize::from(rel_end != 0));
            let folder = &key[..end];
            parent = if let Some(&node) = dirs.get(folder) {
                node
            } else {
                let node = self.nodes.len() as u32;
                self.nodes.push(Node {
                    name: r.into(),
                    key: folder.into(),
                    rel: rel[..rel_end].into(),
                    depth: self.nodes[parent as usize].depth.saturating_add(1),
                    open: open.contains(folder),
                    conflicts: 0,
                    sample: winner,
                    parent,
                    dirs: Vec::new(),
                    files: Vec::new(),
                });
                self.nodes[parent as usize].dirs.push(node);
                dirs.insert(folder.into(), node);
                node
            };
        }
        let item = self.items.len() as u32;
        self.nodes[parent as usize].files.push(item);
        self.by_key.insert(Arc::clone(key), item);
        self.items.push(Item { key: Arc::clone(key), rel: Arc::clone(rel), winner, hidden, in_game, parent });
    }

    /// Patch winners and losers when the overlay has the same files as the tree. Returns
    /// false (and changes nothing) when the file set differs: the caller rebuilds.
    pub(super) fn patch(&mut self, session: &Session) -> bool {
        if !self.sources.is_empty() {
            return false;
        }
        let overlay = session.overlay();
        // The game-only files stay as they are; every other item must be in the overlay.
        let same = overlay.len().saturating_add(self.game_only) == self.items.len()
            && overlay
                .iter()
                .all(|(key, _)| self.by_key.get(&key).is_some_and(|&i| self.items[i as usize].winner != GAME));
        if !same {
            return false;
        }
        for (key, slot) in overlay.iter() {
            let item = &mut self.items[self.by_key[&key] as usize];
            item.winner = slot.winner;
            item.rel = slot.path_arc();
            let game = item.in_game.then_some(GAME);
            if !item.hidden.iter().copied().eq(slot.hidden.iter().copied().chain(game)) {
                item.hidden = slot.hidden.iter().copied().chain(game).collect();
            }
        }
        self.count_conflicts();
        true
    }
}

#[cfg(test)]
mod tests {
    use moon_core::{AppHome, GameRegistry, Instance, InstanceConfig, ModKind, ModList, Session};

    use super::*;

    /// A mod `m` with `a.txt` over a game data folder with `a.txt` and `b.txt`.
    fn session(tmp: &std::path::Path) -> Session {
        let home = AppHome::open(tmp.join(".moon_vfs")).unwrap();
        let instance =
            Instance::create(&home, &GameRegistry::default(), "I", InstanceConfig::new("skyrimse", tmp.join("game")))
                .unwrap();
        std::fs::create_dir_all(instance.mods_dir().join("m")).unwrap();
        std::fs::write(instance.mods_dir().join("m").join("a.txt"), "mod").unwrap();
        let data = instance.target_dir();
        std::fs::create_dir_all(&data).unwrap();
        for f in ["a.txt", "b.txt"] {
            std::fs::write(data.join(f), "game").unwrap();
        }
        let mut list = ModList::new();
        list.push("m", true, ModKind::Regular);
        instance.create_profile("P", list).unwrap();
        Session::open(instance, "P").unwrap()
    }

    #[test]
    fn loose_files_win_and_packed_conflicts_keep_their_sources() {
        let tmp = tempfile::tempdir().unwrap();
        let session = session(tmp.path());
        let mut index = packed::Index::default();
        for name in ["late.bsa", "early.ba2"] {
            let archive = moon_core::Archive { name: name.into(), origin: None, path: name.into(), plugin: None };
            index
                .files
                .push((packed::Source { archive, label: name.into() }, vec!["A.txt".into(), "misc/test.txt".into()]));
        }
        let mut tree = Tree::build(&session, &FxHashSet::default(), None, &index);
        let loose = &tree.items[tree.by_key["a.txt"] as usize];
        assert_eq!(&*loose.hidden, &[packed::layer(0), packed::layer(1)]);
        assert_eq!(tree.nodes[0].conflicts, 2);
        assert_eq!(tree.text(&session, &moon_filter::Filter::new("misc"), true), "misc/\n  test.txt\tlate.bsa\n");
        assert!(!tree.patch(&session));
    }

    #[test]
    fn export_includes_collapsed_files_and_respects_filters() {
        let tmp = tempfile::tempdir().unwrap();
        let session = session(tmp.path());
        let data = session.instance.target_dir();
        std::fs::create_dir_all(data.join("textures/sub")).unwrap();
        std::fs::write(data.join("textures/sub/file.dds"), "test").unwrap();
        let game = moon_overlay::scan_dir(&data).unwrap();
        let tree = Tree::build(&session, &FxHashSet::default(), Some(&game), &packed::Index::default());
        assert_eq!(tree.text(&session, &moon_filter::Filter::new(""), true), "a.txt\tm\n");
        assert_eq!(tree.text(&session, &moon_filter::Filter::new("dds"), true), "");
        assert!(
            tree.text(&session, &moon_filter::Filter::new("dds"), false)
                .starts_with("textures/\n  sub/\n    file.dds\t")
        );
    }

    #[test]
    fn the_real_view_adds_game_files_and_counts_the_replaced_ones() {
        let tmp = tempfile::tempdir().unwrap();
        let session = session(tmp.path());
        let game = moon_overlay::scan_dir(&session.instance.target_dir()).unwrap();
        let open = FxHashSet::default();

        let item = |tree: &Tree, key: &str| {
            let i = &tree.items[tree.by_key[key] as usize];
            (i.winner == GAME, i.hidden.to_vec(), i.in_game)
        };
        let virtual_only = Tree::build(&session, &open, None, &packed::Index::default());
        assert_eq!(virtual_only.items.len(), 1);
        assert_eq!(item(&virtual_only, "a.txt"), (false, vec![], false));

        let mut real = Tree::build(&session, &open, Some(&game), &packed::Index::default());
        assert_eq!(item(&real, "a.txt"), (false, vec![GAME], true), "the mod replaces the game's file");
        assert_eq!(item(&real, "b.txt"), (true, vec![], true), "only the game has it");
        assert_eq!(real.nodes[0].conflicts, 1);
        assert!(real.patch(&session), "same files: patched, the game's ones kept");
        assert_eq!(item(&real, "a.txt"), (false, vec![GAME], true));
    }
}
