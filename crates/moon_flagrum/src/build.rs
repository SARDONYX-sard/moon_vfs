// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Flagrum (GPL-3.0, https://github.com/Kizari/Flagrum):
// - src/Flagrum.Application/Features/ModManager/Services/FFXVModManager.cs (`ApplyMod`)
// - src/Flagrum.Application/Features/ModManager/Instructions/*.cs (`Apply` of each instruction)

//! Building the enabled mods into the files Flagrum would write into the game's `datas`
//! folder: patch archives (`patch/patch1[_initial]/...`) with their patch indexes, the mods'
//! own archives and loose files. The output is a folder of its own, mounted over `datas` by
//! the VFS, so the game folder is never written.
//!
//! What Flagrum itself applied to the game folder (mods enabled in Flagrum) is left out: its
//! archives are not merged in, and the game's patch indexes are shown without references to
//! them, so a run shows only the mods enabled here, whatever Flagrum's state.

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use rustc_hash::FxHashMap;

use crate::common_all::is_initial;
use crate::earc::{self, Archive, Entry, Source, archive_flags, file_flags};
use crate::fragment::Fragment;
use crate::hash;
use crate::project::{ChangeType, Global, Packed, PackedKind, Project, ProjectArchive};

/// A mod to build: its folder and parsed project.
#[derive(Debug, Clone, Copy)]
pub struct ModDir<'a> {
    pub dir: &'a Path,
    pub project: &'a Project<'a>,
}

/// What a build did; `skipped` names what could not be built.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub archives: usize,
    pub loose: usize,
    pub skipped: Vec<String>,
}

struct Slot {
    /// Output path below the build folder, `/`-separated.
    out: String,
    archive: Archive,
    /// The patch index (`patch1` / `patch1_initial`) referencing this archive, for changes.
    index: Option<&'static str>,
    /// Path below `datas` of the game's own archive at this place, merged under the mods.
    base: Option<PathBuf>,
    /// Files of `base` left out: references to archives Flagrum applied to the game folder.
    stale: Vec<u64>,
}

