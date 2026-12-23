//! Read archive names on a worker, without extracting files into the overlay.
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
    GAME.saturating_sub(1).saturating_sub(index as u32)
}

#[derive(Debug, Clone)]
pub(super) struct Source {
    pub archive: Archive,
    pub label: String,
}

pub(super) fn source(sources: &[Source], id: u32) -> Option<&Source> {
    sources.get(GAME.checked_sub(id)?.checked_sub(1)? as usize)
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

pub(crate) fn decode(bytes: &[u8]) -> String {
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

fn names(path: &Path) -> Result<Vec<Arc<str>>, bethesda_archive::Error> {
    Ok(bethesda_archive::names(path)?.iter().filter_map(|name| relative(&decode(name))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_decoded_with_forward_slashes_and_unsafe_ones_left_out() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("game.ba2");
        let names: [&[u8]; 3] = [b"misc\\note.txt", b"..\\escape.txt", b"caf\xe9.txt"];
        let mut bytes = [&b"BTDX\x01\0\0\0GNRL\x03\0\0\0"[..], &24u64.to_le_bytes()].concat();
        for name in names {
            bytes.extend((name.len() as u16).to_le_bytes());
            bytes.extend(name);
        }
        std::fs::write(&path, bytes).unwrap();
        let files = super::names(&path).unwrap();
        assert_eq!(files.iter().map(|f| f.as_ref()).collect::<Vec<_>>(), ["misc/note.txt", "café.txt"]);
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
