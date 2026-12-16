// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Reloaded-II (GPL-3.0, https://github.com/Reloaded-Project/Reloaded-II):
// - source/Reloaded.Mod.Loader.IO/Config/LoaderConfig.cs (the fields, portable mode, the
//   default folders)
// - source/Reloaded.Mod.Loader.IO/Paths.cs (`%APPDATA%/Reloaded-Mod-Loader-II/ReloadedII.json`)

//! The loader's configuration, `ReloadedII.json`.
//!
//! Reloaded-II's launcher writes it, and the bootstrapper injected into a game reads it to find
//! the loader, the `Apps` folder (one `AppConfig.json` per program) and the `Mods` folder.

use std::{
    borrow::Cow,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::SystemTime,
};

use serde::Deserialize;

use crate::text::{Text, strip_bom};

/// The loader's folder below `%APPDATA%` (fixed: the native bootstrapper has it too).
pub const CONFIG_DIR: &str = "Reloaded-Mod-Loader-II";
/// The loader's configuration in [`CONFIG_DIR`].
pub const CONFIG_FILE: &str = "ReloadedII.json";
/// A file next to the launcher that keeps every folder next to it (portable mode).
pub const PORTABLE_FILE: &str = "portable.txt";
/// The default `Apps` folder, relative to the launcher.
/// The launcher's file name.
pub const LAUNCHER_FILE: &str = "Reloaded-II.exe";
const DEFAULT_APPS: &str = "Apps";
/// The default `Mods` folder, relative to the launcher.
const DEFAULT_MODS: &str = "Mods";

/// The fields of `ReloadedII.json` this crate needs; the rest is ignored.
#[derive(Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
struct Raw<'a> {
    #[serde(borrow)]
    launcher_path: Text<'a>,
    #[serde(borrow)]
    application_config_directory: Text<'a>,
    #[serde(borrow)]
    mod_config_directory: Text<'a>,
    #[serde(borrow)]
    mod_user_config_directory: Text<'a>,
    #[serde(borrow)]
    bootstrapper32_path: Text<'a>,
    #[serde(borrow)]
    bootstrapper64_path: Text<'a>,
}

/// Where Reloaded-II keeps its programs and mods.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderConfig {
    /// `Reloaded-II.exe`; empty when the launcher never ran.
    pub launcher: PathBuf,
    /// The folder of the programs' `AppConfig.json` files.
    pub apps_dir: PathBuf,
    /// The folder the loader reads mods from: what the VFS shows the mods in.
    pub mods_dir: PathBuf,
    /// Per-mod settings, normally User/Mods next to the launcher.
    pub user_configs: PathBuf,
    /// The bootstrapper DLLs for 32 and 64-bit programs (see [`crate::bootstrap`]).
    pub bootstrapper: [PathBuf; 2],
}

impl LoaderConfig {
    /// `%APPDATA%/Reloaded-Mod-Loader-II/ReloadedII.json`.
    pub fn path() -> Option<PathBuf> {
        Some(dirs::config_dir()?.join(CONFIG_DIR).join(CONFIG_FILE))
    }

    /// The user's configuration; `None` when Reloaded-II is not set up (never started).
    ///
    /// Asked for often (every mount plan names the mods folder): kept until the file changes,
    /// so a call costs one file time lookup, not a read and a parse.
    pub fn load() -> Option<Arc<Self>> {
        static CACHE: Mutex<Option<(SystemTime, Option<Arc<LoaderConfig>>)>> = Mutex::new(None);
        let path = Self::path()?;
        let Ok(modified) = std::fs::metadata(&path).and_then(|m| m.modified()) else { return None };
        let mut cache = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((at, config)) = &*cache
            && *at == modified
        {
            return config.clone();
        }
        let config = Self::read(&path).map(Arc::new);
        *cache = Some((modified, config.clone()));
        config
    }

    /// The configuration in the file `path`.
    pub fn read(path: &Path) -> Option<Self> {
        Self::parse(&std::fs::read(path).ok()?)
    }