/// Builds `mods` (highest priority first: the first mod to give a file wins, as Flagrum's
/// first applied mod does) into `out`, which is emptied first. `game_data` is the game's
/// `datas` folder, whose archives at the same places are kept under the mods' files (not
/// those Flagrum built: see the module's docs).
///
/// # Errors
/// `out` cannot be written, or a mod's fragment cannot be read.
pub fn build(mods: &[ModDir<'_>], game_data: &Path, out: &Path) -> io::Result<Report> {
    let mut report = Report::default();
    let mut slots: FxHashMap<String, Slot> = FxHashMap::default();
    let mut loose: FxHashMap<String, (String, PathBuf)> = FxHashMap::default();
    for m in mods {
        let name = &m.project.name;
        for archive in &m.project.archives {
            add_archive(&mut slots, m.dir, archive, game_data, name, &mut report.skipped)?;
        }
        for global in &m.project.instructions {
            match global {
                Global::AddLoose { relative_path, file_path } | Global::ReplaceLoose { relative_path, file_path } => {
                    let rel = relative_path.replace('\\', "/");
                    let Some(source) = mod_file(m.dir, file_path) else {
                        report.skipped.push(format!("{name}: missing loose file {rel}"));
                        continue;
                    };
                    loose.entry(rel.to_ascii_lowercase()).or_insert((rel, source));
                }
                Global::EnableHook { .. } => {
                    report.skipped.push(format!("{name}: Flagrum hook features need Flagrum's game hook"));
                }
            }
        }
    }
    add_indexes(&mut slots, game_data);

    reset_dir(out)?;
    let slots: Vec<Slot> = slots.into_values().filter(|s| !s.archive.files.is_empty() || !s.stale.is_empty()).collect();
    report.archives = slots.len();
    write_all(&slots, out)?;
    for (rel, source) in loose.into_values() {
        let to = join(out, &rel);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        if fs::hard_link(&source, &to).is_err() {
            fs::copy(&source, &to)?;
        }
        report.loose = report.loose.saturating_add(1);
    }
    Ok(report)
}

fn add_archive(
    slots: &mut FxHashMap<String, Slot>,
    dir: &Path,
    archive: &ProjectArchive<'_>,
    game_data: &Path,
    name: &str,
    skipped: &mut Vec<String>,
) -> io::Result<()> {
    if archive.instructions.is_empty() {
        return Ok(());
    }
    let rel = archive.relative_path.replace('\\', "/");
    let (out, index, game_path) = match archive.kind {
        ChangeType::Change => {
            let folder = if is_initial(&rel) { "patch1_initial" } else { "patch1" };
            let out = format!("patch/{folder}/{rel}");
            (out.clone(), Some(folder), out)
        }
        ChangeType::Create => (rel.clone(), None, rel),
    };
    let slot = slots.entry(out.to_ascii_lowercase()).or_insert_with(|| {
        let base = game_archive(&join(game_data, &game_path));
        let flags = archive.flags | archive_flags::HAS_LOOSE_DATA | archive_flags::FLAGRUM_MOD_ARCHIVE;
        Slot { out, archive: Archive::new_protected(flags), index, base, stale: Vec::new() }
    });
    for instruction in &archive.instructions {
        add_file(&mut slot.archive, dir, archive.kind, instruction, name, skipped)?;
    }
    Ok(())
}

fn add_file(
    archive: &mut Archive,
    dir: &Path,
    kind: ChangeType,
    instruction: &Packed<'_>,
    name: &str,
    skipped: &mut Vec<String>,
) -> io::Result<()> {
    let uri = &*instruction.uri;
    if archive.has(uri) {
        return Ok(());
    }
    match instruction.kind {
        PackedKind::Remove => {
            archive.add_raw(uri, file_flags::AUTOLOAD | file_flags::PATCHED_DELETED, b"deleted");
        }
        PackedKind::AddReference => archive.add_raw(uri, instruction.flags, b""),
        PackedKind::AddToTextureArray => {
            skipped.push(format!("{name}: texture array additions are not supported ({uri})"));
        }
        PackedKind::Add | PackedKind::Replace => {
            let fragment_path = mod_file(dir, &instruction.file_path)
                .or_else(|| Some(dir.join(format!("{}.ffg", hash::fragment_hash(uri)))).filter(|p| p.is_file()));
            let Some(path) = fragment_path.filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ffg")))
            else {
                skipped.push(format!("{name}: {uri} has no built fragment (re-save the mod in Flagrum)"));
                return Ok(());
            };
            let fragment = Fragment::read_header(&path)?;
            let mut flags = fragment.flags;
            if flags & file_flags::COMPRESSED != 0 {
                flags |= file_flags::COMPRESSED_STORED;
            }
            if instruction.kind == PackedKind::Add {
                if kind == ChangeType::Change {
                    flags |= file_flags::PATCHED;
                }
                if uri.rsplit('.').next().is_some_and(|ext| ext.contains("nav")) {
                    flags &= !file_flags::AUTOLOAD;
                }
            } else {
                flags &= !file_flags::AUTOLOAD;
            }
            let relative_path = if fragment.relative_path.trim().is_empty() {
                earc::default_relative_path(uri)
            } else {
                fragment.relative_path
            };
            let entry = Entry {
                uri: earc::stored_uri(uri).into_owned(),
                relative_path,
                size: fragment.original_size,
                flags,
                key: fragment.key,
                localization_type: 0,
                locale: 0,
                data: Source::File { path, offset: fragment.data_offset, len: u64::from(fragment.processed_size) },
            };
            archive.add(uri, entry);
        }
    }
    Ok(())
}

/// Adds each changed archive's reference to its patch index (`patch/<folder>/patchindex.earc`),
/// and drops the game's index's references to archives Flagrum applied (also when no mod here
/// changes that folder).
fn add_indexes(slots: &mut FxHashMap<String, Slot>, game_data: &Path) {
    for folder in ["patch1", "patch1_initial"] {
        let out = format!("patch/{folder}/patchindex.earc");
        let path = join(game_data, &out);
        let stale = stale_references(&path, game_data);
        if !stale.is_empty() {
            let slot = slots.entry(out.clone()).or_insert_with(|| Slot {
                base: Some(path),
                out,
                archive: Archive::new_protected(0),
                index: None,
                stale: Vec::new(),
            });
            slot.stale = stale;
        }
    }
    let mut references: Vec<(&'static str, String)> = Vec::new();
    for slot in slots.values() {
        let Some(folder) = slot.index else { continue };
        if slot.archive.files.is_empty() {
            continue;
        }
        let rel = &slot.out[format!("patch/{folder}/").len()..];
        references.push((folder, format!("data://patch/{folder}/{}", rel.replace(".earc", ".ebex@"))));
    }
    references.sort_unstable();
    for (folder, uri) in references {
        let out = format!("patch/{folder}/patchindex.earc");
        let slot = slots.entry(out.clone()).or_insert_with(|| Slot {
            base: Some(join(game_data, &out)).filter(|p| p.is_file()),
            out,
            archive: Archive::new_protected(0),
            index: None,
            stale: Vec::new(),
        });
        slot.archive.add_raw(&uri, file_flags::AUTOLOAD | file_flags::REFERENCE, b"");
    }
}

/// Writes the archives on all cores, the game's files merged under the mods' first.
fn write_all(slots: &[Slot], out: &Path) -> io::Result<()> {
    let next = AtomicUsize::new(0);
    let failure: Mutex<Option<io::Error>> = Mutex::new(None);
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(slots.len().max(1));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some(slot) = slots.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Err(e) = write_slot(slot, out) {
                        failure.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_or_insert(e);
                        return;
                    }
                }
            });
        }
    });
    failure.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner).map_or(Ok(()), Err)
}

