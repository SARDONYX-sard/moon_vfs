// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Flagrum (GPL-3.0, https://github.com/Kizari/Flagrum):
// - src/Flagrum.Application/Features/ModManager/Project/FlagrumProject.cs
// - src/Flagrum.Application/Features/ModManager/Project/FlagrumProjectArchive.cs
// - src/Flagrum.Application/Features/ModManager/Instructions/Abstractions/*.cs (union tags, members)
// - src/Flagrum.Application/Features/ModManager/Instructions/*.cs

//! A Flagrum mod project (`project.fproj`): zstd-compressed MemoryPack naming the archives the
//! mod changes or creates and what it does to each file in them.

use std::borrow::Cow;
use std::path::Path;

use crate::pack::{Guid, PackError, Reader, Result};

/// The project file's name in a mod's folder.
pub const PROJECT_FILE: &str = "project.fproj";

/// A parsed project; strings borrow from the decompressed bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project<'a> {
    /// The mod's id; also the name of its folder in Flagrum's `earc/<profile>` folder.
    pub id: Guid,
    pub name: Cow<'a, str>,
    pub author: Cow<'a, str>,
    pub archives: Vec<ProjectArchive<'a>>,
    /// Instructions outside archives: loose files and hook features.
    pub instructions: Vec<Global<'a>>,
}

/// Whether an archive is the game's own (changed through a patch archive) or the mod's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeType {
    /// Files of an existing game archive, overridden by a patch archive.
    Change,
    /// A new archive the mod adds to the game's data folder.
    Create,
}

/// An archive the mod changes or creates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectArchive<'a> {
    pub kind: ChangeType,
    /// Path below the game's `datas` folder, Windows separators as stored.
    pub relative_path: Cow<'a, str>,
    /// `EbonyArchiveFlags` of a created archive.
    pub flags: u32,
    pub instructions: Vec<Packed<'a>>,
}

/// What a mod does to a file in an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packed<'a> {
    pub kind: PackedKind,
    pub uri: Cow<'a, str>,
    /// `EbonyArchiveFileFlags` given by the instruction (used by references).
    pub flags: u32,
    /// The file's data: a fragment (`.ffg`) for installed mods; empty for removals and
    /// references.
    pub file_path: Cow<'a, str>,
}

/// The kinds of packed instructions (MemoryPack union tags 0-4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackedKind {
    Add,
    Replace,
    Remove,
    AddReference,
    /// Appends an image to a texture array; needs texture building, which is not supported.
    AddToTextureArray,
}

/// An instruction outside archives (MemoryPack union tags 0-2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Global<'a> {
    /// A loose file added below `datas`.
    AddLoose { relative_path: Cow<'a, str>, file_path: Cow<'a, str> },
    /// A hook feature of Flagrum's own game hook; not supported.
    EnableHook { feature: i32 },
    /// A loose file of the game replaced.
    ReplaceLoose { relative_path: Cow<'a, str>, file_path: Cow<'a, str> },
}

impl<'a> Project<'a> {
    /// Parses decompressed project bytes (see [`read`]).
    ///
    /// # Errors
    /// The bytes are not a project.
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let mut r = Reader::new(bytes);
        r.object("project")?.ok_or_else(|| r.error("null project"))?;
        let id = r.guid("project id")?;
        r.i32("project flags")?;
        let name = r.string("project name")?;
        let author = r.string("project author")?;
        r.string("project description")?;
        r.string("project readme")?;
        let count = r.len("archive list")?.unwrap_or(0);
        let mut archives = Vec::with_capacity(count.min(1024));
        for _ in 0..count {
            archives.push(archive(&mut r)?);
        }
        let count = r.len("instruction list")?.unwrap_or(0);
        let mut instructions = Vec::with_capacity(count.min(1024));
        for _ in 0..count {
            if let Some(global) = global(&mut r)? {
                instructions.push(global);
            }
        }
        Ok(Self { id, name, author, archives, instructions })
    }
}

/// Reads and decompresses `<dir>/project.fproj`; parse the result with [`Project::parse`].
///
/// # Errors
/// The file cannot be read or is not zstd.
pub fn read(dir: &Path) -> std::io::Result<Vec<u8>> {
    crate::pack::unwrap_zstd(&std::fs::read(dir.join(PROJECT_FILE))?)
}

pub(crate) fn archive<'a>(r: &mut Reader<'a>) -> Result<ProjectArchive<'a>> {
    r.object("archive")?.ok_or_else(|| r.error("null archive"))?;
    let kind = match r.i32("archive type")? {
        0 => ChangeType::Change,
        1 => ChangeType::Create,
        _ => return Err(r.error("archive type")),
    };
    let relative_path = r.string("archive path")?;
    let flags = r.u32("archive flags")?;
    let count = r.len("archive instructions")?.unwrap_or(0);
    let mut instructions = Vec::with_capacity(count.min(1 << 16));
    for _ in 0..count {
        instructions.push(packed(r)?);
    }
    Ok(ProjectArchive { kind, relative_path, flags, instructions })
}

