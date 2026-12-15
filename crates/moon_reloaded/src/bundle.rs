// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Reloaded-II (GPL-3.0, https://github.com/Reloaded-Project/Reloaded-II):
// - source/Reloaded.Mod.Loader.IO/Config/LoaderConfig.cs (the fields of `ReloadedII.json`)
// - source/Reloaded.Mod.Loader/EntryPoint.cs (the loader needs `reloaded.sharedlib.hooks`)

//! Reloaded-II's loader shipped with moon_vfs, so a game runs its mods without Reloaded-II
//! installed.
//!
//! The package has a `reloaded` folder next to the program:
//!
//! ```text
//! reloaded/x64/moon_reloaded_boot.dll        the bootstrapper (Rust, crate moon_reloaded_boot)
//! reloaded/x64/Reloaded.Mod.Loader.dll ...   the loader (.NET) with its libraries
//! reloaded/x86/...                           the same for 32-bit games
//! reloaded/mods/reloaded.sharedlib.hooks/    the hooks library every loader run needs
//! ```
//!
//! The loader still reads its configuration from `%APPDATA%/Reloaded-Mod-Loader-II`
//! (fixed in the loader). An existing one (Reloaded-II installed) is used as it is; only when
//! there is none is one written, with its folders next to it.

use std::{
    io,
    path::{Path, PathBuf},
};

use crate::loader::{CONFIG_DIR, CONFIG_FILE, windows_path};

/// The package's folder, next to the program.
pub const DIR: &str = "reloaded";
/// The bootstrapper's file name (see crate `moon_reloaded_boot`).
pub const BOOT_FILE: &str = "moon_reloaded_boot.dll";
/// The loader's file name.
pub const LOADER_FILE: &str = "Reloaded.Mod.Loader.dll";
/// The hooks library's mod id (and folder name).
pub const HOOKS_ID: &str = "reloaded.sharedlib.hooks";

/// The shipped loader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundle {
    root: PathBuf,
}

impl Bundle {
    /// The one next to the running program, when it is there; also one folder up, where a
    /// development build's examples and tests run from (`target/debug/examples`).
    pub fn next_to_exe() -> Option<Self> {
        let exe = std::env::current_exe().ok()?;
        exe.ancestors().skip(1).take(2).find_map(|dir| Self::at(&dir.join(DIR)))
    }

    /// The one in `root` (a `reloaded` folder), when its 64-bit loader is there.
    pub fn at(root: &Path) -> Option<Self> {
        let bundle = Self { root: root.to_path_buf() };
        (bundle.boot(true).is_file() && bundle.arch_dir(true).join(LOADER_FILE).is_file()).then_some(bundle)
    }

    /// The folder of the 64-bit (`x64`) or 32-bit loader.
    pub fn arch_dir(&self, x64: bool) -> PathBuf {
        self.root.join(if x64 { "x64" } else { "x86" })
    }

    /// The bootstrapper for a 64-bit (`x64`) or 32-bit program.
    pub fn boot(&self, x64: bool) -> PathBuf {
        self.arch_dir(x64).join(BOOT_FILE)
    }

    /// The shipped hooks library (a mod folder).
    pub fn hooks_dir(&self) -> PathBuf {
        self.root.join("mods").join(HOOKS_ID)
    }

    /// Write `ReloadedII.json` in `config_dir` (Reloaded-II's folder in `%APPDATA%`) when it
    /// has none: this loader, and its folders in `config_dir`. Returns whether it wrote one.
    ///
    /// # Errors
    /// The folders or the file could not be made.
    pub fn ensure_config(&self, config_dir: &Path, launcher: &Path) -> io::Result<bool> {
        let file = config_dir.join(CONFIG_FILE);
        if file.exists() {
            return Ok(false);
        }
        let dirs = ["Apps", "Mods", "User/Mods", "Plugins", "User/Misc"].map(|d| config_dir.join(d));
        for dir in &dirs {
            std::fs::create_dir_all(dir)?;
        }
        let path = |p: &Path| windows_path(p).into_owned();
        let json = serde_json::json!({
            "LoaderPath32": path(&self.arch_dir(false).join(LOADER_FILE)),
            "LoaderPath64": path(&self.arch_dir(true).join(LOADER_FILE)),
            "LauncherPath": path(launcher),
            "Bootstrapper32Path": path(&self.boot(false)),
            "Bootstrapper64Path": path(&self.boot(true)),
            "ApplicationConfigDirectory": path(&dirs[0]),
            "ModConfigDirectory": path(&dirs[1]),
            "ModUserConfigDirectory": path(&dirs[2]),
            "PluginConfigDirectory": path(&dirs[3]),
            "MiscConfigDirectory": path(&dirs[4]),
            "EnabledPlugins": [],
            "FirstLaunch": false,
            "ShowConsole": false,
        });
        std::fs::write(&file, serde_json::to_vec_pretty(&json).unwrap_or_default())?;
        Ok(true)
    }

