//! Installing a mod from an archive in two steps: [`extract`] into a temporary folder, then
//! [`Extracted::place`] the data root as the mod, or [`Extracted::place_fomod`] the files a
//! FOMOD installer's wizard chose. Between them the GUI shows the wizard.
//!
//! Extraction goes to a temporary directory *inside* the mods directory, so the final step is
//! a rename on the same volume (instant) and a failed install leaves no half-mod behind: the
//! temporary folder goes when [`Extracted`] is dropped.

pub mod download_meta;
mod fomod;
pub mod layout;
mod place;

use std::path::{Path, PathBuf};

pub use self::{fomod::Fomod, place::OnExisting};

/// Folders in the mods directory starting with this hold an archive being installed: not
/// mods (the wizard of an installer can stay open while the list is rescanned).
pub const TMP_PREFIX: &str = ".moon_install-";

use crate::error::{Error, Result};

/// Names that mark a directory as game data, not a wrapper folder: when an archive holds one
/// folder whose name is not one of these, the folder is a wrapper and is skipped.
const DATA_NAMES: &[&str] = &[
    "textures",
    "meshes",
    "scripts",
    "interface",
    "skse",
    "f4se",
    "sfse",
    "obse",
    "nvse",
    "sound",
    "music",
    "seq",
    "strings",
    "video",
    "lodsettings",
    "shadersfx",
    "grass",
    "dyndolod",
    "nemesis_engine",
    "source",
    "materials",
    "vis",
    "terrain",
    "lod",
    "mods",
    "bin",
    "archive",
    "r6",
    "red4ext",
    "plugins",
];
/// File extensions of game data at the root (plugins, archives).
const DATA_EXTENSIONS: &[&str] = &["esp", "esm", "esl", "bsa", "ba2", "dll", "pak", "ini"];

/// What a Nexus-style file name tells: `SkyUI_5_2_SE-12604-5-2SE-1573598547.7z` is mod
/// "SkyUI_5_2_SE", Nexus id 12604, version 5.2SE (MO2 reads names the same way).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guess {
    pub name: String,
    pub version: String,
    pub nexus_id: Option<u64>,
}

pub fn guess(archive: &Path) -> Guess {
    if let Some(guess) = download_meta::read(archive) {
        return guess;
    }
    // A folder's whole name: `My.Mod v1.2` has no extension to cut.
    let stem = if archive.is_dir() { archive.file_name() } else { archive.file_stem() };
    let stem = stem.map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let mut parts: Vec<&str> = stem.split('-').collect();
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if parts.len() >= 3 && parts.last().is_some_and(|t| digits(t) && t.len() >= 9) {
        parts.pop(); // upload timestamp
        if let Some(i) = (1..parts.len()).find(|&i| digits(parts[i])) {
            return Guess {
                name: parts[..i].join("-").trim().to_owned(),
                version: parts[i + 1..].join("."),
                nexus_id: parts[i].parse().ok(),
            };
        }
    }
    Guess { name: stem.trim().to_owned(), version: String::new(), nexus_id: None }
}

/// The result of [`install`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub name: String,
    pub dir: PathBuf,
    /// The archive it came from (`None` for a copied mod): what a Nexus lookup by MD5 reads.
    pub archive: Option<PathBuf>,
}

/// An extracted archive waiting to be placed; removed from disk when dropped.
#[derive(Debug)]
pub struct Extracted {
    tmp: PathBuf,
    archive: PathBuf,
    mods_dir: PathBuf,
    /// The FOMOD installer found in the archive, if any.
    pub fomod: Option<Fomod>,
}

impl Drop for Extracted {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.tmp);
    }
}

