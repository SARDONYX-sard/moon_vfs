//! DLLs the Windows loader needs before any hook can show them.
//!
//! A game's static imports (`dinput8.dll` in MH Rise's import table, the usual proxy of
//! REFramework; `dwmapi.dll` for UE4SS) are loaded from the executable's folder while the
//! process starts, before usvfs hooks the file calls: a proxy that only the VFS shows there is
//! never found, the system's DLL is loaded instead. usvfs injects by redirecting the main
//! thread, which runs only after the loader has finished (MO2 has the same limit).
//!
//! What MO2 offers, and what is used first: "force load libraries". Once hooked, and before
//! the game's own code runs, usvfs loads the listed DLLs by their virtual path; what such a
//! proxy loads next (`ue4ss/UE4SS.dll`) is read through the hooks too. Nothing is written to
//! the game folder.
//!
//! When the backend cannot force loads (a usvfs DLL without the export), [`early_files`]
//! lists what to make real files for the run instead: the proxies and the rest of their
//! mods below the program's folder (other mods' files there are read later and stay
//! virtual). Games that load their DLLs later (`LoadLibrary`, as packed executables do) need
//! neither.
//!
//! The program started is not always the one that imports the proxy: an Unreal Engine game's
//! `<Game>.exe` is a bootstrap that starts `<Game>/Binaries/Win64/<Game>-Win64-Shipping.exe`
//! (hooked, as its child), and only that one names `dinput8.dll`(ASI loader). [`programs`]
//! lists both.

use std::path::{Path, PathBuf};

use moon_overlay::{MountPlan, Overlay, PlannedFile};

/// `program` and the programs it starts that load proxies too: the Unreal Engine game behind
/// a bootstrap `<Game>.exe` (`<Game>/Binaries/<platform>/<Game>-<platform>-Shipping.exe`, or
/// any such executable one folder down when the names differ).
pub fn programs(program: &Path) -> Vec<PathBuf> {
    const PLATFORMS: [&str; 2] = ["Win64", "WinGDK"];
    let mut out = vec![program.to_path_buf()];
    let (Some(dir), Some(stem)) = (program.parent(), program.file_stem().and_then(|s| s.to_str())) else {
        return out;
    };
    let named = PLATFORMS
        .iter()
        .map(|p| dir.join(stem).join("Binaries").join(p).join(format!("{stem}-{p}-Shipping.exe")))
        .filter(|path| path.is_file());
    out.extend(named);
    if out.len() == 1 {
        // `<Game>.exe` and its project folder may be named differently: one level down only,
        // a bootstrap sits right above its project.
        let projects =
            std::fs::read_dir(dir).into_iter().flatten().filter_map(|e| e.ok()).filter(|e| e.path().is_dir());
        for project in projects {
            for platform in PLATFORMS {
                let bin = project.path().join("Binaries").join(platform);
                let suffix = format!("-{platform}-Shipping.exe").to_ascii_lowercase();
                let found = std::fs::read_dir(&bin).into_iter().flatten().filter_map(|e| e.ok()).map(|e| e.path());
                out.extend(found.filter(|p| {
                    p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.to_ascii_lowercase().ends_with(&suffix))
                }));
            }
        }
    }
    out
}

/// The proxies of `program` in `plan`: files at the program's folder that its import table
/// names. Empty when the program is outside the target.
pub fn proxies(plan: &MountPlan, overlay: &Overlay, program: &Path) -> Vec<PlannedFile> {
    let (prefix, below) = below_program(plan, overlay, program);
    if below.is_empty() {
        return below;
    }
    let source = plan.files(overlay).into_iter().find(|f| {
        let norm = |p: &Path| moon_overlay::path::fold(&p.to_string_lossy());
        norm(&plan.target.join(&f.rel)) == norm(program)
    });
    let imports = static_imports(source.as_ref().map_or(program, |f| f.source.as_path()));
    below.into_iter().filter(|f| imports.contains(&f.rel[prefix.len()..].to_ascii_lowercase())).collect()
}

