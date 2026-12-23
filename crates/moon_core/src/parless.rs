// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Shin Ryu Mod Manager (MIT, https://github.com/SRMM-Studio/ShinRyuModManager):
// - ShinRyuModManager/ModLoadOrder/MLO.cs (the `YakuzaParless.mlo` format)
// - ShinRyuModManager/ModLoadOrder/Generator.cs, Mods/Mod.cs (what goes in it)
// - Utils/Constants.cs, Utils/GamePath.cs (file names, folders)
// - ShinRyuModManager/Program.cs (the ASI loaders that load Parless)

//! The Yakuza / Like a Dragon games, modded through Parless.
//!
//! Parless (`YakuzaParless.asi`, loaded by a `winmm.dll`/`version.dll`/`dinput8.dll` ASI
//! loader next to the program) serves the game's file reads from `<program dir>/mods/<mod>/`,
//! following `YakuzaParless.mlo`: the mods by name and, for every file, the mod it comes from.
//! Shin Ryu Mod Manager writes that file from its mod list before each run.
//!
//! Here the overlay already decides which mod wins each file, as for every other game. It is
//! shown as one mod folder, `mods/_moon_vfs/` (the game's [`crate::GameDef::data_dir`]), and
//! the MLO written for the run lists every overlaid file as that mod's. Nothing is copied into
//! the game folder; the MLO and Parless's INI are put back when the game exits.

use std::path::Path;

/// The program's folder below the game folder (Dragon Engine games).
pub const PROGRAM_DIR: &str = "runtime/media";
/// Parless's mods folder below the game folder.
pub const MODS_DIR: &str = "runtime/media/mods";
/// The one mod folder the overlay is shown as.
pub const MOD_DIR: &str = "_moon_vfs";
/// The load order Parless reads, in the program's folder.
pub const MLO_FILE: &str = "YakuzaParless.mlo";
/// Parless's settings, in the program's folder.
pub const INI_FILE: &str = "YakuzaParless.ini";
/// Parless itself.
pub const ASI_FILE: &str = "YakuzaParless.asi";
/// The ASI loaders Shin Ryu Mod Manager ships, one of which loads Parless.
const LOADERS: &[&str] = &["winmm.dll", "version.dll", "dinput8.dll"];

