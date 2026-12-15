// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs;

use super::*;
use crate::fragment::tests::fragment;
use crate::project::tests::project;

const CHANGE: i32 = 0;
const CREATE: i32 = 1;

fn mod_dir(root: &Path, name: &str, ffgs: &[(&str, &[u8])]) -> PathBuf {
    let dir = root.join(name);
    fs::create_dir_all(&dir).unwrap();
    for (file, data) in ffgs {
        fs::write(dir.join(file), fragment(file_flags::COMPRESSED, 5, "", data)).unwrap();
    }
    fs::write(dir.join("readme.txt"), name).unwrap();
    dir
}

fn data_of(archive: &Archive, uri: &str) -> Vec<u8> {
    match &archive.files[&hash::asset_id(uri)].data {
        Source::File { path, offset, len } => {
            let bytes = fs::read(path).unwrap();
            let at = usize::try_from(*offset).unwrap();
            bytes[at..at + usize::try_from(*len).unwrap()].to_vec()
        }
        Source::Inline(bytes) => bytes.to_vec(),
    }
}

#[test]
fn mods_become_patch_archives_indexes_new_archives_and_loose_files() {
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join("datas");
    fs::create_dir_all(&game).unwrap();
    let high = mod_dir(tmp.path(), "high", &[("1.ffg", b"HIGH")]);
    let low = mod_dir(tmp.path(), "low", &[("2.ffg", b"LOW"), ("3.ffg", b"NEW")]);
    let high_bytes = project(
        1,
        "High",
        &[(CHANGE, r"menu\title\autoexternal.earc", &[(1, "data://menu/title/a.tif", 0, r"C:\elsewhere\1.ffg")])],
    );
    let low_bytes = project(
        2,
        "Low",
        &[
            (
                CHANGE,
                r"menu\title\autoexternal.earc",
                &[(1, "data://menu/title/a.tif", 0, r"C:\elsewhere\2.ffg"), (2, "data://menu/title/gone.ebex", 0, "")],
            ),
            (CHANGE, r"common\forceexternal.earc", &[(3, "data://common/x.ebex@", 5, "")]),
            (CREATE, r"mods\new.earc", &[(0, "data://mods/new.btex", 0, r"D:\other\3.ffg")]),
        ],
    );
    let (high_project, low_project) = (Project::parse(&high_bytes).unwrap(), Project::parse(&low_bytes).unwrap());
    let mods = [ModDir { dir: &high, project: &high_project }, ModDir { dir: &low, project: &low_project }];
    let out = tmp.path().join("build");
    fs::create_dir_all(out.join("stale")).unwrap();

    let report = build(&mods, &game, &out).unwrap();
    assert_eq!(report.archives, 5, "two patch archives, two indexes, one new archive: {report:?}");
    assert_eq!(report.loose, 1);
    assert_eq!(
        report.skipped,
        ["High: Flagrum hook features need Flagrum's game hook", "Low: Flagrum hook features need Flagrum's game hook"]
    );
    assert!(!out.join("stale").exists(), "the build folder is rebuilt from scratch");

    let patch = earc::read(&out.join("patch/patch1/menu/title/autoexternal.earc")).unwrap();
    assert!(patch.flags & archive_flags::FLAGRUM_MOD_ARCHIVE != 0);
    assert_eq!(data_of(&patch, "data://menu/title/a.tif"), b"HIGH", "the higher mod wins");
    let a = &patch.files[&hash::asset_id("data://menu/title/a.tif")];
    assert_eq!(a.flags & file_flags::AUTOLOAD, 0, "replacements are not autoloaded");
    assert_eq!((a.key, a.size), (5, 4));
    assert_eq!(data_of(&patch, "data://menu/title/gone.ebex"), b"deleted");

    let index = earc::read(&out.join("patch/patch1/patchindex.earc")).unwrap();
    assert!(index.has("data://patch/patch1/menu/title/autoexternal.ebex@"));
    let initial = earc::read(&out.join("patch/patch1_initial/patchindex.earc")).unwrap();
    assert!(initial.has("data://patch/patch1_initial/common/forceexternal.ebex@"));
    assert!(out.join("patch/patch1_initial/common/forceexternal.earc").is_file());

    let created = earc::read(&out.join("mods/new.earc")).unwrap();
    let new = &created.files[&hash::asset_id("data://mods/new.btex")];
    assert_eq!(new.flags & file_flags::PATCHED, 0, "only changes are marked patched");
    assert!(new.flags & file_flags::AUTOLOAD == 0 || new.flags & file_flags::COMPRESSED != 0);
    assert_eq!(fs::read_to_string(out.join("bin/readme.txt")).unwrap(), "high");
}