    /// [`Self::ensure_config`] in the user's Reloaded-II folder, with this program as the
    /// launcher.
    ///
    /// # Errors
    /// As [`Self::ensure_config`]; also when there is no `%APPDATA%`.
    pub fn ensure_user_config(&self) -> io::Result<bool> {
        let config_dir = dirs::config_dir().ok_or_else(|| io::Error::other("no %APPDATA% folder"))?.join(CONFIG_DIR);
        self.ensure_config(&config_dir, &std::env::current_exe()?)
    }

    /// Copy the hooks library into `mods_dir` (the loader's mods folder) when no mod there
    /// has its id. Returns whether it copied it.
    ///
    /// # Errors
    /// A file could not be copied.
    pub fn ensure_hooks(&self, mods_dir: &Path) -> io::Result<bool> {
        let has_hooks = crate::discover::scan_dir(mods_dir).iter().any(|config| {
            std::fs::read(config)
                .ok()
                .and_then(|b| crate::ModConfig::parse(&b).ok().map(|c| c.mod_id.eq_ignore_ascii_case(HOOKS_ID)))
                .unwrap_or(false)
        });
        if has_hooks || !self.hooks_dir().is_dir() {
            return Ok(false);
        }
        copy_tree(&self.hooks_dir(), &mods_dir.join(HOOKS_ID))?;
        Ok(true)
    }
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundle(root: &Path) -> Bundle {
        for arch in ["x64", "x86"] {
            std::fs::create_dir_all(root.join(arch)).unwrap();
            std::fs::write(root.join(arch).join(BOOT_FILE), "").unwrap();
            std::fs::write(root.join(arch).join(LOADER_FILE), "").unwrap();
        }
        let hooks = root.join("mods").join(HOOKS_ID);
        std::fs::create_dir_all(&hooks).unwrap();
        std::fs::write(hooks.join("ModConfig.json"), r#"{"ModId":"reloaded.sharedlib.hooks"}"#).unwrap();
        Bundle::at(root).unwrap()
    }

    #[test]
    fn a_config_is_written_only_when_there_is_none() {
        let tmp = tempfile::tempdir().unwrap();
        let bundle = bundle(&tmp.path().join("reloaded"));
        let config_dir = tmp.path().join("appdata");
        assert!(bundle.ensure_config(&config_dir, Path::new("C:/moon/moon_vfs.exe")).unwrap());
        let config = crate::LoaderConfig::read(&config_dir.join(CONFIG_FILE)).unwrap();
        // Reloaded-II's config holds Windows paths, also when written elsewhere.
        let same = |a: &Path, b: &Path| windows_path(a) == windows_path(b);
        assert!(same(&config.mods_dir, &config_dir.join("Mods")), "{}", config.mods_dir.display());
        assert!(same(&config.bootstrapper[1], &bundle.boot(true)), "{}", config.bootstrapper[1].display());
        assert!(!bundle.ensure_config(&config_dir, Path::new("other.exe")).unwrap());
    }

    #[test]
    fn the_hooks_library_is_copied_once() {
        let tmp = tempfile::tempdir().unwrap();
        let bundle = bundle(&tmp.path().join("reloaded"));
        let mods = tmp.path().join("Mods");
        std::fs::create_dir_all(&mods).unwrap();
        assert!(bundle.ensure_hooks(&mods).unwrap());
        assert!(mods.join(HOOKS_ID).join("ModConfig.json").is_file());
        assert!(!bundle.ensure_hooks(&mods).unwrap());
        assert_eq!(Bundle::at(&tmp.path().join("none")), None);
    }
}
