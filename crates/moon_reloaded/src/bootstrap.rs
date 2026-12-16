// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Reloaded-II (GPL-3.0, https://github.com/Reloaded-Project/Reloaded-II):
// - source/Reloaded.Mod.Launcher.Lib/Utility/ApplicationLauncher.cs (the launcher starts the
//   program and injects the bootstrapper before it runs)
// - source/Reloaded.Mod.Loader.Bootstrapper/dllmain.cpp (loading the bootstrapper is enough:
//   `DllMain` starts the loader on a thread of its own)
// - source/Reloaded.Mod.Launcher.Lib/Utility/AsiLoaderDeployer.cs (the bootstrapper as an
//   ASI plugin, in the program's folder or its `scripts` / `plugins` folder)
// - source/Reloaded.Mod.Loader.IO/Paths.cs (the bootstrapper's file name)

//! The bootstrapper that brings the loader into a game.
//!
//! Reloaded-II's launcher starts a game suspended and injects its bootstrapper DLL, whose
//! `DllMain` starts the .NET loader. Here the VFS does the same without the launcher: the
//! bootstrapper is a library the VFS loads into the program as soon as it hooks it (see
//! [`inject`]). A game set up with Reloaded-II's "Deploy ASI Loader" loads the bootstrapper as
//! an ASI plugin by itself; then it is not injected a second time.

use std::path::{Path, PathBuf};

use crate::LoaderConfig;

/// The bootstrapper's file name.
pub const DLL_FILE: &str = "Reloaded.Mod.Loader.Bootstrapper.dll";
/// The bootstrapper's file name as an ASI plugin.
pub const ASI_FILE: &str = "Reloaded.Mod.Loader.Bootstrapper.asi";
/// Folders below the program's folder where ASI loaders look for plugins (and the program's
/// folder itself, `""`).
pub const ASI_DIRS: &[&str] = &["", "scripts", "plugins"];

/// Whether the bootstrapper is deployed as an ASI plugin for a program in one of
/// `program_dirs`.
pub fn is_deployed<'p>(program_dirs: impl IntoIterator<Item = &'p Path>) -> bool {
    program_dirs.into_iter().any(|dir| ASI_DIRS.iter().any(|sub| dir.join(sub).join(ASI_FILE).is_file()))
}

/// Whether the overlay path `rel` (`/` separated, relative to the game folder) is the
/// bootstrapper as an ASI plugin, deployed by a mod.
pub fn is_asi_rel(rel: &str) -> bool {
    rel.rsplit('/').next().is_some_and(|name| name.eq_ignore_ascii_case(ASI_FILE))
}

/// The bootstrapper to load into `program` (the one of its bitness): moon_vfs's own (see
/// [`crate::bundle`]) when shipped next to the program, else Reloaded-II's; `None` when
/// neither is there.
pub fn inject(loader: &LoaderConfig, program: &Path) -> Option<PathBuf> {
    inject_with(crate::bundle::Bundle::next_to_exe().as_ref(), loader, program)
}

/// [`inject`] with the shipped loader `bundle`.
pub fn inject_with(bundle: Option<&crate::bundle::Bundle>, loader: &LoaderConfig, program: &Path) -> Option<PathBuf> {
    // Unknown (not readable yet): the games Reloaded-II is used for are 64-bit.
    let x64 = is_64bit(program).unwrap_or(true);
    if let Some(boot) = bundle.map(|b| b.boot(x64)).filter(|b| b.is_file()) {
        return Some(boot);
    }
    let dll = &loader.bootstrapper[usize::from(x64)];
    dll.is_file().then(|| dll.clone())
}

/// Whether `library` (a path) is a bootstrapper: Reloaded-II's or moon_vfs's own.
pub fn is_bootstrapper(library: &Path) -> bool {
    library
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case(DLL_FILE) || n.eq_ignore_ascii_case(crate::bundle::BOOT_FILE))
}

/// Whether the Windows program `program` is 64-bit, from its PE header; `None` when it cannot
/// be read. Only the first page of the file is read.
pub fn is_64bit(program: &Path) -> Option<bool> {
    use std::io::Read as _;
    let mut head = [0u8; 4096];
    let mut file = std::fs::File::open(program).ok()?;
    let len = file.read(&mut head).ok()?;
    pe_machine(&head[..len]).map(|machine| matches!(machine, 0x8664 | 0xAA64))
}

/// The `Machine` field of a PE image's header in `head` (the start of the file).
fn pe_machine(head: &[u8]) -> Option<u16> {
    let u32_at = |at: usize| Some(u32::from_le_bytes(head.get(at..at + 4)?.try_into().ok()?));
    if head.get(..2)? != b"MZ" {
        return None;
    }
    let pe = u32_at(0x3C)? as usize;
    if head.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    Some(u16::from_le_bytes(head.get(pe + 4..pe + 6)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pe(machine: u16) -> Vec<u8> {
        let mut image = vec![0u8; 0x100];
        image[..2].copy_from_slice(b"MZ");
        image[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        image[0x80..0x84].copy_from_slice(b"PE\0\0");
        image[0x84..0x86].copy_from_slice(&machine.to_le_bytes());
        image
    }

    #[test]
    fn found_in_the_asi_folders() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(!is_deployed([tmp.path()]));
        std::fs::create_dir_all(tmp.path().join("scripts")).unwrap();
        std::fs::write(tmp.path().join("scripts").join(ASI_FILE), "").unwrap();
        assert!(is_deployed([Path::new("nowhere"), tmp.path()]));
        assert!(is_asi_rel("P3R/Binaries/Win64/scripts/reloaded.mod.loader.bootstrapper.asi"));
    }

    #[test]
    fn the_bootstrapper_of_the_programs_bitness() {
        let tmp = tempfile::tempdir().unwrap();
        let [x86, x64] = ["x86", "x64"].map(|a| tmp.path().join(a).join(DLL_FILE));
        let loader = LoaderConfig {
            user_configs: Default::default(),
            launcher: PathBuf::new(),
            apps_dir: PathBuf::new(),
            mods_dir: PathBuf::new(),
            bootstrapper: [x86.clone(), x64.clone()],
        };
        let (game32, game64) = (tmp.path().join("old.exe"), tmp.path().join("new.exe"));
        std::fs::write(&game32, pe(0x14C)).unwrap();
        std::fs::write(&game64, pe(0x8664)).unwrap();
        assert_eq!(inject(&loader, &game64), None, "not installed");
        for dll in [&x86, &x64] {
            std::fs::create_dir_all(dll.parent().unwrap()).unwrap();
            std::fs::write(dll, "").unwrap();
        }
        assert_eq!(inject(&loader, &game64), Some(x64));
        assert_eq!(inject(&loader, &game32), Some(x86));
        assert_eq!(is_64bit(&tmp.path().join("gone.exe")), None);
        // A shipped bootstrapper wins over Reloaded-II's.
        let root = tmp.path().join("reloaded");
        let boot = root.join("x64").join(crate::bundle::BOOT_FILE);
        std::fs::create_dir_all(boot.parent().unwrap()).unwrap();
        std::fs::write(&boot, "").unwrap();
        std::fs::write(root.join("x64").join(crate::bundle::LOADER_FILE), "").unwrap();
        let bundle = crate::bundle::Bundle::at(&root);
        assert_eq!(inject_with(bundle.as_ref(), &loader, &game64), Some(boot.clone()));
        assert!(is_bootstrapper(&boot) && is_bootstrapper(Path::new(DLL_FILE)) && !is_bootstrapper(&game64));
        assert_eq!(pe_machine(b"MZ"), None);
    }
}
