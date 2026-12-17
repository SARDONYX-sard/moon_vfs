//! Read archive names on a worker, without extracting files into the overlay.
use ba2::{FileFormat, Reader as _};
use moon_core::{Archive, Session};
use std::{
    path::Path,
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
};

use super::GAME;

// Overlay layers grow from zero. Archive layers count down below the game sentinel.
pub(super) fn layer(index: usize) -> u32 {
    GAME - 1 - index as u32
}

#[derive(Debug, Clone)]
pub(super) struct Source {
    pub archive: Archive,
    pub label: String,
}

pub(super) fn source(sources: &[Source], id: u32) -> Option<&Source> {
    sources.get((GAME - id).checked_sub(1)? as usize)
}

#[derive(Default, Debug)]
pub(super) struct Index {
    archives: Vec<Archive>,
    pub files: Vec<(Source, Vec<Arc<str>>)>,
    pub errors: Vec<String>,
    scan: Option<Receiver<Scan>>,
    _lifetime: Arc<()>,
}

#[derive(Default, Debug)]
struct Scan {
    files: Vec<(Source, Vec<Arc<str>>)>,
    errors: Vec<String>,
}

impl Index {
    pub(super) fn scanning(&self) -> bool {
        self.scan.is_some()
    }

    pub(super) fn update(&mut self, session: &Session, real: bool) {
        let mut archives = session.archives();
        let game = session.instance.target_dir();
        archives.retain(|a| real || a.path.parent() != Some(&game));
        // Loose files win first, then later plugins. Unassociated archives are
        // browsable too (e.g. INI entries), at the lowest priority.
        let plugins = session.plugins().plugins();
        archives.sort_by_cached_key(|a| {
            std::cmp::Reverse(a.plugin.as_ref().and_then(|name| plugins.iter().position(|p| &p.name == name)))
        });
        if archives == self.archives {
            return;
        }
        let sources: Vec<_> = archives
            .iter()
            .map(|a| {
                let origin = a.origin.and_then(|id| session.mods().get(id)).map_or_else(
                    || {
                        if a.path.parent() == Some(&game) {
                            moon_i18n::t(moon_i18n::k::tree::GAME_DATA)
                        } else {
                            "Overwrite"
                        }
                    },
                    |m| m.name.as_str(),
                );
                Source { archive: a.clone(), label: format!("{origin} ({})", a.name) }
            })
            .collect();
        let (tx, rx) = mpsc::channel();
        let lifetime = Arc::new(());
        let active = Arc::downgrade(&lifetime);
        std::thread::spawn(move || {
            let mut result = Scan::default();
            for source in sources {
                // Switching profiles or hiding archives abandons this scan.
                if active.strong_count() == 0 {
                    return;
                }
                match names(&source.archive.path) {
                    Ok(files) => result.files.push((source, files)),
                    Err(err) => result.errors.push(format!("{}: {err}", source.archive.name)),
                }
            }
            let _ = tx.send(result);
        });
        *self = Self { archives, _lifetime: lifetime, scan: Some(rx), ..Self::default() };
    }

    pub(super) fn poll(&mut self) -> bool {
        let Some(rx) = &self.scan else { return false };
        match rx.try_recv() {
            Ok(result) => {
                self.files = result.files;
                self.errors = result.errors;
            }
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(err) => self.errors.push(err.to_string()),
        }
        self.scan = None;
        true
    }
}

fn decode(bytes: &[u8]) -> String {
    std::str::from_utf8(bytes)
        .map(str::to_owned)
        .unwrap_or_else(|_| encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned())
}

fn relative(name: &str) -> Option<Arc<str>> {
    let name = name.replace('\\', "/");
    if name.contains(':')
        || name.chars().any(char::is_control)
        || name.split('/').any(|c| matches!(c, "" | "." | ".."))
        || name.split('/').count() > 128
    {
        return None;
    }
    Some(name.into())
}

fn names(path: &Path) -> Result<Vec<Arc<str>>, Box<dyn std::error::Error>> {
    let mut files = Vec::new();
    match ba2::guess_format(&mut std::fs::File::open(path)?) {
        Some(FileFormat::TES3) => {
            let archive = ba2::tes3::Archive::read(path)?;
            files.extend(archive.keys().filter_map(|k| relative(&decode(k.name()))));
        }
        Some(FileFormat::FO4) => {
            let (archive, _) = ba2::fo4::Archive::read(path)?;
            files.extend(archive.keys().filter_map(|k| relative(&decode(k.name()))));
        }
        Some(FileFormat::TES4) => {
            let (archive, _) = ba2::tes4::Archive::read(path)?;
            for (dir, entries) in archive.iter() {
                let folder = decode(dir.name());
                for file in entries.keys() {
                    let leaf = decode(file.name());
                    let path = if matches!(folder.as_str(), "" | ".") { leaf } else { format!("{folder}/{leaf}") };
                    files.extend(relative(&path));
                }
            }
        }
        None => return Err("Unknown archive format".into()),
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ba2::{CompressableFrom as _, fo4, tes3, tes4};

    #[test]
    fn reads_named_entries_in_all_three_formats() {
        let tmp = tempfile::tempdir().unwrap();
        let create = |name: &str| std::fs::File::create(tmp.path().join(name)).unwrap();
        let check = |name: &str| {
            let files = names(&tmp.path().join(name)).unwrap();
            assert_eq!(files.len(), 1);
            assert_eq!(files[0].as_ref(), "misc/note.txt");
        };
        let archive: tes3::Archive =
            [(tes3::ArchiveKey::from(b"misc/note.txt"), tes3::File::from(b"test"))].into_iter().collect();
        archive.write(&mut create("old.bsa")).unwrap();
        check("old.bsa");
        let dir: tes4::Directory =
            [(tes4::DirectoryKey::from(b"note.txt"), tes4::File::from_decompressed(b"test"))].into_iter().collect();
        let archive: tes4::Archive = [(tes4::ArchiveKey::from(b"misc"), dir)].into_iter().collect();
        archive
            .write(&mut create("game.bsa"), &tes4::ArchiveOptions::builder().version(tes4::Version::SSE).build())
            .unwrap();
        check("game.bsa");
        let file: fo4::File = [fo4::Chunk::from_decompressed(b"test")].into_iter().collect();
        let archive: fo4::Archive = [(fo4::ArchiveKey::from(b"misc/note.txt"), file)].into_iter().collect();
        archive.write(&mut create("game.ba2"), &fo4::ArchiveOptions::builder().strings(true).build()).unwrap();
        check("game.ba2");
    }

    #[test]
    fn rejects_invalid_names_and_corrupt_archives() {
        for path in ["/abs", "../escape", "a/../b", "C:/file", "a//b", ""] {
            assert!(relative(path).is_none());
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("broken.ba2");
        std::fs::write(&path, b"BTDX").unwrap();
        assert!(names(&path).is_err());
    }
}
