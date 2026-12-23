// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Flagrum (GPL-3.0, https://github.com/Kizari/Flagrum):
// - src/Flagrum.Application/Features/ModManager/Mod/FlagrumModPack.cs (the package header)
// - src/Flagrum.Application/Features/ModManager/Mod/FlagrumMod.cs (a mod's metadata, file
//   table and data)
// - src/Flagrum.Application/Features/ModManager/Mod/FlagrumModMetadata.cs (member order)
// - src/Flagrum.Application/Features/ModManager/Data/FmodExtensions.cs (metadata → project)

//! Flagrum's mod package (`.fmod`, version 4), the file mod sites share: one or more mods,
//! each its metadata (a project's members in another order, MemoryPack) then a thumbnail and
//! the files its instructions name. [`unpack`] turns each mod into the folder Flagrum installs
//! (`project.fproj`, the fragments, `thumbnail.jpg`), which [`crate::build`] reads.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::hash;
use crate::pack::Reader;
use crate::project::{self, Global, PROJECT_FILE, PackedKind};

/// A package's file extension.
pub const EXTENSION: &str = "fmod";
const MAGIC: &[u8; 4] = b"FMOD";
const VERSION: u32 = 4;
/// The thumbnail's name in a mod folder, as Flagrum names it.
const THUMBNAIL: &str = "thumbnail.jpg";

/// A mod unpacked from a package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unpacked {
    pub name: String,
    pub dir: PathBuf,
}

/// Whether `path` names a package (by its extension).
#[must_use]
pub fn is_package(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
}

/// The Flagrum mods in the mod folder `dir`: `dir` itself when it holds a project, else its
/// folders that do (a package of several mods, see [`unpack`]), by name.
#[must_use]
pub fn mod_dirs(dir: &Path) -> Vec<PathBuf> {
    if dir.join(PROJECT_FILE).is_file() {
        return vec![dir.to_path_buf()];
    }
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join(PROJECT_FILE).is_file())
        .collect();
    dirs.sort();
    dirs
}

/// Unpacks the package at `path` into `out`: its mod into `out` itself, or with several, each
/// into a folder of `out` named after it.
///
/// # Errors
/// The file cannot be read or is not a version 4 package (older ones: install them with
/// Flagrum, then import from Flagrum), or `out` cannot be written.
pub fn unpack(path: &Path, out: &Path) -> io::Result<Vec<Unpacked>> {
    let mut file = File::open(path)?;
    let mut head = [0; 12];
    file.read_exact(&mut head)?;
    if &head[..4] != MAGIC {
        return Err(invalid("not a Flagrum mod package (FMOD)".into()));
    }
    let version = u32_at(&head, 4);
    if version != VERSION {
        return Err(invalid(format!(
            "Flagrum mod package version {version} is not supported (only {VERSION}): install it with Flagrum, \
             then import the mods from Flagrum"
        )));
    }
    let count = u32_at(&head, 8);
    align(&mut file)?;
    let mut mods = Vec::new();
    for i in 0..count {
        let size = usize::try_from(read_u32(&mut file)?).map_err(|_| invalid("metadata size".into()))?;
        let mut metadata = vec![0; size];
        file.read_exact(&mut metadata)?;
        align(&mut file)?;
        let meta = Metadata::parse(&metadata).map_err(|e| invalid(format!("mod {i}: {e}")))?;
        let thumbnail = (read_u64(&mut file)?, read_u32(&mut file)?);
        let mut table = Vec::with_capacity(meta.files.len());
        for _ in &meta.files {
            table.push((read_u64(&mut file)?, read_u32(&mut file)?));
        }
        let dir = if count == 1 { out.to_path_buf() } else { out.join(folder_name(&meta.name, i)) };
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join(PROJECT_FILE), zstd::stream::encode_all(&meta.project[..], 0)?)?;
        if thumbnail.1 > 0 {
            copy_range(&mut file, thumbnail, &dir.join(THUMBNAIL))?;
        }
        for (name, range) in meta.files.iter().zip(&table) {
            copy_range(&mut file, *range, &dir.join(name))?;
        }
        // The next mod starts after this one's last data.
        let end =
            table.iter().chain([&thumbnail]).map(|&(at, len)| at.saturating_add(u64::from(len))).max().unwrap_or(0);
        file.seek(SeekFrom::Start(end))?;
        align(&mut file)?;
        mods.push(Unpacked { name: meta.name, dir });
    }
    Ok(mods)
}

