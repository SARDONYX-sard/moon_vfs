// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Reloaded-II (GPL-3.0, https://github.com/Reloaded-Project/Reloaded-II):
// - source/Reloaded.Mod.Loader.IO/Config/ApplicationConfig.cs (`AppConfig.json`'s fields,
//   `GetAbsoluteAppLocation`, `AliasAppId`, `GetAllApplications`)
// - source/Reloaded.Mod.Loader/Loader.cs (`FindThisApplication`: the program by its path,
//   then by its id)
// - source/Reloaded.Mod.Launcher.Lib/Commands/Application/AddApplicationCommand.cs (a new
//   program's id and folder)

//! A program's `AppConfig.json`: which mods the loader loads into it (`EnabledMods`).
//!
//! The loader in a game finds its config by the program's path (`AppLocation`), then by its
//! id (the lowercase file name). For a run the config's `EnabledMods` is the manager's load
//! order; every other setting is the user's, kept as it is.

use std::path::{Component, Path, PathBuf};

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::{
    loader::windows_path,
    text::{Text, strip_bom},
};

/// A program's configuration file, in a folder of its own below the `Apps` folder.
pub const FILE_NAME: &str = "AppConfig.json";
/// The field the loader reads the mods to load from.
const ENABLED_MODS: &str = "EnabledMods";

/// The id Reloaded-II gives the program `program`: its file name in lowercase, with its known
/// aliases (Persona 4 Golden's Microsoft Store program is `p4g.exe`).
pub fn app_id(program: &Path) -> String {
    let name = program.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    match name.as_str() {
        "p4pc_dt_mc.exe" => "p4g.exe".to_owned(),
        _ => name,
    }
}

/// The fields that identify a program.
#[derive(Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
struct Head<'a> {
    #[serde(borrow)]
    app_id: Text<'a>,
    #[serde(borrow)]
    app_location: Text<'a>,
}

/// Registered programs still present on disk, resolving relative paths like the loader.
pub fn installed_programs(apps_dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(apps_dir) else { return Vec::new() };
    entries
        .filter_map(|entry| {
            let path = entry.ok()?.path().join(FILE_NAME);
            let bytes = std::fs::read(&path).ok()?;
            let head = serde_json::from_slice::<Head<'_>>(strip_bom(&bytes)).ok()?;
            if head.app_location.is_empty() {
                return None;
            }
            let program = location(&path, &head.app_location);
            program.is_file().then_some(program)
        })
        .collect()
}

/// The `AppConfig.json` in `apps_dir` the loader would use in `program`: the one whose
/// `AppLocation` is `program`, else the one with its id. `None`: Reloaded-II does not know the
/// program yet.
pub fn find(apps_dir: &Path, program: &Path) -> Option<PathBuf> {
    let Ok(entries) = std::fs::read_dir(apps_dir) else { return None };
    let program = normalize(program);
    let id = app_id(&program);
    let mut by_id = None;
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path().join(FILE_NAME);
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let Ok(head) = serde_json::from_slice::<Head<'_>>(strip_bom(&bytes)) else { continue };
        if !head.app_location.is_empty() && same_path(&location(&path, &head.app_location), &program) {
            return Some(path);
        }
        if by_id.is_none() && head.app_id.eq_ignore_ascii_case(&id) {
            by_id = Some(path);
        }
    }
    by_id
}

/// Where a new program's config goes: `<apps_dir>/<app id>/AppConfig.json`.
pub fn new_path(apps_dir: &Path, program: &Path) -> PathBuf {
    apps_dir.join(app_id(program)).join(FILE_NAME)
}

/// A program a run is for.
#[derive(Debug, Clone, Copy)]
pub struct RunApp<'p> {
    /// The program's id (see [`app_id`]).
    pub app_id: &'p str,
    /// Name shown in Reloaded-II, for a new config.
    pub name: &'p str,
    /// The program.
    pub program: &'p Path,
}

/// The `AppConfig.json` of a run: `previous` (the file as it is, if any) with `EnabledMods`
/// set to `enabled` (in load order). Ids enabled before that `managed` does not claim (mods
/// installed with Reloaded-II itself) stay enabled, first. Without a readable `previous`, a
/// new config for `app`.
pub fn run_config(
    previous: Option<&[u8]>,
    app: RunApp<'_>,
    enabled: &[&str],
    managed: impl Fn(&str) -> bool,
) -> Vec<u8> {
    let mut config = previous
        .and_then(|bytes| serde_json::from_slice::<Map<String, Value>>(strip_bom(bytes)).ok())
        .unwrap_or_else(|| new_config(app));
    let mut ids: Vec<Value> = Vec::with_capacity(enabled.len());
    if let Some(Value::Array(before)) = config.get_mut(ENABLED_MODS) {
        let kept = std::mem::take(before)
            .into_iter()
            .filter(|v| v.as_str().is_some_and(|id| !managed(id) && !enabled.contains(&id)));
        ids.extend(kept);
    }
    ids.extend(enabled.iter().map(|&id| Value::from(id)));
    config.insert(ENABLED_MODS.to_owned(), Value::Array(ids));
    // A program that moved (another drive): the config still matches by id, but mods read the
    // game from `AppLocation`, and one reading the program's version there fails on a path
    // that is gone. Only a gone one is replaced: an existing one may be the real program of a
    // game started through a stub (an Unreal game's root program starts its `Binaries` one).
    // A relative one is relative to the config's folder (portable setups): kept.
    let current = config.get("AppLocation").and_then(Value::as_str).map(Path::new);
    if current.is_none_or(|at| at.is_absolute() && !at.is_file()) {
        config.insert("AppLocation".to_owned(), windows_path(app.program).into());
    }
    // Indented like Reloaded-II's own files: the user may read or edit it.
    serde_json::to_vec_pretty(&config).unwrap_or_default()
}

