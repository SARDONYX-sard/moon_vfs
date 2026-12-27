// SPDX-License-Identifier: GPL-3.0-or-later

//! Runs of the Reloaded-II games: Persona 5 Royal, Final Fantasy XVI and Persona 3 Reload,
//! each with the folders Reloaded-II and the game would have (Final Fantasy XV is modded
//! through Flagrum: see `flagrum_tests`).

use std::path::{Path, PathBuf};

use moon_reloaded::{LoaderConfig, bootstrap};
use serde_json::{Value, json};

use crate::{GameRegistry, Instance, InstanceConfig, ModKind, ModList, Session};

/// A mod: folder name, enabled, and its `ModConfig.json` files `(path in the mod, id,
/// dependencies)`.
type Mod<'a> = (&'a str, bool, &'a [(&'a str, &'a str, &'a [&'a str])]);

#[test]
fn saving_and_reopening_a_loader_path_does_not_import_mods() {
    let mut setup = setup("persona5royal", &[]);
    let instance = &mut setup.session.instance;
    instance.config.loader_dir = Some(setup.loader.mods_dir.parent().unwrap().to_owned());
    for id in ["p5r.exe", "other.exe"] {
        write(
            &setup.loader.mods_dir.join(id).join("ModConfig.json"),
            json!({"ModId": id, "SupportedAppId": [id]}).to_string(),
        );
    }
    instance.save().unwrap();
    setup.session = Session::open(instance.clone(), "Default").unwrap();
    setup.session.rescan_all();
    assert!(!setup.mods.join("p5r.exe").exists());
    assert!(setup.session.mods().is_empty());
    assert_eq!(setup.session.import_reloaded().unwrap(), 1);
    assert_eq!(setup.session.import_reloaded_with_progress(&|_| panic!("already imported")).unwrap(), 0);
}

struct Setup {
    _tmp: tempfile::TempDir,
    session: Session,
    loader: LoaderConfig,
    game: PathBuf,
    mods: PathBuf,
}

fn write(path: &Path, bytes: impl AsRef<[u8]>) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// The first bytes of a 64-bit Windows program.
fn pe64() -> Vec<u8> {
    let mut image = vec![0u8; 0x100];
    image[..2].copy_from_slice(b"MZ");
    image[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
    image[0x80..0x84].copy_from_slice(b"PE\0\0");
    image[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
    image
}

/// Reloaded-II installed (no mods of its own), the game `id` with its program, an instance
/// with `mods` (lowest priority first), and its session.
fn setup(id: &str, mods: &[Mod<'_>]) -> Setup {
    let tmp = tempfile::tempdir().unwrap();
    let home = crate::AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
    let games = GameRegistry::default();
    let def = games.get(id).unwrap().clone();
    assert!(def.reloaded, "{id} is a Reloaded-II game");

    let r2 = tmp.path().join("Reloaded-II");
    let loader = LoaderConfig {
        user_configs: r2.join("User/Mods"),
        launcher: r2.join("Reloaded-II.exe"),
        apps_dir: r2.join("Apps"),
        mods_dir: r2.join("Mods"),
        bootstrapper: ["x86", "x64"].map(|a| r2.join("Loader").join(a).join("Bootstrapper").join(bootstrap::DLL_FILE)),
    };
    loader.bootstrapper.iter().for_each(|dll| write(dll, ""));
    std::fs::create_dir_all(&loader.mods_dir).unwrap();

    let game = tmp.path().join(&def.name);
    write(&game.join(&def.executables[0].binary), pe64());
    let mut config = InstanceConfig::new(id, &game);
    // The instance's target as Reloaded-II's configuration would give it.
    config.data_dir = Some(loader.mods_dir.to_string_lossy().into_owned());
    let instance = Instance::create(&home, &games, "I", config).unwrap();
    assert_eq!(instance.target_dir(), loader.mods_dir);

    let mut list = ModList::new();
    for &(name, enabled, configs) in mods {
        for &(rel, mod_id, deps) in configs {
            let json = json!({ "ModId": mod_id, "ModName": mod_id, "ModDll": "x.dll", "ModDependencies": deps });
            write(&instance.mods_dir().join(name).join(rel), json.to_string());
        }
        list.push(name, enabled, ModKind::Regular);
    }
    instance.create_profile("Default", list).unwrap();
    let mods = instance.mods_dir();
    let session = Session::open(instance, "Default").unwrap();
    Setup { _tmp: tmp, session, loader, game, mods }
}

#[test]
fn settings_find_all_manifests_in_a_disabled_package() {
    let mut setup = setup(
        "persona5royal",
        &[(
            "Pack",
            false,
            &[
                ("first/ModConfig.json", "first", &[]),
                ("second/ModConfig.json", "second", &[]),
                ("second/nested/ModConfig.json", "ignored", &[]),
            ],
        )],
    );
    setup.session.rescan_all();
    let id = setup.session.mods().find("Pack").unwrap().id;
    let mut paths = setup.session.reloaded_manifests(id);
    paths.sort();
    assert_eq!(paths, ["first", "second"].map(|dir| setup.mods.join("Pack").join(dir).join("ModConfig.json")));
}

/// The run's `AppConfig.json`: its path and content.
fn app_config(setup: &Setup) -> (PathBuf, Value) {
    let mut files = setup.session.reloaded_files_for(&setup.loader);
    assert_eq!(files.len(), 1);
    let (path, bytes) = files.pop().unwrap();
    (path, serde_json::from_slice(&bytes).unwrap())
}

#[test]
fn persona_5_royal_mods_get_folders_of_their_own_and_load_after_their_dependencies() {
    let setup = setup(
        "persona5royal",
        &[
            ("Costume", true, &[("ModConfig.json", "p5r.costume", &["p5rpc.modloader"])]),
            ("Essentials", true, &[("ModConfig.json", "p5rpc.modloader", &["reloaded.sharedlib.hooks"])]),
            ("Off", false, &[("ModConfig.json", "p5r.off", &[])]),
        ],
    );
    let session = &setup.session;
    // Every mod in its own folder of Reloaded-II's mods folder: no `ModConfig.json` clash.
    let plan = session.plan();
    assert!(plan.nested);
    let files = plan.files(session.overlay());
    let got: Vec<(&str, &Path)> = files.iter().map(|f| (f.rel.as_str(), f.source.as_path())).collect();
    let (costume, essentials) =
        (setup.mods.join("Costume/ModConfig.json"), setup.mods.join("Essentials/ModConfig.json"));
    assert_eq!(
        got,
        [("Costume/ModConfig.json", costume.as_path()), ("Essentials/ModConfig.json", essentials.as_path())]
    );

    // The mod's own files, looked up in its folder: the files panel lists them.
    let costume_id = session.mods().entries().iter().find(|e| &*e.name == "Costume").unwrap().id;
    assert_eq!(session.file_conflicts(costume_id).unique.len(), 1);

    // No config yet: one is made for the program, as Reloaded-II's "Add Application".
    let (path, config) = app_config(&setup);
    assert_eq!(path, setup.loader.apps_dir.join("p5r.exe").join("AppConfig.json"));
    assert_eq!(config["AppId"], "p5r.exe");
    assert_eq!(config["AppLocation"], setup.game.join("P5R.exe").to_string_lossy().replace('/', "\\"));
    assert_eq!(config["EnabledMods"], json!(["p5rpc.modloader", "p5r.costume"]), "dependency first, disabled left out");

    // The loader is injected into the program, as Reloaded-II's launcher does.
    let rule = session.injection(&setup.loader).unwrap();
    assert_eq!((rule.process.as_str(), rule.libraries.len()), ("P5R.exe", 1));
    assert_eq!(PathBuf::from(&rule.libraries[0]), setup.loader.bootstrapper[1]);
    assert_eq!(session.bootstrap_problem(&setup.loader), None);

    // The hooks library is installed nowhere: said before the run.
    assert_eq!(
        session.reloaded_warnings_with(&[]),
        ["p5rpc.modloader needs reloaded.sharedlib.hooks, which is not installed"]
    );
    let hooks = json!({ "ModId": "Reloaded.SharedLib.Hooks" }).to_string().into_bytes();
    assert!(session.reloaded_warnings_with(&[hooks]).is_empty(), "installed with Reloaded-II itself");
}

#[test]
fn final_fantasy_xvi_keeps_the_users_config_and_its_own_mods() {
    let setup = setup(
        "finalfantasyxvi",
        &[
            ("Loader Old", true, &[("ModConfig.json", "ffxvi.modloader", &[])]),
            ("Faith", true, &[("ModConfig.json", "ffxvi.faith", &["ffxvi.modloader"])]),
            ("Loader New", true, &[("ModConfig.json", "FFXVI.ModLoader", &[])]),
            ("Off", false, &[("ModConfig.json", "ffxvi.off", &[])]),
        ],
    );
    // Reloaded-II knows the game under another id ("_dup"): found by its path.
    let path = setup.loader.apps_dir.join("ffxvi.exe_dup").join("AppConfig.json");
    let before = json!({
        "AppId": "ffxvi.exe_dup",
        "AppLocation": setup.game.join("ffxvi.exe"),
        "AppArguments": "-windowed",
        "EnabledMods": ["reloaded.sharedlib.hooks", "ffxvi.off", "ffxvi.faith"],
        "PluginData": { "Kept": true },
    });
    write(&path, before.to_string());

    let (written, config) = app_config(&setup);
    assert_eq!(written, path);
    // Reloaded-II's own mod stays; the mod disabled here is no longer enabled.
    assert_eq!(config["EnabledMods"], json!(["reloaded.sharedlib.hooks", "FFXVI.ModLoader", "ffxvi.faith"]));
    assert_eq!((&config["AppArguments"], &config["PluginData"]), (&json!("-windowed"), &json!({ "Kept": true })));
    assert_eq!(
        setup.session.reloaded_warnings_with(&[]),
        ["Two enabled mods have the id ffxvi.modloader: Reloaded-II loads only one of them, either; disable one"]
    );
}

#[test]
fn persona_3_reload_with_the_asi_loader_and_a_folder_of_mods() {
    let setup = setup(
        "persona3reload",
        &[(
            "Pack",
            true,
            &[
                ("p3rpc.essentials/ModConfig.json", "p3rpc.essentials", &[]),
                ("p3rpc.music/ModConfig.json", "p3rpc.music", &["p3rpc.essentials"]),
                // Inside a mod: one of its files, not a mod.
                ("p3rpc.music/bundled/ModConfig.json", "bundled.copy", &[]),
            ],
        )],
    );
    let (_, config) = app_config(&setup);
    assert_eq!(config["EnabledMods"], json!(["p3rpc.essentials", "p3rpc.music"]));
    assert!(setup.session.overlay().get("pack/p3rpc.music/modconfig.json").is_some());

    // Reloaded-II's "Deploy ASI Loader" done: the game loads the bootstrapper itself.
    assert!(setup.session.injection(&setup.loader).is_some());
    write(&setup.game.join("P3R/Binaries/Win64/scripts").join(bootstrap::ASI_FILE), "");
    assert_eq!(setup.session.injection(&setup.loader), None);
    assert_eq!(setup.session.bootstrap_problem(&setup.loader), None);
}

#[test]
fn final_fantasy_xvi_without_the_bootstrapper_cannot_run() {
    let setup = setup("finalfantasyxvi", &[("Mod", true, &[("ModConfig.json", "ffxvi.mod", &[])])]);
    let (path, config) = app_config(&setup);
    assert_eq!(path, setup.loader.apps_dir.join("ffxvi.exe").join("AppConfig.json"));
    assert_eq!(config["EnabledMods"], json!(["ffxvi.mod"]));

    std::fs::remove_file(&setup.loader.bootstrapper[1]).unwrap();
    assert_eq!(setup.session.injection(&setup.loader), None);
    let problem = setup.session.bootstrap_problem(&setup.loader).unwrap();
    assert!(problem.contains(bootstrap::DLL_FILE), "{problem}");
    // Only the 64-bit one matters for the 64-bit program.
    assert!(problem.contains("x64"), "{problem}");
}

#[test]
fn a_games_mods_are_taken_from_reloaded_ii() {
    let mut setup = setup("persona5royal", &[("Mine", true, &[("ModConfig.json", "my.mod", &[])])]);
    let mods = setup.loader.mods_dir.clone();
    let config =
        |id: &str, lib: bool| json!({ "ModId": id, "SupportedAppId": ["p5r.exe"], "IsLibrary": lib }).to_string();
    write(&mods.join("Essentials/ModConfig.json"), config("p5rpc.modloader", false));
    write(&mods.join("Essentials/data/a.cpk"), "cpk");
    write(&mods.join("Costume/ModConfig.json"), config("p5r.costume", false));
    write(&mods.join("Lib/ModConfig.json"), config("p5rpc.lib", true));
    let app =
        json!({ "AppId": "p5r.exe", "AppLocation": setup.game.join("P5R.exe"), "EnabledMods": ["p5rpc.modloader"] });
    write(&setup.loader.apps_dir.join("p5r.exe/AppConfig.json"), app.to_string());

    // `LoaderConfig::load` reads the user's own Reloaded-II: the plan is checked directly.
    let plan = moon_reloaded::import::plan(&setup.loader, &setup.game.join("P5R.exe"));
    let got: Vec<(&str, bool)> = plan.iter().map(|m| (m.folder.as_str(), m.enabled)).collect();
    assert_eq!(got, [("Essentials", true), ("Costume", false)], "libraries stay in Reloaded-II");
    for m in &plan {
        moon_reloaded::import::link_tree(&m.dir, &setup.mods.join(&m.folder)).unwrap();
        setup.session.profile.mods.push(&m.folder, m.enabled, ModKind::Regular);
    }
    setup.session.rescan_all();
    assert_eq!(std::fs::read_to_string(setup.mods.join("Essentials/data/a.cpk")).unwrap(), "cpk");
    let (_, app) = app_config(&setup);
    assert_eq!(app["EnabledMods"], json!(["my.mod", "p5rpc.modloader"]));
}

#[test]
fn other_games_are_not_nested() {
    let tmp = tempfile::tempdir().unwrap();
    let home = crate::AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
    let games = GameRegistry::default();
    let instance = Instance::create(&home, &games, "S", InstanceConfig::new("skyrimse", tmp.path())).unwrap();
    instance.create_profile("Default", ModList::new()).unwrap();
    let session = Session::open(instance, "Default").unwrap();
    assert!(!session.plan().nested && session.reloaded_problem().is_none() && session.reloaded_warnings().is_empty());
}