    /// The configuration in `bytes` (a `ReloadedII.json`).
    ///
    /// As the loader does: in portable mode (a [`PORTABLE_FILE`] next to the launcher), or
    /// when a configured folder does not exist, the folder is the default one next to the
    /// launcher. `None` when neither a launcher nor a mods folder is known.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let raw: Raw<'_> = serde_json::from_slice(strip_bom(bytes)).ok()?;
        let launcher = PathBuf::from(raw.launcher_path.as_str());
        let launcher_dir = launcher.parent().filter(|p| !p.as_os_str().is_empty());
        let portable = launcher_dir.is_some_and(|d| d.join(PORTABLE_FILE).is_file());
        let pick = |configured: &Text<'_>, default: &str| -> Option<PathBuf> {
            let configured = Path::new(configured.as_str());
            if !portable && !configured.as_os_str().is_empty() && configured.is_dir() {
                return Some(configured.to_path_buf());
            }
            launcher_dir.map(|d| d.join(default)).or_else(|| {
                // No launcher: the configured folder even if it is not there yet.
                (!configured.as_os_str().is_empty()).then(|| configured.to_path_buf())
            })
        };
        let mods_dir = pick(&raw.mod_config_directory, DEFAULT_MODS)?;
        let apps_dir = pick(&raw.application_config_directory, DEFAULT_APPS)
            .unwrap_or_else(|| mods_dir.parent().map_or_else(|| PathBuf::from(DEFAULT_APPS), |p| p.join(DEFAULT_APPS)));
        // Written by the launcher; else where the launcher keeps them (`Paths.cs`).
        let bootstrapper = [(&raw.bootstrapper32_path, "x86"), (&raw.bootstrapper64_path, "x64")].map(|(set, arch)| {
            match (set.is_empty(), launcher_dir) {
                (true, Some(dir)) => {
                    dir.join("Loader").join(arch).join("Bootstrapper").join(crate::bootstrap::DLL_FILE)
                }
                _ => PathBuf::from(set.as_str()),
            }
        });
        // Reloaded-II (GPL-3.0)
        // https://github.com/Reloaded-Project/Reloaded-II/blob/4523c1bffadd9fb563d0afa3cee1078b440e006f/source/Reloaded.Mod.Loader.IO/Config/LoaderConfig.cs
        // GetModUserConfigDirectory uses User/Mods in portable mode.
        let user_configs = pick(&raw.mod_user_config_directory, "User/Mods")
            .unwrap_or_else(|| mods_dir.with_file_name("User").join("Mods"));
        Some(Self { launcher, apps_dir, mods_dir, user_configs, bootstrapper })
    }

    /// Reloaded-II installed in `dir` (the folder of `Reloaded-II.exe` and its `Loader`
    /// folder), wherever that is. The user's configuration is used when its launcher is the
    /// one in `dir` (its mods and programs folders are kept); otherwise, or with a
    /// `ReloadedII.json` in `dir` itself, the folders next to the launcher as in portable
    /// mode. `None` when `dir` holds no Reloaded-II.
    pub fn from_dir(dir: &Path) -> Option<Self> {
        let launcher = dir.join(LAUNCHER_FILE);
        if !launcher.is_file() && !dir.join("Loader").is_dir() {
            return None;
        }
        if let Some(own) = Self::read(&dir.join(CONFIG_FILE)) {
            return Some(own);
        }
        if let Some(user) = Self::load()
            && user.launcher_dir().is_some_and(|d| same_dir(d, dir))
        {
            return Some((*user).clone());
        }
        let loader = |arch: &str| dir.join("Loader").join(arch).join("Bootstrapper").join(crate::bootstrap::DLL_FILE);
        Some(Self {
            launcher,
            apps_dir: dir.join(DEFAULT_APPS),
            mods_dir: dir.join(DEFAULT_MODS),
            user_configs: dir.join("User/Mods"),
            bootstrapper: [loader("x86"), loader("x64")],
        })
    }

    /// The launcher's folder, where Reloaded-II keeps the loader (`Loader/x64/...`).
    pub fn launcher_dir(&self) -> Option<&Path> {
        self.launcher.parent().filter(|p| !p.as_os_str().is_empty())
    }
}

