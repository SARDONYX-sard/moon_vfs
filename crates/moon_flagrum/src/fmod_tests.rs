// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::project::tests::project;
use crate::project::{ChangeType, Project};

fn pad(bytes: &mut Vec<u8>) {
    bytes.resize(bytes.len().next_multiple_of(16), 0);
}

/// A package of one mod per `(project bytes, files)`, laid out as Flagrum writes it.
fn package(mods: &[(Vec<u8>, Vec<&[u8]>)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"FMOD");
    out.extend_from_slice(&4u32.to_le_bytes());
    out.extend_from_slice(&u32::try_from(mods.len()).unwrap().to_le_bytes());
    pad(&mut out);
    for (project, files) in mods {
        // Project fixtures: header, id and flags (21 bytes), name, "author", "", "" (33 bytes
        // for a 3-letter name), then the lists; metadata has the lists first.
        let strings = 21..54;
        let mut metadata = project[..strings.start].to_vec();
        metadata.extend_from_slice(&project[strings.end..]);
        metadata.extend_from_slice(&project[strings]);
        out.extend_from_slice(&i32::try_from(metadata.len()).unwrap().to_le_bytes());
        out.extend_from_slice(&metadata);
        pad(&mut out);
        let table_at = out.len();
        out.resize(table_at + 12 * (files.len() + 1), 0);
        pad(&mut out);
        let mut entries = Vec::new();
        for data in std::iter::once(&b"JPEG"[..]).chain(files.iter().copied()) {
            entries.push((out.len() as u64, u32::try_from(data.len()).unwrap()));
            out.extend_from_slice(data);
            pad(&mut out);
        }
        for (i, (at, len)) in entries.into_iter().enumerate() {
            let slot = table_at + 12 * i;
            out[slot..slot + 8].copy_from_slice(&at.to_le_bytes());
            out[slot + 8..slot + 12].copy_from_slice(&len.to_le_bytes());
        }
    }
    out
}

fn fixture(id: u8, name: &str) -> Vec<u8> {
    project(
        id,
        name,
        &[(0, r"menu\a.earc", &[(1, "data://menu/a.tif", 0, r"C:\x\1.ffg"), (3, "data://b.ebex@", 5, "")])],
    )
}

#[test]
fn a_package_becomes_the_folder_flagrum_installs() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Map.fmod");
    let bytes = fixture(7, "Map");
    std::fs::write(&path, package(&[(bytes.clone(), vec![b"FRAGMENT", b"README"])])).unwrap();
    assert!(is_package(&path));

    let out = tmp.path().join("out");
    let mods = unpack(&path, &out).unwrap();
    assert_eq!(mods, [Unpacked { name: "Map".into(), dir: out.clone() }]);
    let project_bytes = crate::project::read(&out).unwrap();
    assert_eq!(project_bytes, bytes, "the project Flagrum would write");
    let p = Project::parse(&project_bytes).unwrap();
    assert_eq!(p.archives[0].kind, ChangeType::Change);
    let fragment = format!("{}.ffg", hash::fragment_hash("data://menu/a.tif"));
    assert_eq!(std::fs::read(out.join(fragment)).unwrap(), b"FRAGMENT");
    assert_eq!(std::fs::read(out.join("readme.txt")).unwrap(), b"README");
    assert_eq!(std::fs::read(out.join(THUMBNAIL)).unwrap(), b"JPEG");
}

#[test]
fn several_mods_get_a_folder_each_and_other_files_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("pack.fmod");
    let mods = [(fixture(1, "One"), vec![&b"1"[..], b"r1"]), (fixture(2, "Two"), vec![&b"2"[..], b"r2"])];
    std::fs::write(&path, package(&mods)).unwrap();
    let out = tmp.path().join("out");
    let unpacked = unpack(&path, &out).unwrap();
    assert_eq!(unpacked.iter().map(|m| m.dir.clone()).collect::<Vec<_>>(), [out.join("One"), out.join("Two")]);
    assert_eq!(std::fs::read(out.join("Two/readme.txt")).unwrap(), b"r2");

    let old = tmp.path().join("old.fmod");
    std::fs::write(&old, b"FMOD\x03\0\0\0\x01\0\0\0").unwrap();
    assert!(unpack(&old, &out).unwrap_err().to_string().contains("version 3"));
    std::fs::write(&old, b"PK\x03\x04 not a package").unwrap();
    assert!(unpack(&old, &out).is_err());
}