fn write_slot(slot: &Slot, out: &Path) -> io::Result<()> {
    let path = join(out, &slot.out);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let Some(base) = &slot.base else { return slot.archive.write(&path) };
    let mut merged = earc::read(base)?;
    for id in &slot.stale {
        merged.files.remove(id);
    }
    // Mods win over the game's files; the game's archive keeps its own header.
    for (id, entry) in &slot.archive.files {
        merged.files.insert(*id, entry.clone());
    }
    merged.write(&path)
}

/// The game's archive at `path`, unless missing or built by Flagrum.
fn game_archive(path: &Path) -> Option<PathBuf> {
    (path.is_file() && !earc::is_flagrum_archive(path).unwrap_or(false)).then(|| path.to_path_buf())
}

/// The files of the patch index at `path` that reference archives Flagrum built below
/// `game_data` (none when the index is missing or unreadable).
fn stale_references(path: &Path, game_data: &Path) -> Vec<u64> {
    let Ok(index) = earc::read(path) else { return Vec::new() };
    index
        .files
        .iter()
        .filter(|(_, entry)| {
            let Some(rel) = entry.uri.strip_prefix("data://").and_then(|r| r.strip_suffix(".ebex@")) else {
                return false;
            };
            earc::is_flagrum_archive(&join(game_data, &format!("{rel}.earc"))).unwrap_or(false)
        })
        .map(|(id, _)| *id)
        .collect()
}

/// A file of the mod at `dir` named by an instruction's (absolute, maybe foreign) path: the
/// file of that name in the mod's folder, else the path itself.
fn mod_file(dir: &Path, file_path: &str) -> Option<PathBuf> {
    let name = file_path.rsplit(['\\', '/']).next().filter(|n| !n.is_empty())?;
    let local = dir.join(name);
    if local.is_file() {
        return Some(local);
    }
    Some(PathBuf::from(file_path)).filter(|p| p.is_file())
}

fn join(root: &Path, rel: &str) -> PathBuf {
    let mut path = root.to_path_buf();
    path.extend(rel.split('/').filter(|c| !c.is_empty() && *c != "." && *c != ".."));
    path
}

/// Empties `dir` (the build folder, owned by the caller), creating it if needed.
fn reset_dir(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    fs::create_dir_all(dir)
}

/// A fingerprint of everything a build reads: the mods (folders, projects and fragments with
/// their sizes and times) in order, and the game archives they merge with. Equal stamps mean
/// an earlier build of the same folder is still current.
#[must_use]
pub fn stamp(mods: &[ModDir<'_>], game_data: &Path) -> String {
    let mut text = String::new();
    let mut file = |path: &Path| {
        let meta = fs::metadata(path).ok();
        let time =
            meta.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
        let _ = writeln!(text, "{}|{:?}|{:?}", path.display(), meta.map(|m| m.len()), time.map(|t| t.as_nanos()));
    };
    for m in mods {
        file(&m.dir.join(crate::project::PROJECT_FILE));
        for archive in &m.project.archives {
            for i in &archive.instructions {
                if !i.file_path.is_empty() {
                    file(&mod_file(m.dir, &i.file_path).unwrap_or_default());
                }
            }
            let rel = archive.relative_path.replace('\\', "/");
            let folder = if is_initial(&rel) { "patch1_initial" } else { "patch1" };
            file(&join(game_data, &format!("patch/{folder}/{rel}")));
        }
    }
    for folder in ["patch1", "patch1_initial"] {
        file(&join(game_data, &format!("patch/{folder}/patchindex.earc")));
    }
    // The build's own version: a build by older code is not reused.
    text.push_str("v2");
    format!("{:016x}-{}", hash::fnv64(&text), text.len())
}

#[cfg(test)]
#[expect(clippy::arithmetic_side_effects, reason = "an overflow fails the test")]
#[path = "build_tests.rs"]
mod tests;