#[test]
fn the_games_own_archive_at_a_patch_place_stays_under_the_mods() {
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join("datas");
    let base = game.join("patch/patch1/menu/m.earc");
    fs::create_dir_all(base.parent().unwrap()).unwrap();
    let mut original = Archive::new_protected(0);
    original.add_raw("data://menu/kept.ebex", file_flags::AUTOLOAD, b"kept");
    original.add_raw("data://menu/x.ebex", file_flags::AUTOLOAD, b"old");
    original.write(&base).unwrap();

    let dir = mod_dir(tmp.path(), "m", &[]);
    let bytes = project(1, "M", &[(CHANGE, r"menu\m.earc", &[(2, "data://menu/x.ebex", 0, "")])]);
    let p = Project::parse(&bytes).unwrap();
    let out = tmp.path().join("build");
    build(&[ModDir { dir: &dir, project: &p }], &game, &out).unwrap();

    let built = earc::read(&out.join("patch/patch1/menu/m.earc")).unwrap();
    assert_eq!(data_of(&built, "data://menu/kept.ebex"), b"kept");
    assert_eq!(data_of(&built, "data://menu/x.ebex"), b"deleted");
}

#[test]
fn the_stamp_changes_with_the_mods_and_their_order() {
    let tmp = tempfile::tempdir().unwrap();
    let a = mod_dir(tmp.path(), "a", &[("1.ffg", b"A")]);
    let b = mod_dir(tmp.path(), "b", &[]);
    let bytes = project(1, "A", &[(CHANGE, r"x\y.earc", &[(1, "data://x/1.tif", 0, "1.ffg")])]);
    let p = Project::parse(&bytes).unwrap();
    let game = tmp.path().join("datas");
    let one = stamp(&[ModDir { dir: &a, project: &p }, ModDir { dir: &b, project: &p }], &game);
    let swapped = stamp(&[ModDir { dir: &b, project: &p }, ModDir { dir: &a, project: &p }], &game);
    assert_ne!(one, swapped);
    assert_eq!(one, stamp(&[ModDir { dir: &a, project: &p }, ModDir { dir: &b, project: &p }], &game));
    fs::write(a.join("1.ffg"), fragment(0, 0, "", b"CHANGED")).unwrap();
    assert_ne!(one, stamp(&[ModDir { dir: &a, project: &p }, ModDir { dir: &b, project: &p }], &game));
}

#[test]
fn what_flagrum_applied_to_the_game_folder_is_left_out() {
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join("datas");
    let applied = game.join("patch/patch1_initial/menu/a.earc");
    fs::create_dir_all(applied.parent().unwrap()).unwrap();
    let mut flagrums = Archive::new_protected(archive_flags::FLAGRUM_MOD_ARCHIVE);
    flagrums.add_raw("data://menu/old.ebex", file_flags::AUTOLOAD, b"old");
    flagrums.write(&applied).unwrap();
    let mut index = Archive::new_protected(0);
    index.add_raw("data://patch/patch1_initial/menu/a.ebex@", file_flags::AUTOLOAD | file_flags::REFERENCE, b"");
    index.write(&game.join("patch/patch1_initial/patchindex.earc")).unwrap();

    // A mod changing the archive Flagrum built: Flagrum's files are not merged in.
    let dir = mod_dir(tmp.path(), "m", &[]);
    let bytes = project(1, "M", &[(CHANGE, r"menu\a.earc", &[(2, "data://menu/x.ebex", 0, "")])]);
    let p = Project::parse(&bytes).unwrap();
    let out = tmp.path().join("build");
    build(&[ModDir { dir: &dir, project: &p }], &game, &out).unwrap();
    let initial = if is_initial("menu/a.earc") { "patch1_initial" } else { "patch1" };
    let built = earc::read(&out.join(format!("patch/{initial}/menu/a.earc"))).unwrap();
    assert!(!built.has("data://menu/old.ebex"));

    // No mod: the game's index is still shown without Flagrum's reference.
    build(&[], &game, &out).unwrap();
    let index = earc::read(&out.join("patch/patch1_initial/patchindex.earc")).unwrap();
    assert!(index.files.is_empty());
}
