// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Reloaded-II (GPL-3.0, https://github.com/Reloaded-Project/Reloaded-II):
// - source/Reloaded.Mod.Installer.DependencyInstaller/DependencyInstaller.cs (the runtimes the
//   loader's runtime config asks for; a Desktop runtime brings the base one; the installers'
//   `/install /quiet /norestart`)

//! The .NET runtime the loader runs on, and installing it when it is missing.
//!
//! The loader's `Reloaded.Mod.Loader.runtimeconfig.json` names its frameworks
//! (`Microsoft.NETCore.App` and `Microsoft.WindowsDesktop.App`, a major and minor version);
//! with `rollForward: Minor` any later patch or minor of the same major runs it, but not
//! another major. Microsoft's Desktop runtime installer brings both.

use std::path::{Path, PathBuf};

use serde::Deserialize;

/// A framework the loader needs: its name and version (`9.0.8`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Framework {
    /// `Microsoft.NETCore.App` or `Microsoft.WindowsDesktop.App`.
    pub name: String,
    /// The version the runtime config names.
    pub version: String,
}

impl Framework {
    /// `(major, minor)` of [`Self::version`].
    fn major_minor(&self) -> Option<(u32, u32)> {
        let mut parts = self.version.split(['.', '-']).map(str::parse::<u32>);
        Some((parts.next()?.ok()?, parts.next()?.ok()?))
    }

    /// Whether a version of this framework in `installed` (folder names below
    /// `shared/<name>`) runs it: the same major, and a minor (then patch) not lower.
    pub fn satisfied_by<'a>(&self, installed: impl IntoIterator<Item = &'a str>) -> bool {
        let Some((major, minor)) = self.major_minor() else { return false };
        let want = parse(&self.version);
        installed.into_iter().filter(|v| !v.contains('-')).any(|v| {
            let have = parse(v);
            have.first() == Some(&major) && have.get(1).is_some_and(|&m| m >= minor) && have >= want
        })
    }
}

fn parse(version: &str) -> Vec<u32> {
    version.split('-').next().unwrap_or("").split('.').filter_map(|p| p.parse().ok()).collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    runtime_options: Options,
}

#[derive(Deserialize)]
struct Options {
    #[serde(default)]
    framework: Option<Entry>,
    #[serde(default)]
    frameworks: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    name: String,
    version: String,
}

/// The frameworks a runtime config (its bytes) names.
pub fn required(runtime_config: &[u8]) -> Vec<Framework> {
    let Ok(config) = serde_json::from_slice::<Config>(crate::text::strip_bom(runtime_config)) else {
        return Vec::new();
    };
    let options = config.runtime_options;
    options
        .framework
        .into_iter()
        .chain(options.frameworks)
        .map(|e| Framework { name: e.name, version: e.version })
        .collect()
}

/// Where .NET is installed for 64-bit (`x64`) or 32-bit programs: `DOTNET_ROOT`, else the
/// default folder (what the bootstrapper also tries).
pub fn dotnet_root(x64: bool) -> Option<PathBuf> {
    if let Some(root) = std::env::var_os(if x64 { "DOTNET_ROOT" } else { "DOTNET_ROOT(x86)" }) {
        return Some(PathBuf::from(root));
    }
    let program_files = if x64 { "ProgramW6432" } else { "ProgramFiles(x86)" };
    std::env::var_os(program_files)
        .or_else(|| std::env::var_os("ProgramFiles"))
        .map(|p| PathBuf::from(p).join("dotnet"))
}

/// The frameworks of the runtime config `runtime_config` (a file) missing from the .NET
/// installation in `root`.
pub fn missing(runtime_config: &Path, root: &Path) -> Vec<Framework> {
    let Ok(bytes) = std::fs::read(runtime_config) else { return Vec::new() };
    required(&bytes)
        .into_iter()
        .filter(|f| {
            let names: Vec<String> = std::fs::read_dir(root.join("shared").join(&f.name))
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .collect();
            !f.satisfied_by(names.iter().map(String::as_str))
        })
        .collect()
}

