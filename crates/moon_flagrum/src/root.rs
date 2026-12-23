// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Flagrum (GPL-3.0, https://github.com/Kizari/Flagrum):
// - src/Flagrum.Application/Services/ProfileService.cs (where Flagrum keeps its files)
// - src/Flagrum.Application/Features/Settings/Data/Configuration.cs (the current profile)
// - src/Flagrum.Application/Features/ModManager/Data/ModsState.cs (which mods are enabled)

//! Flagrum's own folder (`%LOCALAPPDATA%/Flagrum`, wherever `Flagrum.exe` is installed): its
//! profiles, each profile's mods (`earc/<profile>/<mod>/`) and which of them are enabled.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::pack::{Guid, Reader, unwrap_zstd};
use crate::project::PROJECT_FILE;

/// Flagrum's data folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlagrumDir {
    pub root: PathBuf,
}

/// A mod's enabled state in a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModState {
    pub id: Guid,
    pub active: bool,
}

impl FlagrumDir {
    /// `%LOCALAPPDATA%/Flagrum`, when Flagrum has run on this machine.
    #[must_use]
    pub fn locate() -> Option<Self> {
        let root = dirs::data_local_dir()?.join("Flagrum");
        root.join("earc").is_dir().then_some(Self { root })
    }

    /// Flagrum's data folder at `dir`: the folder with its `earc` folder, or Flagrum's
    /// install folder (where `Flagrum.exe` is, in `current`) when that holds its data, or a
    /// profile's mods folder `earc/<profile>` itself.
    #[must_use]
    pub fn at(dir: &Path) -> Option<Self> {
        let mut candidates = vec![dir.to_path_buf()];
        // `<root>/current/Flagrum.exe` picked: the root is one up.
        candidates.extend(dir.parent().map(Path::to_path_buf));
        // `<root>/earc/<profile>` picked: the root is two up.
        candidates.extend(dir.parent().and_then(Path::parent).map(Path::to_path_buf));
        candidates.into_iter().find(|root| root.join("earc").is_dir()).map(|root| Self { root })
    }

    /// The profile Flagrum has selected, falling back to the only profile with mods.
    #[must_use]
    pub fn current_profile(&self) -> Option<Guid> {
        let selected = fs::read(self.root.join("configuration.fcg"))
            .ok()
            .and_then(|bytes| unwrap_zstd(&bytes).ok())
            .and_then(|config| {
                // `Configuration`: the object header, then `_clientId`, then `_currentProfile`.
                let mut r = Reader::new(&config);
                r.object("configuration").ok()??;
                r.guid("client id").ok()?;
                r.guid("current profile").ok()
            })
            .filter(|id| self.mods_dir(*id).is_dir());
        selected.or_else(|| {
            let mut with_mods = self.profiles().into_iter().filter(|id| !mod_dirs(&self.mods_dir(*id)).is_empty());
            let only = with_mods.next()?;
            with_mods.next().is_none().then_some(only)
        })
    }

    /// Profiles with a mods folder.
    #[must_use]
    pub fn profiles(&self) -> Vec<Guid> {
        let Ok(dir) = fs::read_dir(self.root.join("earc")) else { return Vec::new() };
        dir.filter_map(|e| parse_guid(e.ok()?.file_name().to_str()?)).collect()
    }

    /// The folder holding a profile's mods, one folder per mod.
    #[must_use]
    pub fn mods_dir(&self, profile: Guid) -> PathBuf {
        self.root.join("earc").join(profile.to_string())
    }

    /// The profile's mod states, in the order Flagrum recorded them.
    ///
    /// # Errors
    /// The state file cannot be read or parsed.
    pub fn mod_states(&self, profile: Guid) -> io::Result<Vec<ModState>> {
        let path = self.root.join("profiles").join(profile.to_string()).join("mod_state.zstd");
        let bytes = unwrap_zstd(&fs::read(path)?)?;
        parse_states(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }
}

/// Parses `ModsState`: a dictionary of mod id to `{ IsActive, IsPinned }`.
fn parse_states(bytes: &[u8]) -> crate::pack::Result<Vec<ModState>> {
    let mut r = Reader::new(bytes);
    r.object("mod states")?;
    let count = r.len("mod state count")?.unwrap_or(0);
    let mut out = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        let id = r.guid("mod id")?;
        let members = r.object("mod state")?.unwrap_or(0);
        let active = members >= 1 && r.bool("active")?;
        for _ in 1..members {
            r.u8("pinned")?;
        }
        out.push(ModState { id, active });
    }
    Ok(out)
}

/// The mod folders (those with a project file) in `dir`.
#[must_use]
pub fn mod_dirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(read) = fs::read_dir(dir) else { return Vec::new() };
    read.filter_map(|e| {
        let path = e.ok()?.path();
        path.join(PROJECT_FILE).is_file().then_some(path)
    })
    .collect()
}

/// Parses the text form of a GUID back into its stored bytes.
#[must_use]
pub fn parse_guid(text: &str) -> Option<Guid> {
    let hex: String = text.chars().filter(|&c| c != '-').collect();
    if hex.len() != 32 || text.len() != 36 {
        return None;
    }
    let mut b = [0u8; 16];
    for (byte, digits) in b.iter_mut().zip(hex.as_bytes().as_chunks::<2>().0) {
        *byte = u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()?;
    }
    // The first three fields are stored little-endian.
    b[..4].reverse();
    b[4..6].reverse();
    b[6..8].reverse();
    Some(Guid(b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::tests::Writer;

    #[test]
    fn a_picked_folder_finds_flagrums_data_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Flagrum");
        let profile = root.join("earc").join("01234567-89ab-cdef-0123-456789abcdef");
        fs::create_dir_all(&profile).unwrap();
        fs::create_dir_all(root.join("current")).unwrap();
        for picked in [&root, &root.join("current"), &profile] {
            assert_eq!(FlagrumDir::at(picked), Some(FlagrumDir { root: root.clone() }), "{}", picked.display());
        }
        assert_eq!(FlagrumDir::at(tmp.path()), None);
    }

    #[test]
    fn guids_round_trip_through_text() {
        let text = "01234567-89ab-cdef-0123-456789abcdef";
        assert_eq!(parse_guid(text).unwrap().to_string(), text);
        assert!(parse_guid("thumbnails").is_none());
    }

    #[test]
    fn states_keep_their_order_and_flags() {
        let mut w = Writer::default();
        w.u8(1).i32(2);
        w.bytes(&[1; 16]).u8(2).u8(1).u8(0);
        w.bytes(&[2; 16]).u8(2).u8(0).u8(1);
        let states = parse_states(&w.0).unwrap();
        assert_eq!(
            states,
            [ModState { id: Guid([1; 16]), active: true }, ModState { id: Guid([2; 16]), active: false }]
        );
    }

    #[test]
    fn the_selected_profile_is_read_from_the_configuration() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = FlagrumDir { root: tmp.path().to_path_buf() };
        let (a, b) = (Guid([0xa; 16]), Guid([0xb; 16]));
        for id in [a, b] {
            let m = dir.mods_dir(id).join("mod");
            fs::create_dir_all(&m).unwrap();
            fs::write(m.join(PROJECT_FILE), b"").unwrap();
        }
        assert_eq!(dir.current_profile(), None, "two profiles with mods and no configuration");
        let mut w = Writer::default();
        w.u8(11).bytes(&[0; 16]).bytes(&b.0);
        fs::write(tmp.path().join("configuration.fcg"), zstd::stream::encode_all(&w.0[..], 0).unwrap()).unwrap();
        assert_eq!(dir.current_profile(), Some(b));
    }
}
