// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Reloaded-II (GPL-3.0, https://github.com/Reloaded-Project/Reloaded-II):
// - source/Reloaded.Mod.Loader.IO/Config/ModConfig.cs (`SortMods`: a depth first search over
//   `ModDependencies`, ids compared ignoring case, cycles cut where they close;
//   `GetAllMods`: one mod per id)
// - source/Reloaded.Mod.Loader/Loader.cs (`LoadModsWithDependencies`: dependencies are loaded
//   from every installed mod, enabled or not)

//! The order the enabled mods load in.

use std::borrow::Cow;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::{mod_config::ModConfig, text::fold};

/// The enabled mods of a run, in load order, and what is wrong with them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoadOrder<'a> {
    /// Mod ids for `AppConfig.json`'s `EnabledMods`: dependencies before their dependents,
    /// otherwise in the given order. Borrowed from the configs.
    pub enabled: Vec<&'a str>,
    /// Ids two enabled mods share; the later (higher priority) one is kept.
    pub duplicates: Vec<&'a str>,
    /// `(mod, dependency)`: dependencies neither enabled nor installed elsewhere. The loader
    /// stops at them.
    pub missing: Vec<(&'a str, &'a str)>,
}

/// The load order of `mods` (enabled, lowest priority first).
///
/// `installed` holds the folded ids of the other mods the loader can find (in its own `Mods`
/// folder): dependencies on them are not missing, the loader loads them itself.
///
/// As Reloaded-II's `SortMods`: each mod's dependencies are placed before it, depth first,
/// in the order the mods are given; a dependency cycle is cut where it closes.
pub fn load_order<'a>(mods: &'a [ModConfig<'a>], installed: &FxHashSet<Cow<'_, str>>) -> LoadOrder<'a> {
    let mut order = LoadOrder::default();
    // One mod per id: the last one given (the highest priority) wins.
    let mut index: FxHashMap<Cow<'a, str>, usize> = FxHashMap::default();
    index.reserve(mods.len());
    let mut kept = Vec::with_capacity(mods.len());
    for (at, config) in mods.iter().enumerate().rev() {
        let id = config.mod_id.as_str();
        if id.is_empty() {
            continue;
        }
        if index.contains_key(fold(id).as_ref()) {
            order.duplicates.push(id);
            continue;
        }
        index.insert(fold(id), at);
        kept.push(at);
    }
    kept.reverse();
    order.duplicates.reverse();

    // Depth first, without recursion: (mod, next dependency to look at).
    let mut mark = vec![Mark::New; mods.len()];
    let mut stack: Vec<(usize, usize)> = Vec::new();
    order.enabled.reserve(kept.len());
    for &root in &kept {
        if mark[root] != Mark::New {
            continue;
        }
        mark[root] = Mark::Visiting;
        stack.push((root, 0));
        while let Some((node, next)) = stack.last_mut() {
            let (node, deps) = (*node, &mods[*node].mod_dependencies);
            let Some(dep) = deps.get(*next) else {
                stack.pop();
                mark[node] = Mark::Done;
                order.enabled.push(mods[node].mod_id.as_str());
                continue;
            };
            *next = next.saturating_add(1);
            let key = fold(dep);
            match index.get(key.as_ref()) {
                Some(&child) if mark[child] == Mark::New => {
                    mark[child] = Mark::Visiting;
                    stack.push((child, 0));
                }
                // Done, or a cycle: already placed or being placed.
                Some(_) => {}
                None if installed.contains(key.as_ref()) => {}
                None => order.missing.push((mods[node].mod_id.as_str(), dep.as_str())),
            }
        }
    }
    order
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    New,
    Visiting,
    Done,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Text;

    fn config<'a>(id: &'a str, deps: &[&'a str]) -> ModConfig<'a> {
        ModConfig {
            mod_id: Text::new(id),
            mod_dependencies: deps.iter().map(|d| Text::new(d)).collect(),
            ..ModConfig::default()
        }
    }

    #[test]
    fn dependencies_load_first_and_the_rest_keeps_its_order() {
        let mods = [
            config("p5r.mod", &["p5rpc.modloader"]),
            config("other", &[]),
            config("p5rpc.modloader", &["reloaded.sharedlib.hooks", "CriFs.V2.Hook"]),
            config("crifs.v2.hook", &["reloaded.sharedlib.hooks"]),
        ];
        let installed = FxHashSet::from_iter([Cow::Borrowed("reloaded.sharedlib.hooks")]);
        let order = load_order(&mods, &installed);
        assert_eq!(order.enabled, ["crifs.v2.hook", "p5rpc.modloader", "p5r.mod", "other"]);
        assert!(order.missing.is_empty() && order.duplicates.is_empty());
    }

    #[test]
    fn the_higher_priority_duplicate_wins() {
        let low = config("same.id", &["missing.dep"]);
        let high = config("Same.Id", &[]);
        let mods = [low, config("x", &[]), high];
        let order = load_order(&mods, &FxHashSet::default());
        assert_eq!(order.enabled, ["x", "Same.Id"]);
        assert_eq!(order.duplicates, ["same.id"]);
        assert!(order.missing.is_empty(), "the dropped copy's dependencies do not count");
    }

    #[test]
    fn missing_dependencies_and_cycles() {
        let mods = [config("a", &["b", "gone"]), config("b", &["a"])];
        let order = load_order(&mods, &FxHashSet::default());
        assert_eq!(order.enabled, ["b", "a"]);
        assert_eq!(order.missing, [("a", "gone")]);
    }
}
