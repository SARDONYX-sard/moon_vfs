//! `ctx.mods.file_version(path)`: the version of a DLL or EXE, from its version resource.
//! A config's place may depend on the version of the library that reads it, and the version of
//! the mod says nothing about that when the mod was put together by hand.

use std::{fs::File, io::Read as _, path::Path};

/// `VS_FIXEDFILEINFO`: its signature `0xFEEF04BD`, then the structure's version 1.0.
const FIXED_INFO: [u8; 8] = [0xBD, 0x04, 0xEF, 0xFE, 0, 0, 1, 0];
/// The largest file read whole. Libraries of mods are a few MB.
const LIMIT: u64 = 256 * 1024 * 1024;

/// `path` below the first of `roots` that has it, and its version. A file without a version
/// still hides those of the later roots, as it does for the game.
pub(crate) fn first(roots: impl IntoIterator<Item = std::path::PathBuf>, path: &str) -> Option<String> {
    let file = roots.into_iter().map(|root| root.join(path)).find(|file| file.is_file())?;
    read(&file)
}

fn read(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    File::open(path).ok()?.take(LIMIT).read_to_end(&mut bytes).ok()?;
    find(&bytes)
}

/// The structure is searched for rather than reached through the PE headers: its signature with
/// the version is unique in practice, and this needs no parser of the resource tree.
fn find(bytes: &[u8]) -> Option<String> {
    let at = bytes.windows(FIXED_INFO.len()).position(|w| w == FIXED_INFO)?;
    let word = |index: usize| {
        let start = at.checked_add(FIXED_INFO.len())?.checked_add(index.checked_mul(2)?)?;
        let pair = bytes.get(start..start.checked_add(2)?)?;
        Some(u16::from_le_bytes([pair[0], pair[1]]))
    };
    // Two little-endian DWORDs, each with its high word last.
    Some(format!("{}.{}.{}.{}", word(1)?, word(0)?, word(3)?, word(2)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_file_version_of_the_first_root_with_the_file() {
        let tmp = tempfile::tempdir().unwrap();
        let mut dll = b"MZ padding".to_vec();
        dll.extend(FIXED_INFO);
        dll.extend([0, 0, 5, 0, 2, 0, 1, 0]);
        for mod_name in ["high", "low"] {
            std::fs::create_dir(tmp.path().join(mod_name)).unwrap();
        }
        std::fs::write(tmp.path().join("low/a.dll"), &dll).unwrap();
        let roots = || ["high", "low"].map(|name| tmp.path().join(name));
        assert_eq!(first(roots(), "a.dll").as_deref(), Some("5.0.1.2"));
        std::fs::write(tmp.path().join("high/a.dll"), "no version").unwrap();
        assert_eq!(first(roots(), "a.dll"), None);
        assert_eq!(first(roots(), "b.dll"), None);
        assert_eq!(find(&dll[..dll.len() - 1]), None, "cut short");
    }
}