fn packed<'a>(r: &mut Reader<'a>) -> Result<Packed<'a>> {
    let kind = match r.union("packed instruction")? {
        Some(0) => PackedKind::Add,
        Some(1) => PackedKind::Replace,
        Some(2) => PackedKind::Remove,
        Some(3) => PackedKind::AddReference,
        Some(4) => PackedKind::AddToTextureArray,
        _ => return Err(r.error("packed instruction tag")),
    };
    let members = r.object("packed instruction")?.unwrap_or(0);
    // Base class members first: `Uri`, `Flags`; then an asset's `FilePath`, `FileLastModified`.
    let uri = r.string("instruction uri")?;
    let flags = r.u32("instruction flags")?;
    let file_path = if members >= 4 {
        let path = r.string("instruction file")?;
        r.i64("instruction file time")?;
        path
    } else {
        Cow::Borrowed("")
    };
    Ok(Packed { kind, uri, flags, file_path })
}

pub(crate) fn global<'a>(r: &mut Reader<'a>) -> Result<Option<Global<'a>>> {
    let Some(tag) = r.union("instruction")? else { return Ok(None) };
    r.object("instruction")?;
    Ok(Some(match tag {
        0 | 2 => {
            let relative_path = r.string("loose path")?;
            let file_path = r.string("loose file")?;
            if tag == 0 {
                Global::AddLoose { relative_path, file_path }
            } else {
                Global::ReplaceLoose { relative_path, file_path }
            }
        }
        1 => Global::EnableHook { feature: r.i32("hook feature")? },
        _ => return Err(PackError { at: 0, what: "instruction tag" }),
    }))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// MemoryPack writer for test fixtures.
    #[derive(Default)]
    pub(crate) struct Writer(pub(crate) Vec<u8>);

    impl Writer {
        pub(crate) fn u8(&mut self, v: u8) -> &mut Self {
            self.0.push(v);
            self
        }
        pub(crate) fn i32(&mut self, v: i32) -> &mut Self {
            self.0.extend_from_slice(&v.to_le_bytes());
            self
        }
        pub(crate) fn i64(&mut self, v: i64) -> &mut Self {
            self.0.extend_from_slice(&v.to_le_bytes());
            self
        }
        pub(crate) fn bytes(&mut self, v: &[u8]) -> &mut Self {
            self.0.extend_from_slice(v);
            self
        }
        pub(crate) fn string(&mut self, v: &str) -> &mut Self {
            if v.is_empty() {
                return self.i32(0);
            }
            let len = i32::try_from(v.len()).unwrap();
            self.i32(!len).i32(len).bytes(v.as_bytes())
        }
    }

    /// A project: `archives` of (type, path, [(tag, uri, flags, ffg)]), and one loose file.
    /// `(union tag, uri, flags, fragment path)` of a packed instruction.
    pub(crate) type File<'a> = (u8, &'a str, u32, &'a str);

    pub(crate) fn project(id: u8, name: &str, archives: &[(i32, &str, &[File<'_>])]) -> Vec<u8> {
        let mut w = Writer::default();
        w.u8(8).bytes(&[id; 16]).i32(0).string(name).string("author").string("").string("");
        w.i32(i32::try_from(archives.len()).unwrap());
        for (kind, path, files) in archives {
            w.u8(4).i32(*kind).string(path).i32(0).i32(i32::try_from(files.len()).unwrap());
            for (tag, uri, flags, ffg) in *files {
                w.u8(*tag);
                if ffg.is_empty() {
                    w.u8(2).string(uri).i32(i32::try_from(*flags).unwrap());
                } else {
                    w.u8(4).string(uri).i32(i32::try_from(*flags).unwrap()).string(ffg).i64(0);
                }
            }
        }
        w.i32(2);
        w.u8(0).u8(2).string(r"bin\readme.txt").string(r"C:\elsewhere\readme.txt");
        w.u8(1).u8(1).i32(3);
        w.0
    }

    #[test]
    fn parses_archives_and_instructions_borrowing_strings() {
        let bytes = project(
            7,
            "Map",
            &[(0, r"menu\a.earc", &[(1, "data://menu/a.tif", 0, r"C:\x\1.ffg"), (3, "data://b.ebex@", 5, "")])],
        );
        let p = Project::parse(&bytes).unwrap();
        assert_eq!(p.id, Guid([7; 16]));
        assert!(matches!(p.name, Cow::Borrowed("Map")));
        let a = &p.archives[0];
        assert_eq!((a.kind, &*a.relative_path), (ChangeType::Change, r"menu\a.earc"));
        assert_eq!(a.instructions[0].kind, PackedKind::Replace);
        assert_eq!(a.instructions[0].file_path, r"C:\x\1.ffg");
        assert_eq!((a.instructions[1].kind, a.instructions[1].flags), (PackedKind::AddReference, 5));
        assert_eq!(p.instructions.len(), 2);
        assert!(matches!(p.instructions[1], Global::EnableHook { feature: 3 }));
    }
}
