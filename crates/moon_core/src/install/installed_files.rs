// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Mod Organizer 2 (https://github.com/ModOrganizer2/modorganizer):
// - src/modinforegular.cpp (the `installedFiles` array of a mod's meta.ini)

//! Which Nexus files a mod is made of: MO2's `[installedFiles]` in `meta.ini`. An update needs
//! the file, not only the page, as a page has main files, options and patches.

use std::path::Path;

use crate::{
    error::{IoAt as _, Result},
    mo2::ini::Ini,
    mod_meta::META_FILE,
};

const SECTION: &str = "installedFiles";

/// The `(mod id, file id)` of the files the mod in `dir` was installed from; empty: not recorded.
pub fn read(dir: &Path) -> Vec<(u64, u64)> {
    std::fs::read_to_string(dir.join(META_FILE)).map(|text| parse(&Ini::parse(&text))).unwrap_or_default()
}

fn parse(ini: &Ini) -> Vec<(u64, u64)> {
    let number = |key: &str| ini.get(SECTION, key)?.parse::<u64>().ok();
    let size = number("size").unwrap_or(0);
    (1..=size)
        // A wrong size must not loop for long.
        .map_while(|i| Some((number(&format!("{i}\\modid"))?, number(&format!("{i}\\fileid"))?)))
        .filter(|&(_, file)| file > 0)
        .collect()
}

/// Record `file` as installed into `dir`; `keep`: beside the files recorded before (a merge).
pub(super) fn record(dir: &Path, file: Option<(u64, u64)>, keep: bool) -> Result<()> {
    let path = dir.join(META_FILE);
    let mut ini = Ini::parse(&std::fs::read_to_string(&path).at(&path)?);
    let old = parse(&ini);
    let mut files = if keep { old.clone() } else { Vec::new() };
    files.extend(file.filter(|f| !files.contains(f)));
    if files == old {
        return Ok(());
    }

    ini.remove_section(SECTION);
    for ((mod_id, file_id), i) in files.iter().zip(1_usize..) {
        ini.set(SECTION, &format!("{i}\\modid"), &mod_id.to_string());
        ini.set(SECTION, &format!("{i}\\fileid"), &file_id.to_string());
    }
    if !files.is_empty() {
        ini.set(SECTION, "size", &files.len().to_string());
    }
    std::fs::write(&path, ini.to_string()).at(&path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_merge_adds_and_a_replacement_starts_over() {
        let tmp = tempfile::tempdir().unwrap();
        let meta = tmp.path().join(META_FILE);
        std::fs::write(&meta, "[General]\nnotes=n\n\n[installedFiles]\n1\\modid=7\n1\\fileid=10\nsize=1\n").unwrap();
        assert_eq!(read(tmp.path()), [(7, 10)]);
        record(tmp.path(), Some((7, 11)), true).unwrap();
        record(tmp.path(), Some((7, 11)), true).unwrap();
        assert_eq!(read(tmp.path()), [(7, 10), (7, 11)]);
        record(tmp.path(), Some((7, 12)), false).unwrap();
        assert_eq!(read(tmp.path()), [(7, 12)]);
        record(tmp.path(), None, false).unwrap();
        assert!(read(tmp.path()).is_empty());
        assert!(std::fs::read_to_string(&meta).unwrap().contains("notes=n"));
    }
}