/// A mod's metadata: the project it becomes and the names its files take in its folder.
struct Metadata {
    name: String,
    /// `project.fproj`'s bytes, before compression.
    project: Vec<u8>,
    /// The file table's files in order: packed assets (fragments, named as Flagrum names them
    /// in its mods folder), then loose files (named as their source file).
    files: Vec<String>,
}

impl Metadata {
    /// Metadata members: id, flags, archives, instructions, name, author, description,
    /// readme. A project has the strings before the lists; the spans are moved as they are.
    fn parse(bytes: &[u8]) -> crate::pack::Result<Self> {
        let mut r = Reader::new(bytes);
        r.object("metadata")?.ok_or_else(|| r.error("null metadata"))?;
        r.guid("mod id")?;
        r.i32("mod flags")?;
        let lists_at = r.at();
        let mut files = Vec::new();
        for _ in 0..r.len("archive list")?.unwrap_or(0) {
            let archive = project::archive(&mut r)?;
            for i in &archive.instructions {
                if matches!(i.kind, PackedKind::Add | PackedKind::Replace | PackedKind::AddToTextureArray) {
                    files.push(format!("{}.ffg", hash::fragment_hash(&i.uri)));
                }
            }
        }
        for _ in 0..r.len("instruction list")?.unwrap_or(0) {
            if let Some(Global::AddLoose { file_path, .. } | Global::ReplaceLoose { file_path, .. }) =
                project::global(&mut r)?
            {
                let name = file_path.rsplit(['\\', '/']).next().unwrap_or_default();
                if name.is_empty() || name == PROJECT_FILE || name == THUMBNAIL {
                    return Err(r.error("loose file name"));
                }
                files.push(name.to_owned());
            }
        }
        let strings_at = r.at();
        let name = r.string("mod name")?.into_owned();
        for what in ["mod author", "mod description", "mod readme"] {
            r.string(what)?;
        }
        let end = r.at();
        let mut project = Vec::with_capacity(end);
        project.extend_from_slice(&bytes[..lists_at]);
        project.extend_from_slice(&bytes[strings_at..end]);
        project.extend_from_slice(&bytes[lists_at..strings_at]);
        Ok(Self { name, project, files })
    }
}

/// A folder name for the `index`th mod of a package, from its name.
fn folder_name(name: &str, index: u32) -> String {
    let clean: String =
        name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
    let clean = clean.trim().trim_end_matches('.');
    if clean.is_empty() { format!("mod {}", index.saturating_add(1)) } else { clean.to_owned() }
}

fn copy_range(file: &mut File, (at, len): (u64, u32), to: &Path) -> io::Result<()> {
    file.seek(SeekFrom::Start(at))?;
    let mut out = File::create(to)?;
    let copied = io::copy(&mut file.by_ref().take(u64::from(len)), &mut out)?;
    if copied == u64::from(len) { Ok(()) } else { Err(invalid(format!("{}: the package is cut short", to.display()))) }
}

/// Skips to the next multiple of 16 bytes.
fn align(file: &mut File) -> io::Result<()> {
    let at = file.stream_position()?;
    file.seek(SeekFrom::Start(at.next_multiple_of(16))).map(drop)
}

fn read_u32(file: &mut File) -> io::Result<u32> {
    let mut b = [0; 4];
    file.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn read_u64(file: &mut File) -> io::Result<u64> {
    let mut b = [0; 8];
    file.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    let mut v = [0; 4];
    v.copy_from_slice(&bytes[at..][..4]);
    u32::from_le_bytes(v)
}

fn invalid(what: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

#[cfg(test)]
#[expect(clippy::arithmetic_side_effects, reason = "an overflow fails the test")]
#[path = "fmod_tests.rs"]
mod tests;