/// The installer to download for the `missing` frameworks: the Desktop runtime (which brings
/// the base one) when it is among them, else the base runtime. `(product, major.minor)`, as
/// in Microsoft's download paths (`WindowsDesktop`, `9.0`).
pub fn installer(missing: &[Framework]) -> Option<(&'static str, String)> {
    let desktop = missing.iter().any(|f| f.name == "Microsoft.WindowsDesktop.App");
    let product = if desktop { "WindowsDesktop" } else { "Runtime" };
    // The highest version any of them asks for: one installer serves all.
    let (major, minor) = missing.iter().filter_map(Framework::major_minor).max()?;
    Some((product, format!("{major}.{minor}")))
}

/// The URL of the file naming the latest patch of `product` `channel` (`9.0`).
pub fn latest_version_url(product: &str, channel: &str) -> String {
    format!("https://builds.dotnet.microsoft.com/dotnet/{product}/{channel}/latest.version")
}

/// The installer's URL of `product` at `version`, for 64-bit (`x64`) or 32-bit programs.
pub fn installer_url(product: &str, version: &str, x64: bool) -> String {
    let file = if product == "WindowsDesktop" { "windowsdesktop-runtime" } else { "dotnet-runtime" };
    let arch = if x64 { "x64" } else { "x86" };
    format!("https://builds.dotnet.microsoft.com/dotnet/{product}/{version}/{file}-{version}-win-{arch}.exe")
}

/// The version in a `latest.version` file (its last word: older files have a commit first).
pub fn parse_latest(text: &str) -> Option<&str> {
    text.split_whitespace().last().filter(|v| v.chars().next().is_some_and(|c| c.is_ascii_digit()))
}

/// The installer's arguments for an unattended install.
pub const INSTALLER_ARGS: [&str; 3] = ["/install", "/quiet", "/norestart"];

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = r#"{"runtimeOptions":{"tfm":"net9.0","rollForward":"Minor","frameworks":[
        {"name":"Microsoft.NETCore.App","version":"9.0.8"},
        {"name":"Microsoft.WindowsDesktop.App","version":"9.0.8"}]}}"#;

    #[test]
    fn the_same_major_at_or_above_the_version_runs_it() {
        let f = &required(CONFIG.as_bytes())[1];
        assert_eq!(f.name, "Microsoft.WindowsDesktop.App");
        assert!(f.satisfied_by(["8.0.29", "9.0.8"]));
        assert!(f.satisfied_by(["9.1.0"]));
        assert!(!f.satisfied_by(["9.0.4", "10.0.14"]), "a lower patch or another major does not");
        assert!(!f.satisfied_by(["9.0.9-rc.1"]));
    }

    #[test]
    fn missing_frameworks_of_an_installation() {
        let tmp = tempfile::tempdir().unwrap();
        let config = tmp.path().join("x.runtimeconfig.json");
        std::fs::write(&config, CONFIG).unwrap();
        std::fs::create_dir_all(tmp.path().join("shared/Microsoft.NETCore.App/9.0.10")).unwrap();
        let missing = missing(&config, tmp.path());
        assert_eq!(missing.len(), 1);
        assert_eq!(installer(&missing), Some(("WindowsDesktop", "9.0".to_owned())));
        assert_eq!(installer(&[]), None);
    }

    #[test]
    fn urls_of_the_installer() {
        assert_eq!(parse_latest("abc123\n9.0.23\n"), Some("9.0.23"));
        assert_eq!(parse_latest(""), None);
        assert_eq!(
            installer_url("WindowsDesktop", "9.0.23", true),
            "https://builds.dotnet.microsoft.com/dotnet/WindowsDesktop/9.0.23/windowsdesktop-runtime-9.0.23-win-x64.exe"
        );
        assert!(latest_version_url("Runtime", "9.0").ends_with("/Runtime/9.0/latest.version"));
    }
}