/// Delete what installs of earlier runs left in `mods_dir` (the program was closed with an
/// installer's wizard open, or crashed). Best effort: a folder in use stays.
pub fn clean_stale(mods_dir: &Path) {
    let ours = format!("{TMP_PREFIX}{}-", std::process::id());
    let Ok(entries) = std::fs::read_dir(mods_dir) else { return };
    for entry in entries.filter_map(|e| e.ok()) {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(TMP_PREFIX) && !name.starts_with(&ours) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Extract `archive` into a temporary folder in `mods_dir`, and look for a FOMOD installer.
/// A folder (dropped from the file manager) is copied instead, then installs as an archive
/// does; the folder itself is left as it was.
///
/// # Errors
/// An extraction or file system error.
pub fn extract(archive: &Path, mods_dir: &Path) -> Result<Extracted> {
    extract_with(archive, mods_dir, &|_, _| {})
}

/// [`extract`], telling `progress` how far the extraction is (`(done, total)` bytes).
///
/// # Errors
/// As [`extract`].
pub fn extract_with(archive: &Path, mods_dir: &Path, progress: moon_archive::Progress<'_>) -> Result<Extracted> {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let tmp = mods_dir.join(format!("{TMP_PREFIX}{}-{nanos}", std::process::id()));
    let mut extracted =
        Extracted { tmp, archive: archive.to_path_buf(), mods_dir: mods_dir.to_path_buf(), fomod: None };
    let flagrum = |e: std::io::Error| Error::Invalid(format!("{}: {e}", archive.display()));
    if archive.is_dir() {
        crate::copy_dir(archive, &extracted.tmp)?;
    } else if moon_flagrum::fmod::is_package(archive) {
        moon_flagrum::fmod::unpack(archive, &extracted.tmp).map_err(flagrum)?;
    } else {
        moon_archive::extract_with(archive, &extracted.tmp, progress).map_err(|e| Error::Invalid(e.to_string()))?;
        // Flagrum packages shared in an archive: the mods they hold are the mod.
        unpack_packages(&extracted.tmp).map_err(flagrum)?;
    }
    extracted.fomod = fomod::find(&extracted.tmp)?;
    Ok(extracted)
}

/// Unpacks the Flagrum packages (`.fmod`) found in `dir` (an extracted archive) in place of
/// its files: one package's mods become `dir`'s content, several each a folder of its name.
fn unpack_packages(dir: &Path) -> std::io::Result<()> {
    let mut packages = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), 0)];
    while let Some((at, depth)) = stack.pop() {
        for entry in std::fs::read_dir(&at)?.flatten() {
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                if depth < 3 {
                    stack.push((path, depth + 1));
                }
            } else if moon_flagrum::fmod::is_package(&path) {
                packages.push(path);
            }
        }
    }
    if packages.is_empty() {
        return Ok(());
    }
    packages.sort();
    let staged = dir.with_extension("fmod");
    for package in &packages {
        let stem = package.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        let out = if packages.len() == 1 { staged.clone() } else { staged.join(stem) };
        moon_flagrum::fmod::unpack(package, &out)?;
    }
    std::fs::remove_dir_all(dir)?;
    std::fs::rename(&staged, dir)
}

/// Install `archive` as mod `guess.name` in one go, for archives without an installer.
///
/// # Errors
/// As [`extract`] and [`Extracted::place`]; an archive with a FOMOD installer is refused
/// (it needs the wizard: [`extract`] and [`Extracted::place_fomod`]).
pub fn install(archive: &Path, mods_dir: &Path, guess: &Guess, on: OnExisting) -> Result<Installed> {
    let extracted = extract(archive, mods_dir)?;
    if extracted.fomod.is_some() {
        return Err(Error::Invalid("this archive has a FOMOD installer; install it from the GUI".into()));
    }
    extracted.place(guess, on)
}

/// The directory to install: skip wrapper folders (an archive holding a single folder that is
/// not itself game data, such as `MyMod v1.2/` or `Data/`).
pub fn data_root(dir: &Path) -> PathBuf {
    data_root_in(dir, None)
}

