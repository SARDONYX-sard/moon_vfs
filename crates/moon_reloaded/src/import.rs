// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Reloaded-II (GPL-3.0, https://github.com/Reloaded-Project/Reloaded-II):
// - source/Reloaded.Mod.Loader.IO/Config/ApplicationConfig.cs (`GetAllMods`: a program's
//   enabled mods in `EnabledMods` order, then the others)
// - source/Reloaded.Mod.Loader.IO/Config/ModConfig.cs (`SupportedAppId`, `IsUniversalMod`,
//   `IsLibrary`)

//! Moving a game's mods from Reloaded-II's mods folder into a mod manager.
//!
//! The mods Reloaded-II shows for a program are taken: the ones its `AppConfig.json` enables,
//! in that order, then the other mods made for it, disabled. Libraries (only ever loaded as
//! dependencies) stay where they are: the loader still finds them there, for every game.
//!
//! Files are hard-linked when the manager's folder is on the same drive (no space used, the
//! originals untouched), copied otherwise.

use std::{
    io,
    path::{Path, PathBuf},
};

use rustc_hash::FxHashSet;
use serde::Deserialize;

use crate::{
    LoaderConfig, ModConfig, app_config,
    discover::scan_dir,
    fold_id,
    text::{Text, or_default, strip_bom},
};

/// A mod of Reloaded-II's mods folder to take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportMod {
    /// Its folder's name: the mod's name in the manager.
    pub folder: String,
    /// The folder on disk.
    pub dir: PathBuf,
    pub id: String,
    /// Enabled for the program in Reloaded-II.
    pub enabled: bool,
}

/// The `EnabledMods` of an `AppConfig.json`.
#[derive(Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
struct Enabled<'a> {
    #[serde(borrow, deserialize_with = "or_default")]
    enabled_mods: Vec<Text<'a>>,
}

/// The mods of `loader`'s mods folder to take for `program`: enabled ones in load order, then
/// the other mods for it (not libraries), disabled.
pub fn plan(loader: &LoaderConfig, program: &Path) -> Vec<ImportMod> {
    let app_id = app_config::app_id(program);
    let app = app_config::find(&loader.apps_dir, program).and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
    let enabled: Enabled<'_> = serde_json::from_slice(strip_bom(&app)).unwrap_or_default();
    let configs: Vec<(PathBuf, Vec<u8>)> = scan_dir(&loader.mods_dir)
        .into_iter()
        .filter_map(|p| {
            let bytes = std::fs::read(&p).ok()?;
            Some((p, bytes))
        })
        .collect();
    let parsed: Vec<(&Path, ModConfig<'_>)> =
        configs.iter().filter_map(|(p, b)| Some((p.as_path(), ModConfig::parse(b).ok()?))).collect();

    let mut out = Vec::new();
    let mut taken: FxHashSet<usize> = FxHashSet::default();
    let take = |at: usize, on: bool, out: &mut Vec<ImportMod>| {
        let (path, config) = &parsed[at];
        let dir = path.parent().unwrap_or(path).to_path_buf();
        let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        out.push(ImportMod { folder, dir, id: config.mod_id.to_string(), enabled: on });
    };
    // `EnabledMods` matches ids exactly; the first config of an id wins (one per id).
    for id in &enabled.enabled_mods {
        if let Some(at) = parsed.iter().position(|(_, c)| c.mod_id.as_str() == id.as_str())
            && taken.insert(at)
        {
            take(at, true, &mut out);
        }
    }
    let mut seen: FxHashSet<_> = out.iter().map(|m| fold_id(&m.id).into_owned()).collect();
    for (at, (_, config)) in parsed.iter().enumerate() {
        let new = !taken.contains(&at) && seen.insert(fold_id(&config.mod_id).into_owned());
        if new && !config.is_library && config.supports(&app_id) {
            take(at, false, &mut out);
        }
    }
    out
}

/// Hard-link (or copy, across drives) every file below `from` to the same place below `to`;
/// files already at `to` are kept. Returns the number of files placed.
///
/// # Errors
/// A folder cannot be read or created, or a file neither linked nor copied.
pub fn link_tree(from: &Path, to: &Path) -> io::Result<u64> {
    let mut placed = 0u64;
    let mut stack = vec![(from.to_path_buf(), to.to_path_buf())];
    while let Some((src, dst)) = stack.pop() {
        std::fs::create_dir_all(&dst)?;
        for entry in std::fs::read_dir(&src)? {
            let entry = entry?;
            let target = dst.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                stack.push((entry.path(), target));
            } else if !target.exists() {
                if std::fs::hard_link(entry.path(), &target).is_err() {
                    std::fs::copy(entry.path(), &target)?;
                }
                placed = placed.saturating_add(1);
            }
        }
    }
    Ok(placed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, json: &serde_json::Value) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, json.to_string()).unwrap();
    }

    #[test]
    fn enabled_mods_in_order_then_the_others_for_the_program() {
        let tmp = tempfile::tempdir().unwrap();
        let loader = LoaderConfig {
            user_configs: Default::default(),
            launcher: PathBuf::new(),
            apps_dir: tmp.path().join("Apps"),
            mods_dir: tmp.path().join("Mods"),
            bootstrapper: Default::default(),
        };
        let program = tmp.path().join("P5R/P5R.exe");
        let config = |id: &str, apps: &[&str], lib: bool| serde_json::json!({ "ModId": id, "SupportedAppId": apps, "IsLibrary": lib });
        write(&loader.mods_dir.join("Essentials/ModConfig.json"), &config("p5rpc.modloader", &["p5r.exe"], false));
        write(&loader.mods_dir.join("Costume/ModConfig.json"), &config("p5r.costume", &["p5r.exe"], false));
        write(&loader.mods_dir.join("Off/ModConfig.json"), &config("p5r.off", &["p5r.exe"], false));
        write(&loader.mods_dir.join("Hooks/ModConfig.json"), &config("reloaded.sharedlib.hooks", &[], true));
        write(&loader.mods_dir.join("P3/ModConfig.json"), &config("p3rpc.essentials", &["p3r.exe"], false));
        write(
            &loader.apps_dir.join("p5r.exe/AppConfig.json"),
            &serde_json::json!({ "AppId": "p5r.exe", "AppLocation": program, "EnabledMods": ["p5r.costume", "gone", "p5rpc.modloader"] }),
        );

        let plan = plan(&loader, &program);
        let got: Vec<(&str, bool)> = plan.iter().map(|m| (m.folder.as_str(), m.enabled)).collect();
        assert_eq!(got, [("Costume", true), ("Essentials", true), ("Off", false)]);
        assert_eq!(plan[0].dir, loader.mods_dir.join("Costume"));
    }

    #[test]
    fn links_a_tree_and_keeps_existing_files() {
        let tmp = tempfile::tempdir().unwrap();
        let (from, to) = (tmp.path().join("from"), tmp.path().join("to"));
        std::fs::create_dir_all(from.join("sub")).unwrap();
        std::fs::write(from.join("a.dll"), "a").unwrap();
        std::fs::write(from.join("sub/b.bin"), "b").unwrap();
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(to.join("a.dll"), "mine").unwrap();
        assert_eq!(link_tree(&from, &to).unwrap(), 1);
        assert_eq!(std::fs::read_to_string(to.join("sub/b.bin")).unwrap(), "b");
        assert_eq!(std::fs::read_to_string(to.join("a.dll")).unwrap(), "mine");
    }
}
