// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn entry(uri: &str, flags: u32, data: &'static [u8]) -> Entry {
    Entry {
        uri: uri.to_owned(),
        relative_path: default_relative_path(uri),
        size: 100,
        flags,
        key: 7,
        localization_type: 0,
        locale: 0,
        data: Source::Inline(Cow::Borrowed(data)),
    }
}

#[test]
fn a_written_archive_reads_back_with_its_files_and_data() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("a.earc");
    let mut archive = Archive::new_protected(archive_flags::HAS_LOOSE_DATA | archive_flags::FLAGRUM_MOD_ARCHIVE);
    archive.add(
        "data://menu/a.tif",
        entry("data://menu/a.tif", file_flags::COMPRESSED | file_flags::COMPRESSED_STORED, b"zipped"),
    );
    archive.add("data://menu/a.tif", entry("data://menu/a.tif", 0, b"loses: the first added wins"));
    archive.add_raw("data://menu/gone.ebex", file_flags::AUTOLOAD | file_flags::PATCHED_DELETED, b"deleted");
    archive.add_raw("data://menu/b.ebex@", file_flags::AUTOLOAD | file_flags::REFERENCE, b"");
    archive.write(&path).unwrap();

    assert!(is_flagrum_archive(&path).unwrap());
    let back = read(&path).unwrap();
    assert_eq!(back.files.len(), 3);
    assert!(back.is_protected());
    let a = &back.files[&hash::asset_id("data://menu/a.tif")];
    assert_eq!((a.size, a.key, a.relative_path.as_str()), (100, 7, "menu/a.btex"));
    assert_eq!(a.flags, file_flags::COMPRESSED | file_flags::COMPRESSED_STORED);
    let gone = &back.files[&hash::asset_id("data://menu/gone.ebex")];
    assert_eq!((gone.size, gone.key, gone.uri.as_str()), (7, 0, "data://menu/gone.ebex"));
    let reference = &back.files[&hash::asset_id("data://menu/b.ebex@")];
    assert_eq!(reference.relative_path, "$archives/menu/b.earc");

    let bytes = std::fs::read(&path).unwrap();
    let data = |e: &Entry| match &e.data {
        Source::File { offset, len, .. } => {
            let at = usize::try_from(*offset).unwrap();
            bytes[at..at + usize::try_from(*len).unwrap()].to_vec()
        }
        Source::Inline(_) => unreachable!("read archives point into the file"),
    };
    assert_eq!(data(a), b"zipped");
    assert_eq!(data(gone), b"deleted");
    assert!(data(reference).is_empty());
    assert!(bytes.len().is_multiple_of(BLOCK_SIZE as usize), "data is padded to blocks");
}

#[test]
fn a_read_archive_rewrites_to_the_same_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    let (first, second) = (tmp.path().join("1.earc"), tmp.path().join("2.earc"));
    let mut archive = Archive::new_protected(archive_flags::FLAGRUM_MOD_ARCHIVE);
    archive.add_raw("data://x/one.ebex", file_flags::AUTOLOAD, b"one");
    archive.add_raw("data://x/two.autoext", 0, b"two");
    archive.write(&first).unwrap();
    read(&first).unwrap().write(&second).unwrap();
    assert_eq!(std::fs::read(&first).unwrap(), std::fs::read(&second).unwrap());
}

#[test]
fn uris_and_paths_follow_flagrums_conventions() {
    assert_eq!(stored_uri("data://a/b.gmdl.gfxbin"), "data://a/b.gmdl");
    assert_eq!(stored_uri("data://a/b.exml"), "data://a/b.ebex");
    assert!(matches!(stored_uri("data://a/b.btex"), Cow::Borrowed(_)));
    assert_eq!(default_relative_path("data://a/b.gmtl"), "a/b.gmtl.gfxbin");
    assert_eq!(default_relative_path("data://a/b.sax"), "a/b.win.sab");
    assert_eq!(align_above(0, 8), 8);
    assert_eq!(align_above(8, 8), 16);
    assert_eq!(align_above(9, 8), 16);
}
