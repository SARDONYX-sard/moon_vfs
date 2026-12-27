// SPDX-License-Identifier: GPL-3.0-or-later

//! Runs of Final Fantasy XV, modded through Flagrum, with the folders Flagrum and the game
//! would have.

use std::path::{Path, PathBuf};

use moon_flagrum::earc::{self, Archive, archive_flags, file_flags};
use moon_flagrum::{FlagrumDir, Guid};

use crate::{GameRegistry, Instance, InstanceConfig, ModKind, ModList, Session};

fn write(path: &Path, bytes: impl AsRef<[u8]>) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// MemoryPack: an object header, then an `int` and UTF-8 strings.
#[derive(Default)]
struct Pack(Vec<u8>);

impl Pack {
    fn u8(&mut self, v: u8) -> &mut Self {
        self.0.push(v);
        self
    }
    fn i32(&mut self, v: i32) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn bytes(&mut self, v: &[u8]) -> &mut Self {
        self.0.extend_from_slice(v);
        self
    }
    fn string(&mut self, v: &str) -> &mut Self {
        let len = i32::try_from(v.len()).unwrap();
        if len == 0 { self.i32(0) } else { self.i32(!len).i32(len).bytes(v.as_bytes()) }
    }
}

/// A Flagrum mod's folder: a project changing `menu/m.earc` (removing `uri`), with id `id`.
fn flagrum_mod(dir: &Path, id: u8, uri: &str) {
    let mut p = Pack::default();
    p.u8(8).bytes(&[id; 16]).i32(0).string(&format!("Mod {id}")).string("a").string("").string("");
    p.i32(1).u8(4).i32(0).string(r"menu\m.earc").i32(0).i32(1);
    p.u8(2).u8(2).string(uri).i32(0);
    p.i32(0);
    write(&dir.join(moon_flagrum::PROJECT_FILE), zstd::stream::encode_all(&p.0[..], 0).unwrap());
    write(&dir.join("thumbnail.jpg"), "jpg");
}

struct Setup {
    _tmp: tempfile::TempDir,
    session: Session,
    datas: PathBuf,
}

/// The game, an instance with two Flagrum mods and a plain one (lowest priority first).
fn setup() -> Setup {
    let tmp = tempfile::tempdir().unwrap();
    let home = crate::AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
    let games = GameRegistry::default();
    let def = games.get("finalfantasyxv").unwrap().clone();
    assert!(def.flagrum && !def.reloaded, "Final Fantasy XV is a Flagrum game");
    let game = tmp.path().join("FINAL FANTASY XV");
    write(&game.join("ffxv_s.exe"), "MZ");
    let datas = game.join("datas");
    std::fs::create_dir_all(&datas).unwrap();
    let instance = Instance::create(&home, &games, "F", InstanceConfig::new("finalfantasyxv", &game)).unwrap();
    assert_eq!(instance.target_dir(), datas);

    let mods = instance.mods_dir();
    flagrum_mod(&mods.join("Low"), 1, "data://menu/low.ebex");
    write(&mods.join("Plain").join("sound/x.sab"), "plain");
    flagrum_mod(&mods.join("High"), 2, "data://menu/high.ebex");
    let mut list = ModList::new();
    for name in ["Low", "Plain", "High"] {
        list.push(name, true, ModKind::Regular);
    }
    instance.create_profile("Default", list).unwrap();
    let session = Session::open(instance, "Default").unwrap();
    Setup { _tmp: tmp, session, datas }
}

#[test]
fn final_fantasy_xv_mods_are_built_for_the_run_and_shown_over_datas() {
    let setup = setup();
    let session = &setup.session;
    assert!(session.overlay().get("project.fproj").is_none(), "projects are not game files");
    assert!(session.overlay().get("sound/x.sab").is_some());

    let plan = session.plan();
    let build = session.instance.flagrum_build_dir();
    assert_eq!(plan.target, setup.datas);
    assert!(!plan.nested);
    assert_eq!(plan.layers, [session.instance.mods_dir().join("Plain"), build.clone()]);

    let run = session.flagrum_run().unwrap();
    let (overlay, skipped) = run.build().unwrap();
    assert!(skipped.is_empty(), "{skipped:?}");
    let patch = earc::read(&build.join("patch/patch1/menu/m.earc")).unwrap();
    assert!(patch.has("data://menu/low.ebex") && patch.has("data://menu/high.ebex"));
    let index = earc::read(&build.join("patch/patch1/patchindex.earc")).unwrap();
    assert!(index.has("data://patch/patch1/menu/m.ebex@"));
    assert_eq!(overlay.winner("sound/x.sab"), Some(0));
    assert_eq!(overlay.winner("patch/patch1/menu/m.earc"), Some(1), "the build is the plan's second layer");

    // Unchanged mods: the build is kept as it is.
    let stamp = build.with_extension("stamp");
    let before = std::fs::metadata(build.join("patch/patch1/menu/m.earc")).unwrap().modified().unwrap();
    run.build().unwrap();
    let after = std::fs::metadata(build.join("patch/patch1/menu/m.earc")).unwrap().modified().unwrap();
    assert_eq!(before, after);
    assert!(stamp.is_file());
}

