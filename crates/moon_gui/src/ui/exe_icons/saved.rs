//! The icons of the last run, in one file: shown at once at the next start, while the programs
//! themselves may be on a drive that has to spin up first.
//!
//! ```text
//! "MVICONS1", then per icon: path length, path (UTF-8), width, height (u32, LE), RGBA pixels
//! ```

use std::{
    io::Write as _,
    path::{Path, PathBuf},
};

use exe_icon::Icon;
use rustc_hash::FxHashMap;

const MAGIC: &[u8] = b"MVICONS1";

pub(super) type Icons = FxHashMap<PathBuf, Icon>;

/// The icons in `file`; those before the damage if it is damaged, none if it is missing.
pub(super) fn load(file: &Path) -> Icons {
    let mut icons = Icons::default();
    let Ok(bytes) = std::fs::read(file) else { return icons };
    let mut rest = bytes.strip_prefix(MAGIC).unwrap_or_default();
    while let Some((program, icon)) = entry(&mut rest) {
        icons.insert(program, icon);
    }
    icons
}

/// Replace `file` as a whole, so that another window never reads half of it. Its folder is made,
/// but not the one above: a home that was moved away must not come back.
pub(super) fn save(file: &Path, icons: &Icons) -> std::io::Result<()> {
    let Some(dir) = file.parent() else { return Ok(()) };
    if !dir.is_dir() {
        std::fs::create_dir(dir)?;
    }
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(&encode(icons))?;
    temp.persist(file)?;
    Ok(())
}

fn encode(icons: &Icons) -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    for (program, icon) in icons {
        // A path that is not Unicode is rare, and only read anew each time.
        let Some(path) = program.to_str() else { continue };
        let Ok(len) = u32::try_from(path.len()) else { continue };
        bytes.extend(len.to_le_bytes());
        bytes.extend(path.as_bytes());
        bytes.extend(icon.width.to_le_bytes());
        bytes.extend(icon.height.to_le_bytes());
        bytes.extend(&icon.rgba);
    }
    bytes
}

/// Take the next icon off `bytes`; `None` at the end, or at what is no icon.
fn entry(bytes: &mut &[u8]) -> Option<(PathBuf, Icon)> {
    let len = number(bytes)?;
    let path = std::str::from_utf8(bytes.split_off(..len as usize)?).ok()?.into();
    let (width, height) = (number(bytes)?, number(bytes)?);
    let size = width.checked_mul(height)?.checked_mul(4)?;
    let rgba = bytes.split_off(..size as usize)?.to_vec();
    Some((path, Icon { width, height, rgba }))
}

fn number(bytes: &mut &[u8]) -> Option<u32> {
    let (number, rest) = bytes.split_first_chunk()?;
    *bytes = rest;
    Some(u32::from_le_bytes(*number))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_come_back_as_saved() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("cache").join("icons.bin");
        assert!(load(&file).is_empty());

        let icon = |n| Icon { width: 1, height: 2, rgba: vec![n; 8] };
        let icons: Icons = [("C:/ゲーム/a.exe".into(), icon(1)), ("b.exe".into(), icon(2))].into_iter().collect();
        save(&file, &icons).unwrap();
        assert_eq!(load(&file), icons);

        // Cut off, or something else: what can be read is, and nothing panics.
        let bytes = std::fs::read(&file).unwrap();
        for len in 0..bytes.len() {
            std::fs::write(&file, &bytes[..len]).unwrap();
            assert!(load(&file).len() < 2);
        }
        std::fs::write(&file, [MAGIC, &[255; 64]].concat()).unwrap();
        assert!(load(&file).is_empty());

        // The folder above is gone: not made again.
        assert!(save(&tmp.path().join("gone").join("cache").join("icons.bin"), &icons).is_err());
        assert!(!tmp.path().join("gone").exists());
    }
}