/// [`data_root`], where a folder the game's data folder also has (`LiesofP/` of an Unreal
/// game whose data folder is the game folder) is data too, not a wrapper.
pub fn data_root_in(dir: &Path, data_dir: Option<&Path>) -> PathBuf {
    let game_dirs: Vec<String> = data_dir
        .and_then(|d| std::fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().to_ascii_lowercase())
        .collect();
    let mut root = dir.to_path_buf();
    for _ in 0..8 {
        let Ok(entries) = std::fs::read_dir(&root) else { break };
        let entries: Vec<_> = entries.filter_map(|e| e.ok()).collect();
        let dirs: Vec<_> = entries.iter().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).collect();
        let has_data_file = entries.iter().any(|e| {
            let path = e.path();
            path.is_file()
                && path
                    .extension()
                    .and_then(|x| x.to_str())
                    .is_some_and(|x| DATA_EXTENSIONS.contains(&x.to_ascii_lowercase().as_str()))
        });
        let [only] = dirs.as_slice() else { break };
        let name = only.file_name().to_string_lossy().to_ascii_lowercase();
        if has_data_file || DATA_NAMES.contains(&name.as_str()) || name == "fomod" || game_dirs.contains(&name) {
            break;
        }
        root = only.path();
    }
    root
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn guesses_nexus_names() {
        let g = guess(Path::new("SkyUI_5_2_SE-12604-5-2SE-1573598547.7z"));
        assert_eq!(g, Guess { name: "SkyUI_5_2_SE".into(), version: "5.2SE".into(), nexus_id: Some(12604) });
        let g = guess(Path::new("My-Mod-Name-123-1-0-1700000000.zip"));
        assert_eq!((g.name.as_str(), g.version.as_str(), g.nexus_id), ("My-Mod-Name", "1.0", Some(123)));
        assert_eq!(guess(Path::new("Plain Mod.rar")).name, "Plain Mod");
    }

    #[test]
    fn installs_a_zip_into_the_mods_directory() {
        use std::io::Write as _;
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("Cool Mod-42-1-1-1700000000.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        zip.start_file("Cool Mod/textures/a.dds", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(b"x").unwrap();
        zip.finish().unwrap();

        let mods = dir.path().join("mods");
        fs::create_dir_all(&mods).unwrap();
        let g = guess(&archive);
        let installed = install(&archive, &mods, &g, OnExisting::Refuse).unwrap();
        assert!(installed.dir.join("textures/a.dds").is_file());
        let meta = crate::ModMeta::read(&installed.dir);
        assert_eq!((meta.version.as_str(), meta.nexus_id), ("1.1", Some(42)));
        assert!(install(&archive, &mods, &g, OnExisting::Refuse).is_err());
        // Nothing temporary is left behind.
        assert_eq!(fs::read_dir(&mods).unwrap().count(), 1);
    }

    #[test]
    fn installs_a_folder_as_a_copy() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("My.Mod v1.2");
        fs::create_dir_all(source.join("Data/textures")).unwrap();
        fs::write(source.join("Data/textures/a.dds"), b"x").unwrap();
        let mods = dir.path().join("mods");
        fs::create_dir_all(&mods).unwrap();

        let g = guess(&source);
        assert_eq!(g.name, "My.Mod v1.2");
        let installed = install(&source, &mods, &g, OnExisting::Refuse).unwrap();
        assert!(installed.dir.join("textures/a.dds").is_file());
        assert_eq!(installed.archive, None);
        // The folder dropped stays; nothing temporary is left behind.
        assert!(source.join("Data/textures/a.dds").is_file());
        assert_eq!(fs::read_dir(&mods).unwrap().count(), 1);
    }

    #[test]
    fn skips_wrapper_folders_but_not_data() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("Wrapper v1/Data/textures")).unwrap();
        assert_eq!(data_root(root), root.join("Wrapper v1/Data"));

        let other = tempfile::tempdir().unwrap();
        fs::create_dir_all(other.path().join("meshes")).unwrap();
        assert_eq!(data_root(other.path()), other.path());
    }
}