/// `YakuzaParless.mlo` with every file of `files` (paths relative to the mod folder, `/`
/// separated) taken from the one mod [`MOD_DIR`].
///
/// Layout (little endian): `_OLM`, endianness `0x21`, version `0x020000`, file size, then
/// (start, count) of the mods, files, `.parless` folders and CPK folders, 16 bytes of zeros;
/// a mod is `u16 length + 1, name, NUL`; a file `u16 mod index, u16 length + 1, path, NUL`
/// with the path lowercase and starting with `/`.
pub fn mlo<'a>(files: impl IntoIterator<Item = &'a str>) -> Vec<u8> {
    let mut out = Vec::with_capacity(4096);
    out.extend_from_slice(b"_OLM");
    for value in [0x21u32, 0x0002_0000, 0, 0x40, 1, 0, 0, 0, 0, 0, 0] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.resize(0x40, 0);
    let string = |out: &mut Vec<u8>, s: &str| {
        // The length counts the NUL; Shin Ryu Mod Manager writes the UTF-16 length, the same
        // for the ASCII paths of the games, the byte length is what is actually written.
        out.extend_from_slice(&u16::try_from(s.len().saturating_add(1)).unwrap_or(u16::MAX).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
        out.push(0);
    };
    string(&mut out, MOD_DIR);
    let files_start = out.len();
    let mut count = 0usize;
    for file in files {
        let path = format!("/{}", file.trim_start_matches('/').replace('\\', "/").to_lowercase());
        out.extend_from_slice(&0u16.to_le_bytes());
        string(&mut out, &path);
        count = count.saturating_add(1);
    }
    let end = out.len();
    let put = |out: &mut Vec<u8>, at: usize, value: usize| {
        out[at..][..4].copy_from_slice(&u32::try_from(value).unwrap_or(u32::MAX).to_le_bytes());
    };
    put(&mut out, 0x0C, end);
    put(&mut out, 0x18, files_start);
    put(&mut out, 0x1C, count);
    // No `.parless` folder nor CPK folder: both lists start (empty) at the end.
    put(&mut out, 0x20, end);
    put(&mut out, 0x28, end);
    out
}

/// Whether Parless lists `rel` (a file of the overlay): Shin Ryu Mod Manager leaves out its
/// mod metadata and Vortex's marker files.
pub fn is_game_file(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    !name.eq_ignore_ascii_case("mod-meta.yaml") && !name.ends_with("__folder_managed_by_vortex")
}

/// Parless's INI for a run: enabled, mods enabled, and not rebuilding the MLO itself (it
/// would replace the one written for the run with one of the physical mods). Other settings
/// are kept; `None` (no INI) gives one with only these.
pub fn run_ini(text: Option<&str>) -> String {
    const SET: &[(&str, &str, &str)] = &[
        ("Parless", "ParlessEnabled", "1"),
        ("Parless", "TempDisabled", "0"),
        ("Overrides", "ModsEnabled", "1"),
        ("Overrides", "RebuildMLO", "0"),
    ];
    let text = text.unwrap_or_default().trim_start_matches('\u{feff}');
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    for (section, key, value) in SET {
        let line = format!("{key}={value}");
        let is_key = |l: &String| l.split_once('=').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(key));
        if let Some(at) = lines.iter().position(is_key) {
            lines[at] = line;
            continue;
        }
        let header = format!("[{section}]");
        match lines.iter().position(|l| l.trim().eq_ignore_ascii_case(&header)) {
            Some(at) => lines.insert(at.saturating_add(1), line),
            None => lines.extend([header, line]),
        }
    }
    let mut out = lines.join("\r\n");
    out.push_str("\r\n");
    out
}

/// What keeps Parless from running for the program in `program_dir`: Parless or its loader
/// missing. Shin Ryu Mod Manager installs both; `None`: ready.
pub fn missing(program_dir: &Path) -> Option<String> {
    if !program_dir.join(ASI_FILE).is_file() {
        return Some(ASI_FILE.to_owned());
    }
    (!LOADERS.iter().any(|l| program_dir.join(l).is_file())).then(|| LOADERS.join(" / "))
}

/// Folders of a mod that Parless reads from a repacked PAR archive, which is not done here:
/// the Dragon Engine games read `talk_*` subtitles by archive (`talk_*/<digit>…` and
/// `talk_*/cmn`), as Shin Ryu Mod Manager's `Mod.AddFiles` repacks them.
pub fn needs_repack(rel: &str) -> Option<&str> {
    let mut end = 0usize;
    let mut in_talk = false;
    for part in rel.split('/') {
        let part_end = end.saturating_add(part.len());
        if in_talk && (part.starts_with(|c: char| c.is_ascii_digit()) || part.eq_ignore_ascii_case("cmn")) {
            return Some(&rel[..part_end]);
        }
        in_talk = part.to_ascii_lowercase().starts_with("talk_");
        end = part_end.saturating_add(1);
    }
    None
}

#[cfg(test)]
#[expect(clippy::arithmetic_side_effects, reason = "an overflow fails the test")]
mod tests {
    use super::*;

