// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Flagrum (GPL-3.0, https://github.com/Kizari/Flagrum):
// - src/Flagrum.Application/Features/ModManager/Services/ModManagerServiceBase.cs (loading projects)

//! Taking the mods of Flagrum's current profile: each mod's folder (project and fragments)
//! becomes a mod of the manager, enabled as it is in Flagrum.

use std::io;
use std::path::PathBuf;

use rustc_hash::FxHashMap;

use crate::pack::Guid;
use crate::project::{self, Project};
use crate::root::{FlagrumDir, mod_dirs};

/// A mod to take from Flagrum.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportMod {
    /// The name to give the mod: its project's name, made safe as a folder name.
    pub name: String,
    /// Its folder in Flagrum.
    pub dir: PathBuf,
    pub enabled: bool,
}

/// The current profile's mods: in the order Flagrum recorded them, then any it did not.
///
/// # Errors
/// Flagrum has no profile with mods.
pub fn plan(flagrum: &FlagrumDir) -> io::Result<Vec<ImportMod>> {
    let profile = flagrum
        .current_profile()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Flagrum has no profile with mods"))?;
    let states = flagrum.mod_states(profile).unwrap_or_default();
    let rank: FxHashMap<Guid, (usize, bool)> = states.iter().enumerate().map(|(i, s)| (s.id, (i, s.active))).collect();
    let mut mods: Vec<(usize, ImportMod)> = mod_dirs(&flagrum.mods_dir(profile))
        .into_iter()
        .filter_map(|dir| {
            let bytes = project::read(&dir).ok()?;
            let project = Project::parse(&bytes).ok()?;
            let (at, enabled) = rank.get(&project.id).copied().unwrap_or((usize::MAX, false));
            Some((at, ImportMod { name: folder_name(&project.name), dir, enabled }))
        })
        .collect();
    mods.sort_by(|(a, x), (b, y)| a.cmp(b).then_with(|| x.name.cmp(&y.name)));
    Ok(mods.into_iter().map(|(_, m)| m).collect())
}

/// `name` without the characters Windows forbids in file names (and without trailing dots
/// or spaces); `Flagrum mod` if nothing is left.
#[must_use]
pub fn folder_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .filter(|c| !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') && !c.is_control())
        .collect();
    let clean = clean.trim().trim_end_matches(['.', ' ']);
    if clean.is_empty() { "Flagrum mod".to_owned() } else { clean.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::tests::{Writer, project};
    use std::fs;

    #[test]
    fn mods_come_in_flagrums_order_with_their_states() {
        let tmp = tempfile::tempdir().unwrap();
        let flagrum = FlagrumDir { root: tmp.path().to_path_buf() };
        let profile = Guid([9; 16]);
        for (id, name) in [(1u8, "World Map"), (2, "Outfit: Noct?"), (3, "Unrecorded")] {
            let dir = flagrum.mods_dir(profile).join(format!("mod{id}"));
            fs::create_dir_all(&dir).unwrap();
            let bytes = project(id, name, &[]);
            fs::write(dir.join(project::PROJECT_FILE), zstd::stream::encode_all(&bytes[..], 0).unwrap()).unwrap();
        }
        let mut w = Writer::default();
        w.u8(1).i32(2).bytes(&[2; 16]).u8(2).u8(1).u8(0).bytes(&[1; 16]).u8(2).u8(0).u8(0);
        let states = tmp.path().join("profiles").join(profile.to_string());
        fs::create_dir_all(&states).unwrap();
        fs::write(states.join("mod_state.zstd"), zstd::stream::encode_all(&w.0[..], 0).unwrap()).unwrap();

        let mods = plan(&flagrum).unwrap();
        let got: Vec<(&str, bool)> = mods.iter().map(|m| (m.name.as_str(), m.enabled)).collect();
        assert_eq!(got, [("Outfit Noct", true), ("World Map", false), ("Unrecorded", false)]);
    }
}