#[test]
fn mods_applied_by_flagrum_in_the_game_folder_are_left_out_of_a_run() {
    let setup = setup();
    // Flagrum's own work in the game folder: a patch archive and the index referencing it.
    let applied = setup.datas.join("patch/patch1/other/o.earc");
    std::fs::create_dir_all(applied.parent().unwrap()).unwrap();
    let mut archive = Archive::new_protected(archive_flags::FLAGRUM_MOD_ARCHIVE);
    archive.add_raw("data://other/x.ebex", file_flags::AUTOLOAD, b"x");
    archive.write(&applied).unwrap();
    let mut index = Archive::new_protected(0);
    index.add_raw("data://patch/patch1/other/o.ebex@", file_flags::AUTOLOAD | file_flags::REFERENCE, b"");
    index.add_raw("data://patch/patch1/game/g.ebex@", file_flags::AUTOLOAD | file_flags::REFERENCE, b"");
    index.write(&setup.datas.join("patch/patch1/patchindex.earc")).unwrap();

    setup.session.flagrum_run().unwrap().build().unwrap();
    let built = earc::read(&setup.session.instance.flagrum_build_dir().join("patch/patch1/patchindex.earc")).unwrap();
    assert!(!built.has("data://patch/patch1/other/o.ebex@"), "Flagrum's reference is gone");
    assert!(built.has("data://patch/patch1/game/g.ebex@"), "the game's own is kept");
    assert!(built.has("data://patch/patch1/menu/m.ebex@"), "the mods' are added");
}

#[test]
fn flagrums_mods_are_taken_with_their_states() {
    let mut setup = setup();
    let tmp = tempfile::tempdir().unwrap();
    let flagrum = FlagrumDir { root: tmp.path().to_path_buf() };
    let profile = Guid([7; 16]);
    flagrum_mod(&flagrum.mods_dir(profile).join("a"), 1, "data://menu/a.ebex");
    flagrum_mod(&flagrum.mods_dir(profile).join("b"), 3, "data://menu/b.ebex");
    let mut states = Pack::default();
    states.u8(1).i32(2).bytes(&[3; 16]).u8(2).u8(1).u8(0).bytes(&[1; 16]).u8(2).u8(0).u8(0);
    let path = tmp.path().join("profiles").join(profile.to_string()).join("mod_state.zstd");
    write(&path, zstd::stream::encode_all(&states.0[..], 0).unwrap());

    // "Mod 1" is a new name here: the instance's mods are "Low", "Plain" and "High".
    setup.session.instance.config.loader_dir = Some(flagrum.root.clone());
    setup.session.instance.save().unwrap();
    setup.session = Session::open(setup.session.instance.clone(), "Default").unwrap();
    setup.session.rescan_all();
    assert_eq!(setup.session.mods().len(), 3);
    assert!(!setup.session.instance.mods_dir().join("Mod 3").exists());
    use crate::session::ImportProgress::{Linking, Rescanning};
    let events = std::sync::Mutex::new(Vec::new());
    let report = |event| events.lock().unwrap().push(event);
    assert_eq!(setup.session.import_flagrum_with_progress(&report).unwrap(), 2);
    let events = events.into_inner().unwrap();
    let step = |files, total_files| moon_archive::Step { files, total_files, ..Default::default() };
    assert_eq!(events[..4], [Linking(step(0, 2)), Linking(step(1, 2)), Linking(step(2, 2)), Rescanning(step(0, 5))]);
    // The threads of the scan report in any order.
    assert!(events.contains(&Rescanning(step(5, 5))));
    let names: Vec<(&str, bool)> = setup.session.profile.mods.entries().iter().map(|e| (&*e.name, e.enabled)).collect();
    assert_eq!(&names[3..], [("Mod 3", true), ("Mod 1", false)]);
    assert!(setup.session.instance.mods_dir().join("Mod 3").join(moon_flagrum::PROJECT_FILE).is_file());
    assert_eq!(setup.session.import_flagrum().unwrap(), 0, "taken once");
}
