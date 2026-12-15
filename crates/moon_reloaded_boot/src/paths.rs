// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Reloaded-II (GPL-3.0, https://github.com/Reloaded-Project/Reloaded-II):
// - source/Reloaded.Mod.Loader.Bootstrapper/LoaderConfig.cpp (`LoaderPath32` / `LoaderPath64`,
//   the runtime config next to the loader)

//! Where the pieces the bootstrapper needs are: the loader, its runtime config, and `hostfxr`.
//! Plain functions over paths and bytes, so they are tested on any system.

use std::path::{Path, PathBuf};

/// The loader assembly's file name.
pub const LOADER_FILE: &str = "Reloaded.Mod.Loader.dll";
/// The loader's runtime config, next to it.
pub const RUNTIME_CONFIG_FILE: &str = "Reloaded.Mod.Loader.runtimeconfig.json";

/// The loader and its runtime config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loader {
    /// `Reloaded.Mod.Loader.dll`.
    pub dll: PathBuf,
    /// `Reloaded.Mod.Loader.runtimeconfig.json`.
    pub runtime_config: PathBuf,
}

impl Loader {
    /// The loader in `dir`, when both of its files are there.
    pub fn in_dir(dir: &Path) -> Option<Self> {
        let loader = Self { dll: dir.join(LOADER_FILE), runtime_config: dir.join(RUNTIME_CONFIG_FILE) };
        (loader.dll.is_file() && loader.runtime_config.is_file()).then_some(loader)
    }

    /// The loader `ReloadedII.json` (its bytes, `config`) names for a 64-bit (`x64`) or 32-bit
    /// process, when it is there.
    pub fn from_config(config: &[u8], x64: bool) -> Option<Self> {
        let config = config.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(config);
        let json: serde_json::Value = serde_json::from_slice(config).ok()?;
        let dll = json.get(if x64 { "LoaderPath64" } else { "LoaderPath32" })?.as_str()?;
        Self::in_dir(Path::new(dll).parent()?)
    }
}

/// `LoaderSetupTimeout` of `ReloadedII.json` (its bytes, `config`): how long Reloaded-II's
/// launcher waits for the loader before it lets the game run, in milliseconds.
pub fn setup_timeout(config: &[u8]) -> Option<u32> {
    let config = config.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(config);
    let json: serde_json::Value = serde_json::from_slice(config).ok()?;
    json.get("LoaderSetupTimeout")?.as_u64().and_then(|v| u32::try_from(v).ok())
}

/// The highest release version among `names` (folder names such as `9.0.8`); previews
/// (`10.0.0-rc.1`) only when there is no release.
pub fn highest_version<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let key = |name: &str| -> Option<(bool, Vec<u32>)> {
        let (numbers, pre) = name.split_once('-').map_or((name, false), |(n, _)| (n, true));
        let parts = numbers.split('.').map(|p| p.parse().ok()).collect::<Option<Vec<u32>>>()?;
        Some((!pre, parts))
    };
    names.into_iter().filter_map(|n| Some((key(n)?, n))).max_by(|a, b| a.0.cmp(&b.0)).map(|(_, n)| n)
}

/// `hostfxr.dll` of the .NET installation in `dotnet_root`: the one of the highest version.
pub fn hostfxr_in(dotnet_root: &Path) -> Option<PathBuf> {
    let fxr = dotnet_root.join("host").join("fxr");
    let names: Vec<String> =
        std::fs::read_dir(&fxr).ok()?.flatten().filter_map(|e| e.file_name().into_string().ok()).collect();
    let mut by_version: Vec<&str> = names.iter().map(String::as_str).collect();
    while let Some(best) = highest_version(by_version.iter().copied()) {
        let dll = fxr.join(best).join("hostfxr.dll");
        if dll.is_file() {
            return Some(dll);
        }
        by_version.retain(|n| *n != best);
    }
    None
}

/// The relative address of the entry point of the PE image whose start is `image`.
pub fn entry_rva(image: &[u8]) -> Option<u32> {
    let u32_at = |at: usize| Some(u32::from_le_bytes(image.get(at..at + 4)?.try_into().ok()?));
    if image.get(..2)? != b"MZ" {
        return None;
    }
    let pe = u32_at(0x3C)? as usize;
    if image.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    // Signature (4) + file header (20); the entry point is at 16 in the optional header.
    u32_at(pe + 24 + 16).filter(|&rva| rva != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_highest_release_wins() {
        assert_eq!(highest_version(["8.0.29", "10.0.14", "9.0.8", "10.0.7"]), Some("10.0.14"));
        assert_eq!(highest_version(["11.0.0-rc.1", "10.0.1"]), Some("10.0.1"));
        assert_eq!(highest_version(["11.0.0-rc.1", "junk"]), Some("11.0.0-rc.1"));
        assert_eq!(highest_version([]), None);
    }

    #[test]
    fn hostfxr_of_the_highest_version_present() {
        let tmp = tempfile::tempdir().unwrap();
        let fxr = tmp.path().join("host/fxr");
        for v in ["8.0.1", "9.0.2"] {
            std::fs::create_dir_all(fxr.join(v)).unwrap();
        }
        std::fs::create_dir_all(fxr.join("10.0.0")).unwrap(); // no DLL in it
        std::fs::write(fxr.join("8.0.1/hostfxr.dll"), "").unwrap();
        std::fs::write(fxr.join("9.0.2/hostfxr.dll"), "").unwrap();
        assert_eq!(hostfxr_in(tmp.path()), Some(fxr.join("9.0.2").join("hostfxr.dll")));
    }

    #[test]
    fn loader_from_config_or_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("x64");
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(Loader::in_dir(&dir), None);
        std::fs::write(dir.join(LOADER_FILE), "").unwrap();
        std::fs::write(dir.join(RUNTIME_CONFIG_FILE), "").unwrap();
        let config = serde_json::json!({ "LoaderPath64": dir.join(LOADER_FILE) }).to_string();
        let mut bom = b"\xEF\xBB\xBF".to_vec();
        bom.extend_from_slice(config.as_bytes());
        assert_eq!(Loader::from_config(&bom, true).map(|l| l.dll), Some(dir.join(LOADER_FILE)));
        assert_eq!(Loader::from_config(config.as_bytes(), false), None);
        assert_eq!(setup_timeout(br#"{"LoaderSetupTimeout": 45000}"#), Some(45_000));
        assert_eq!(setup_timeout(b"{}"), None);
    }

    #[test]
    fn entry_point_of_a_pe_image() {
        let mut image = vec![0u8; 0x200];
        image[..2].copy_from_slice(b"MZ");
        image[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        image[0x80..0x84].copy_from_slice(b"PE\0\0");
        image[0x80 + 40..0x80 + 44].copy_from_slice(&0x1234u32.to_le_bytes());
        assert_eq!(entry_rva(&image), Some(0x1234));
        assert_eq!(entry_rva(b"MZ"), None);
    }
}
