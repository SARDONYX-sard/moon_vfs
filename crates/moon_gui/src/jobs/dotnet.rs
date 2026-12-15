// SPDX-License-Identifier: GPL-3.0-or-later

//! Installing the .NET runtime Reloaded-II's loader needs, before a run that loads it.

use std::path::{Path, PathBuf};

use moon_core::moon_reloaded::{bootstrap, runtime};

/// The loader's runtime config next to the bootstrapper `boot`: moon_vfs's sits beside the
/// loader, Reloaded-II's own one folder below it.
fn runtime_config(boot: &Path) -> Option<PathBuf> {
    boot.ancestors().skip(1).take(2).map(|dir| dir.join("Reloaded.Mod.Loader.runtimeconfig.json")).find(|p| p.is_file())
}

/// Make sure the runtime of every bootstrapper among `libraries` is installed: download
/// Microsoft's installer and run it (Windows asks for administrator rights). Returns what was
/// installed, if anything.
///
/// # Errors
/// The download or the installer failed.
pub(super) fn ensure(libraries: &[String]) -> Result<Option<String>, String> {
    let mut done = None;
    for boot in libraries.iter().map(Path::new).filter(|l| bootstrap::is_bootstrapper(l)) {
        let Some(config) = runtime_config(boot) else { continue };
        let x64 = !boot.components().any(|c| c.as_os_str().eq_ignore_ascii_case("x86"));
        let Some(root) = runtime::dotnet_root(x64) else { continue };
        let missing = runtime::missing(&config, &root);
        let Some((product, channel)) = runtime::installer(&missing) else { continue };
        let latest = get(&runtime::latest_version_url(product, &channel))?;
        let version = runtime::parse_latest(&String::from_utf8_lossy(&latest))
            .map(str::to_owned)
            .unwrap_or_else(|| missing.iter().map(|f| f.version.clone()).max().unwrap_or_default());
        let url = runtime::installer_url(product, &version, x64);
        let installer = std::env::temp_dir().join(url.rsplit('/').next().unwrap_or("dotnet-runtime.exe"));
        std::fs::write(&installer, get(&url)?).map_err(|e| format!("{}: {e}", installer.display()))?;
        let result = run_elevated(&installer);
        let _ = std::fs::remove_file(&installer);
        result?;
        done = Some(format!(".NET {product} {version} ({})", if x64 { "x64" } else { "x86" }));
    }
    Ok(done)
}

fn get(url: &str) -> Result<Vec<u8>, String> {
    ureq::get(url)
        .call()
        .map_err(|e| format!("{url}: {e}"))?
        .body_mut()
        .with_config()
        .limit(512 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| format!("{url}: {e}"))
}

/// Run the installer as administrator and wait for it.
fn run_elevated(installer: &Path) -> Result<(), String> {
    let args = runtime::INSTALLER_ARGS.join(",");
    let quoted = installer.display().to_string().replace('\'', "''");
    let script = format!(
        "$p = Start-Process -FilePath '{quoted}' -ArgumentList '{args}'.Split(',') -Verb RunAs -Wait -PassThru; exit $p.ExitCode"
    );
    let status = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .status()
        .map_err(|e| format!("powershell: {e}"))?;
    // 3010: installed, a restart is pending; the runtime works without it.
    match status.code() {
        Some(0 | 3010) => Ok(()),
        code => Err(format!("the .NET runtime installer failed ({code:?}): {}", installer.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_runtime_config_beside_or_above_the_bootstrapper() {
        let tmp = tempfile::tempdir().unwrap();
        let x64 = tmp.path().join("Loader/x64");
        std::fs::create_dir_all(x64.join("Bootstrapper")).unwrap();
        std::fs::write(x64.join("Reloaded.Mod.Loader.runtimeconfig.json"), "{}").unwrap();
        let config = Some(x64.join("Reloaded.Mod.Loader.runtimeconfig.json"));
        assert_eq!(runtime_config(&x64.join("Bootstrapper/Reloaded.Mod.Loader.Bootstrapper.dll")), config);
        assert_eq!(runtime_config(&x64.join("moon_reloaded_boot.dll")), config);
        assert_eq!(runtime_config(&tmp.path().join("a.dll")), None);
    }
}
