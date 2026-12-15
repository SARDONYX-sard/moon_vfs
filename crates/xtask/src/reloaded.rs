//! The files shipped in `reloaded/` on Windows (see `moon_reloaded::bundle`): moon_vfs's own
//! bootstrapper (crate `moon_reloaded_boot`), Reloaded-II's .NET loader from its pinned
//! release (without Reloaded-II's launcher, its C++ bootstrapper or anything else), and the
//! hooks library the loader needs to start.

use std::{
    io::Read as _,
    path::{Path, PathBuf},
};

use crate::Result;

/// Pinned releases: a bump is a deliberate change, with its checksum.
const LOADER_VERSION: &str = "1.31.0";
const LOADER_SHA256: &str = "c893da3ba8596d9266826bd5ca8aacd25fe3b53d09314324ab65c7b618a05f8c";
const HOOKS_VERSION: &str = "1.16.3";
const HOOKS_SHA256: &str = "2b7c2e6118a3f1eb00a2e1e9105397b0d17a118a84596308c3a6a9ff3cb14b1b";
const HOOKS_ID: &str = "reloaded.sharedlib.hooks";
const BOOT: &str = "moon_reloaded_boot.dll";
/// The 32-bit target the x86 bootstrapper is built for.
const X86_TARGET: &str = "i686-pc-windows-msvc";

fn loader_url() -> String {
    format!("https://github.com/Reloaded-Project/Reloaded-II/releases/download/{LOADER_VERSION}/Release.zip")
}

fn hooks_url() -> String {
    format!(
        "https://github.com/Sewer56/Reloaded.SharedLib.Hooks.ReloadedII/releases/download/{HOOKS_VERSION}/Reloaded.Hooks.ReloadedII{HOOKS_VERSION}.7z"
    )
}

/// Whether a file of the release's `Loader/X64` or `Loader/X86` folder is shipped: the loader
/// and its libraries, not Reloaded-II's own bootstrapper (moon_vfs has its own).
fn shipped(rel: &str) -> bool {
    !rel.contains('/') && !rel.ends_with(".pdb")
}

/// Whether a file of the hooks library is shipped: what the loader reads (its config, the
/// DLLs and their runtime files, licenses), not the update metadata, preview or build files.
fn hooks_shipped(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel).to_ascii_lowercase();
    !(name.ends_with(".png")
        || name.ends_with(".targets")
        || name.ends_with(".pdb")
        || name == "sewer56.update.metadata.json")
}

/// Every shipped file as `(path in the package, contents)`. `profile`: the cargo profile the
/// bootstrapper is built with. The 32-bit part is left out, with a note, when the x86 target
/// is not installed.
pub(crate) fn files(profile: &str, cache: &Path, require_x86: bool) -> Result<Vec<(String, Vec<u8>)>> {
    let mut out = Vec::new();
    let archs = boot_dlls(profile)?;
    if require_x86 && archs.len() < 2 {
        return Err(format!("the release needs the 32-bit bootstrapper: rustup target add {X86_TARGET}"));
    }
    let zip = crate::usvfs::cached_download(
        &loader_url(),
        LOADER_SHA256,
        &cache.join(format!("Reloaded-II-{LOADER_VERSION}.zip")),
    )?;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip)).map_err(|e| format!("Reloaded-II zip: {e}"))?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| format!("Reloaded-II zip: {e}"))?;
        let name = entry.name().map_err(|e| format!("Reloaded-II zip: {e}"))?.replace('\\', "/");
        let shipped_as = if name.eq_ignore_ascii_case("LICENSE.txt") {
            Some("licenses/LICENSE-Reloaded-II.txt".to_owned())
        } else {
            archs.iter().find_map(|(arch, _)| {
                let prefix = format!("Loader/{}/", arch.to_uppercase());
                let rel = name.strip_prefix(&prefix)?;
                (!entry.is_dir() && shipped(rel)).then(|| format!("reloaded/{arch}/{rel}"))
            })
        };
        if let Some(path) = shipped_as {
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).map_err(|e| format!("Reloaded-II zip: {name}: {e}"))?;
            out.push((path, bytes));
        }
    }
    for (arch, dll) in &archs {
        out.push((format!("reloaded/{arch}/{BOOT}"), crate::dist::read(dll)?));
    }
    out.extend(hooks(cache)?);
    Ok(out)
}