/// The files to make real for the run when loads cannot be forced: the [`proxies`] with every
/// other file of their mods below the program's folder.
pub fn early_files(plan: &MountPlan, overlay: &Overlay, program: &Path) -> Vec<PlannedFile> {
    let proxies = proxies(plan, overlay, program);
    if proxies.is_empty() {
        return proxies;
    }
    // The layer (mod folder) of each proxy: its files are those with sources inside it.
    let layers: Vec<&std::path::PathBuf> =
        proxies.iter().filter_map(|f| plan.all_layers().find(|root| f.source.starts_with(root))).collect();
    let (_, below) = below_program(plan, overlay, program);
    below.into_iter().filter(|f| layers.iter().any(|root| f.source.starts_with(root))).collect()
}

/// The planned files at or below the program's folder, with that folder as a `/`-ended prefix
/// of their paths (empty at the target's root).
fn below_program(plan: &MountPlan, overlay: &Overlay, program: &Path) -> (String, Vec<PlannedFile>) {
    let Some(dir) = program.parent().and_then(|d| d.strip_prefix(&plan.target).ok()) else {
        return (String::new(), Vec::new());
    };
    let prefix = dir.to_string_lossy().replace('\\', "/");
    let prefix = if prefix.is_empty() { prefix } else { format!("{prefix}/") };
    let below = plan
        .files(overlay)
        .into_iter()
        .filter(|f| f.rel.get(..prefix.len()).is_some_and(|p| p.eq_ignore_ascii_case(&prefix)))
        .collect();
    (prefix, below)
}

/// Names of the DLLs in the import table of the PE file at `path`, lowercase. Empty for a
/// file that is not a readable PE (or a packed one whose table is filled at run time).
pub fn static_imports(path: &Path) -> Vec<String> {
    std::fs::read(path).ok().and_then(|data| parse_imports(&data)).unwrap_or_default()
}

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*d.get(at..)?.first_chunk()?))
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*d.get(at..)?.first_chunk()?))
}

fn parse_imports(d: &[u8]) -> Option<Vec<String>> {
    let pe = d.get(u32_at(d, 0x3c)? as usize..)?;
    if !pe.starts_with(b"PE\0\0") {
        return None;
    }
    let (sections, opt_size) = (usize::from(u16_at(pe, 6)?), usize::from(u16_at(pe, 20)?));
    let opt = pe.get(24..)?;
    // The data directories follow 96 (PE32) or 112 (PE32+) bytes of the optional header;
    // the import table is the second entry.
    let dirs = opt.get(if u16_at(opt, 0)? == 0x20b { 112 } else { 96 }..)?;
    let import_rva = u32_at(dirs, 8)?;
    let table = opt.get(opt_size..)?.as_chunks::<40>().0;
    // The file from the byte loaded at `rva` on.
    let at = |rva: u32| -> Option<&[u8]> {
        table.iter().take(sections).find_map(|s| {
            let (size, va, raw) = (u32_at(s, 8)?.max(u32_at(s, 16)?), u32_at(s, 12)?, u32_at(s, 20)?);
            let below = rva.checked_sub(va).filter(|&below| below < size)?;
            d.get(raw.checked_add(below)? as usize..)
        })
    };
    let mut out = Vec::new();
    // Descriptors of 20 bytes, ended by a zeroed one; the name RVA is at +12.
    for entry in at(import_rva)?.as_chunks::<20>().0.iter().take_while(|e| e.iter().any(|&b| b != 0)) {
        let name = at(u32_at(entry, 12)?)?;
        let end = name.iter().position(|&b| b == 0)?;
        out.push(String::from_utf8_lossy(&name[..end]).to_ascii_lowercase());
    }
    Some(out)
}

#[cfg(test)]
#[expect(clippy::arithmetic_side_effects, reason = "an overflow fails the test")]
mod tests {
    use super::*;