    fn u32_at(d: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(d[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn mlo_lists_every_file_as_the_one_mod() {
        let mlo = mlo(["Chara/Auth/A.gmd", "sound/b.acb"]);
        assert_eq!(&mlo[..4], b"_OLM");
        assert_eq!((u32_at(&mlo, 4), u32_at(&mlo, 8)), (0x21, 0x0002_0000));
        assert_eq!(u32_at(&mlo, 0x0C) as usize, mlo.len());
        assert_eq!((u32_at(&mlo, 0x10), u32_at(&mlo, 0x14)), (0x40, 1));
        // The mod: length + 1, name, NUL.
        assert_eq!(&mlo[0x40..0x42], &10u16.to_le_bytes());
        assert_eq!(&mlo[0x42..0x4B], b"_moon_vfs");
        let files = u32_at(&mlo, 0x18) as usize;
        assert_eq!(files, 0x4C);
        assert_eq!(u32_at(&mlo, 0x1C), 2);
        // A file: mod index, length + 1, lowercase path from `/`, NUL.
        assert_eq!(&mlo[files..files + 4], &[0, 0, 18, 0]);
        assert_eq!(&mlo[files + 4..files + 22], b"/chara/auth/a.gmd\0");
        assert_eq!((u32_at(&mlo, 0x20), u32_at(&mlo, 0x24)), (mlo.len() as u32, 0));
        assert_eq!((u32_at(&mlo, 0x28), u32_at(&mlo, 0x2C)), (mlo.len() as u32, 0));
    }

    #[test]
    fn the_run_ini_keeps_the_mlo_and_other_settings() {
        let user = "\u{feff}[Parless]\r\nParlessEnabled=0\r\n[Overrides]\r\nRebuildMLO=1\r\nLocale=1\r\n";
        let ini = run_ini(Some(user));
        assert!(ini.contains("ParlessEnabled=1") && ini.contains("RebuildMLO=0") && ini.contains("Locale=1"));
        assert!(ini.contains("[Parless]\r\nTempDisabled=0"));
        assert!(ini.contains("[Overrides]\r\nModsEnabled=1"));
        assert_eq!(run_ini(None).matches('[').count(), 2);
    }

    #[test]
    fn a_run_lists_the_overlay_of_the_instance_mods() {
        let tmp = tempfile::tempdir().unwrap();
        let home = crate::AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
        let games = crate::GameRegistry::default();
        let game = tmp.path().join("LikeADragonPirates");
        let media = game.join(PROGRAM_DIR);
        // The game's own mods folder is left alone: the instance keeps its mods in its base.
        std::fs::create_dir_all(media.join("mods/SrmmMod")).unwrap();

        let config = crate::InstanceConfig::new("likeadragonpirates", &game);
        let instance = crate::Instance::create(&home, &games, "P", config).unwrap();
        assert_eq!(instance.mods_dir(), instance.dir().join("mods"));
        assert_eq!(instance.target_dir(), media.join("mods").join(MOD_DIR));
        assert_eq!(instance.parless_dir(), Some(media.clone()));
        for (m, file) in [("Low", "db/a.bin"), ("High", "db/A.bin")] {
            std::fs::create_dir_all(instance.mods_dir().join(m).join(file).parent().unwrap()).unwrap();
            std::fs::write(instance.mods_dir().join(m).join(file), m).unwrap();
        }
        let mut list = crate::ModList::new();
        list.push("Low", true, crate::ModKind::Regular);
        list.push("High", true, crate::ModKind::Regular);
        instance.create_profile("Default", list).unwrap();

        let session = crate::Session::open(instance, "Default").unwrap();
        let files = session.load_order_files();
        assert_eq!(files[0].0, media.join(MLO_FILE));
        // One file: `db/a.bin`, from High (the overlay decides), listed once.
        assert_eq!(u32::from_le_bytes(files[0].1[0x1C..0x20].try_into().unwrap()), 1);
        assert!(session.parless_problem().is_some(), "Parless is not installed here");
    }

    #[test]
    fn talk_archives_are_found_and_the_rest_is_loose() {
        assert_eq!(needs_repack("talk_minigame/cmn/x.bin"), Some("talk_minigame/cmn"));
        assert_eq!(needs_repack("chara/talk_x/0123/a.bin"), Some("chara/talk_x/0123"));
        assert_eq!(needs_repack("chara/auth/a.gmd"), None);
        assert!(!is_game_file("mod-meta.yaml") && is_game_file("db/x.bin"));
    }
}