/// Build the bootstrapper: `(arch folder, DLL)` for x64, and x86 when its target is there.
fn boot_dlls(profile: &str) -> Result<Vec<(&'static str, PathBuf)>> {
    crate::run("cargo", &["build", "--profile", profile, "--locked", "-p", "moon_reloaded_boot"])?;
    let target = crate::target_dir();
    // Cargo's `dev` profile builds into `debug`.
    let out_dir = if profile == "dev" { "debug" } else { profile };
    let mut out = vec![("x64", target.join(out_dir).join(BOOT))];
    let x86 =
        crate::output("rustup", &["target", "list", "--installed"]).is_ok_and(|t| t.lines().any(|l| l == X86_TARGET));
    if x86 {
        crate::run(
            "cargo",
            &["build", "--profile", profile, "--locked", "-p", "moon_reloaded_boot", "--target", X86_TARGET],
        )?;
        out.push(("x86", target.join(X86_TARGET).join(out_dir).join(BOOT)));
    } else {
        println!("note: {X86_TARGET} is not installed (rustup target add {X86_TARGET}): no 32-bit Reloaded-II loader");
    }
    Ok(out)
}

/// The hooks library, as the mod folder `reloaded/mods/reloaded.sharedlib.hooks`.
fn hooks(cache: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    let archive = cache.join(format!("Reloaded.Hooks.ReloadedII{HOOKS_VERSION}.7z"));
    crate::usvfs::cached_download(&hooks_url(), HOOKS_SHA256, &archive)?;
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let file = std::fs::File::open(&archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    sevenz_rust2::decompress_with_extract_fn(file, tmp.path(), sevenz_rust2::default_entry_extract_fn)
        .map_err(|e| format!("{}: {e}", archive.display()))?;
    // The mod is the folder of its ModConfig.json (the archive's top, or one folder below).
    let config = walk(tmp.path())
        .into_iter()
        .find(|p| p.file_name().is_some_and(|n| n == "ModConfig.json"))
        .ok_or("the hooks library has no ModConfig.json")?;
    let top = config.parent().ok_or("no folder")?.to_path_buf();
    walk(&top)
        .into_iter()
        .filter(|path| {
            path.strip_prefix(&top).is_ok_and(|rel| hooks_shipped(&rel.to_string_lossy().replace('\\', "/")))
        })
        .map(|path| {
            let rel = path.strip_prefix(&top).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
            Ok((format!("reloaded/mods/{HOOKS_ID}/{rel}"), crate::dist::read(&path)?))
        })
        .collect()
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() { out.extend(walk(&path)) } else { out.push(path) }
    }
    out.sort();
    out
}

/// Put the shipped files under `dir` (a development or portable install): the downloaded
/// ones when its loader is not there yet; the bootstrapper, built from this tree, always.
pub(crate) fn install_missing(dir: &Path, profile: &str) -> Result<()> {
    if dir.join("reloaded/x64/Reloaded.Mod.Loader.dll").is_file() {
        for (arch, dll) in boot_dlls(profile)? {
            let dest = dir.join("reloaded").join(arch).join(BOOT);
            if dest.parent().is_some_and(Path::is_dir) {
                std::fs::copy(&dll, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
            }
        }
        return Ok(());
    }
    for (name, bytes) in files(profile, &crate::target_dir().join("xtask"), false)? {
        let path = dir.join(&name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    println!("installed the Reloaded-II loader in {}", dir.join("reloaded").display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_loader_is_shipped() {
        assert!(shipped("Reloaded.Mod.Loader.dll") && shipped("DelayInjectHooks.json"));
        assert!(!shipped("Bootstrapper/Reloaded.Mod.Loader.Bootstrapper.dll") && !shipped("x.pdb"));
        assert!(
            hooks_shipped("ModConfig.json")
                && hooks_shipped("x64/Reloaded.Hooks.dll")
                && hooks_shipped("x64/FASM-LICENSE.TXT")
        );
        assert!(!hooks_shipped("Preview.png") && !hooks_shipped("x64/Reloaded.Assembler.targets"));
        assert!(!hooks_shipped("Sewer56.Update.Metadata.json"));
    }
}