    /// A PE32+ file with one section holding an import table naming `dlls`.
    fn pe(dlls: &[&str]) -> Vec<u8> {
        let mut d = vec![0u8; 0x400];
        d[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        d[0x80..0x84].copy_from_slice(b"PE\0\0");
        d[0x86..0x88].copy_from_slice(&1u16.to_le_bytes()); // sections
        d[0x94..0x96].copy_from_slice(&240u16.to_le_bytes()); // optional header size
        let opt = 0x98;
        d[opt..opt + 2].copy_from_slice(&0x20bu16.to_le_bytes());
        // Import directory: RVA 0x1000 (the section's start).
        d[opt + 120..opt + 124].copy_from_slice(&0x1000u32.to_le_bytes());
        let section = opt + 240;
        d[section + 8..section + 12].copy_from_slice(&0x200u32.to_le_bytes()); // virtual size
        d[section + 12..section + 16].copy_from_slice(&0x1000u32.to_le_bytes()); // VA
        d[section + 16..section + 20].copy_from_slice(&0x200u32.to_le_bytes()); // raw size
        d[section + 20..section + 24].copy_from_slice(&0x200u32.to_le_bytes()); // raw offset
        let names = 0x200 + 20 * (dlls.len() + 1);
        let mut name_at = names;
        for (i, dll) in dlls.iter().enumerate() {
            let rva = 0x1000 + (name_at - 0x200) as u32;
            d[0x200 + i * 20 + 12..0x200 + i * 20 + 16].copy_from_slice(&rva.to_le_bytes());
            d[name_at..name_at + dll.len()].copy_from_slice(dll.as_bytes());
            name_at += dll.len() + 1;
        }
        d
    }

    #[test]
    fn reads_the_import_table() {
        assert_eq!(parse_imports(&pe(&["KERNEL32.dll", "DINPUT8.dll"])).unwrap(), ["kernel32.dll", "dinput8.dll"]);
        assert_eq!(parse_imports(b"MZ not a pe"), None);
    }

    fn write(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"x").unwrap();
    }

    #[test]
    fn an_unreal_bootstrap_brings_its_shipping_executable() {
        let tmp = tempfile::tempdir().unwrap();
        // Same names: `Game.exe` over `Game/Binaries/Win64/Game-Win64-Shipping.exe`.
        let same = tmp.path().join("same");
        let shipping = same.join("Game/Binaries/Win64/Game-Win64-Shipping.exe");
        write(&shipping);
        write(&same.join("Game.exe"));
        assert_eq!(programs(&same.join("Game.exe")), [same.join("Game.exe"), shipping]);
        // The project folder named otherwise than the bootstrap: found one folder down.
        let other = tmp.path().join("other");
        let shipping = other.join("Project/Binaries/Win64/Short-Win64-Shipping.exe");
        write(&shipping);
        write(&other.join("Short.exe"));
        assert_eq!(programs(&other.join("Short.exe")), [other.join("Short.exe"), shipping]);
        // A game that is not a bootstrap has none.
        let plain = tmp.path().join("plain");
        write(&plain.join("Game.exe"));
        assert_eq!(programs(&plain.join("Game.exe")), [plain.join("Game.exe")]);
    }

    #[test]
    fn picks_imported_dlls_and_their_mods_files() {
        let tmp = tempfile::tempdir().unwrap();
        let (game, m) = (tmp.path().join("game"), tmp.path().join("mod"));
        let other = tmp.path().join("other");
        std::fs::create_dir_all(game.join("bin")).unwrap();
        std::fs::write(game.join("bin/Game.exe"), pe(&["KERNEL32.dll", "DWMAPI.dll"])).unwrap();
        // The proxy's mod: its loader and the files it reads, one outside the program folder.
        for f in ["bin/dwmapi.dll", "bin/ue4ss/UE4SS.dll", "readme.txt"] {
            write(&m.join(f));
        }
        // Another mod's files below the program folder are read later, by the hooked game.
        for f in ["bin/ue4ss/Mods/a/main.lua", "bin/other.dll"] {
            write(&other.join(f));
        }
        let plan = MountPlan { target: game.clone(), layers: vec![m.clone(), other.clone()], ..MountPlan::default() };
        let overlay = Overlay::resolve(&[moon_overlay::scan_dir(&m).unwrap(), moon_overlay::scan_dir(&other).unwrap()]);
        let program = game.join("bin/Game.exe");
        let rels = |files: Vec<PlannedFile>| files.into_iter().map(|f| f.rel).collect::<Vec<_>>();
        assert_eq!(rels(proxies(&plan, &overlay, &program)), ["bin/dwmapi.dll"]);
        assert_eq!(rels(early_files(&plan, &overlay, &program)), ["bin/dwmapi.dll", "bin/ue4ss/UE4SS.dll"]);
    }
}