/// Whether `a` and `b` are the same folder (compared as Windows does: case and separators
/// ignored).
fn same_dir(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    norm(a) == norm(b)
}

/// `path` written with `\` the way a Reloaded-II config stores it (JSON escapes it again).
pub(crate) fn windows_path(path: &Path) -> Cow<'_, str> {
    let s = path.to_string_lossy();
    if s.contains('/') { Cow::Owned(s.replace('/', "\\")) } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(launcher: &Path, apps: &Path, mods: &Path) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "LauncherPath": launcher,
            "ApplicationConfigDirectory": apps,
            "ModConfigDirectory": mods,
            "ModUserConfigDirectory": apps,
            "ShowConsole": true,
        }))
        .unwrap()
    }

    #[test]
    fn an_install_folder_gives_its_own_loader_and_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Reloaded II");
        assert_eq!(LoaderConfig::from_dir(&dir), None, "no Reloaded-II there");
        std::fs::create_dir_all(dir.join("Loader")).unwrap();
        let loader = LoaderConfig::from_dir(&dir).unwrap();
        assert_eq!((loader.mods_dir, loader.apps_dir), (dir.join("Mods"), dir.join("Apps")));
        assert_eq!(loader.bootstrapper[1], dir.join("Loader/x64/Bootstrapper").join(crate::bootstrap::DLL_FILE));

        // A configuration of its own in the folder wins.
        let mods = tmp.path().join("Elsewhere");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(dir.join(CONFIG_FILE), json(Path::new(""), &mods, &mods)).unwrap();
        assert_eq!(LoaderConfig::from_dir(&dir).unwrap().mods_dir, mods);
        assert!(same_dir(Path::new("D:/A/b/"), Path::new(r"d:\a\B")));
    }

    #[test]
    fn reads_the_configured_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let (apps, mods) = (tmp.path().join("A"), tmp.path().join("M"));
        std::fs::create_dir_all(&apps).unwrap();
        std::fs::create_dir_all(&mods).unwrap();
        let launcher = tmp.path().join("R2/Reloaded-II.exe");
        let config = LoaderConfig::parse(&json(&launcher, &apps, &mods)).unwrap();
        assert_eq!(config.user_configs, apps);
        assert_eq!((config.apps_dir, config.mods_dir), (apps, mods));
        assert_eq!(config.launcher, launcher);
    }

    #[test]
    fn portable_mode_and_missing_folders_fall_back_next_to_the_launcher() {
        let tmp = tempfile::tempdir().unwrap();
        let r2 = tmp.path().join("R2");
        std::fs::create_dir_all(&r2).unwrap();
        let launcher = r2.join("Reloaded-II.exe");
        // Missing folders.
        let config = LoaderConfig::parse(&json(&launcher, &tmp.path().join("x"), &tmp.path().join("y"))).unwrap();
        assert_eq!((config.apps_dir, config.mods_dir), (r2.join("Apps"), r2.join("Mods")));
        // Portable, though the configured folders exist.
        std::fs::write(r2.join(PORTABLE_FILE), "").unwrap();
        let config = LoaderConfig::parse(&json(&launcher, tmp.path(), tmp.path())).unwrap();
        assert_eq!(config.mods_dir, r2.join("Mods"));
        assert_eq!(config.user_configs, r2.join("User/Mods"));
        assert_eq!(config.launcher_dir(), Some(r2.as_path()));
        assert_eq!(config.bootstrapper[1], r2.join("Loader/x64/Bootstrapper/Reloaded.Mod.Loader.Bootstrapper.dll"));
    }

    #[test]
    fn nothing_known_is_none() {
        assert_eq!(LoaderConfig::parse(b"{}"), None);
        assert_eq!(LoaderConfig::parse(b"not json"), None);
    }
}