/// The config Reloaded-II's launcher makes for a program added to it.
fn new_config(app: RunApp<'_>) -> Map<String, Value> {
    let mut config = Map::new();
    config.insert("AppId".to_owned(), app.app_id.into());
    config.insert("AppName".to_owned(), app.name.into());
    config.insert("AppLocation".to_owned(), windows_path(app.program).into());
    config.insert("AppArguments".to_owned(), "".into());
    config.insert("AppIcon".to_owned(), "Icon.png".into());
    config.insert("AutoInject".to_owned(), false.into());
    config.insert("SortedMods".to_owned(), Value::Array(Vec::new()));
    config
}

/// The absolute place of `location` (an `AppLocation`) read from the config file `config`:
/// relative to the config's folder, or to its drive when it starts with `\`.
fn location(config: &Path, location: &str) -> PathBuf {
    let location = Path::new(location);
    let base = config.parent().unwrap_or(Path::new(""));
    if location.has_root() && !location.is_absolute() {
        // `\Games\x.exe`: on the config's drive.
        let drive: PathBuf = base.components().take_while(|c| matches!(c, Component::Prefix(_))).collect();
        return normalize(&drive.join(location));
    }
    normalize(&base.join(location))
}

/// `path` with `.` and `..` resolved without touching the disk.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// Whether two normalized paths name the same file on Windows (case is ignored).
fn same_path(a: &Path, b: &Path) -> bool {
    a.components().count() == b.components().count()
        && a.components().zip(b.components()).all(|(x, y)| x.as_os_str().eq_ignore_ascii_case(y.as_os_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, json: &serde_json::Value) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, serde_json::to_vec(json).unwrap()).unwrap();
    }

    #[test]
    fn ids_are_lowercase_file_names_with_aliases() {
        assert_eq!(app_id(Path::new("C:/Games/P5R/P5R.exe")), "p5r.exe");
        assert_eq!(app_id(Path::new("p4pc_DT_mc.exe")), "p4g.exe");
    }

    #[test]
    fn finds_the_program_by_path_then_by_id() {
        let tmp = tempfile::tempdir().unwrap();
        let apps = tmp.path().join("Apps");
        let game = tmp.path().join("Games/FFXVI/ffxvi.exe");
        // Same id, another copy of the game: only a fallback.
        write(
            &apps.join("ffxvi.exe/AppConfig.json"),
            &serde_json::json!({"AppId": "ffxvi.exe", "AppLocation": "D:/Other/ffxvi.exe"}),
        );
        assert_eq!(find(&apps, &game), Some(apps.join("ffxvi.exe/AppConfig.json")));
        // A config whose (relative) location is this program wins.
        let rel = "../../Games/./FFXVI/FFXVI.EXE";
        write(
            &apps.join("ffxvi.exe_dup/AppConfig.json"),
            &serde_json::json!({"AppId": "ffxvi.exe_dup", "AppLocation": rel}),
        );
        assert_eq!(find(&apps, &game), Some(apps.join("ffxvi.exe_dup/AppConfig.json")));
        assert_eq!(find(&apps, &tmp.path().join("p3r.exe")), None);
        assert_eq!(new_path(&apps, Path::new("x/P3R.exe")), apps.join("p3r.exe").join(FILE_NAME));
    }

    #[test]
    fn a_run_sets_enabled_mods_and_keeps_the_rest() {
        let before = serde_json::json!({
            "AppId": "p5r.exe",
            "AppLocation": "C:\\P5R\\P5R.exe",
            "EnabledMods": ["reloaded.sharedlib.hooks", "managed.old", "p5rpc.modloader"],
            "PluginData": {"x": 1},
            "SomethingNewer": true
        });
        let previous = serde_json::to_vec(&before).unwrap();
        let app = RunApp { app_id: "p5r.exe", name: "P5R", program: Path::new("C:/P5R/P5R.exe") };
        let managed = |id: &str| id.starts_with("managed.");
        let out = run_config(Some(&previous), app, &["p5rpc.modloader", "managed.new"], managed);
        let out: serde_json::Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(
            out["EnabledMods"],
            serde_json::json!(["reloaded.sharedlib.hooks", "p5rpc.modloader", "managed.new"])
        );
        assert_eq!(
            (&out["PluginData"], &out["SomethingNewer"]),
            (&serde_json::json!({"x": 1}), &serde_json::json!(true))
        );
        assert_eq!(out["AppLocation"], "C:\\P5R\\P5R.exe");
    }

    #[cfg(windows)]
    #[test]
    fn a_moved_program_gets_its_new_location() {
        let previous =
            serde_json::to_vec(&serde_json::json!({"AppId": "game.exe", "AppLocation": "D:\\Old\\game.exe"}));
        let app = RunApp { app_id: "game.exe", name: "Game", program: Path::new("F:/New/game.exe") };
        let out = run_config(Some(&previous.unwrap()), app, &[], |_| false);
        let out: serde_json::Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(out["AppLocation"], "F:\\New\\game.exe");
    }

    #[test]
    fn without_a_config_a_new_one_is_made() {
        let app = RunApp { app_id: "p3r.exe", name: "Persona 3 Reload", program: Path::new("C:/P3R/P3R.exe") };
        let out: serde_json::Value = serde_json::from_slice(&run_config(None, app, &["a"], |_| false)).unwrap();
        assert_eq!((out["AppId"].as_str(), out["AppLocation"].as_str()), (Some("p3r.exe"), Some("C:\\P3R\\P3R.exe")));
        assert_eq!(out["EnabledMods"], serde_json::json!(["a"]));
    }
}
