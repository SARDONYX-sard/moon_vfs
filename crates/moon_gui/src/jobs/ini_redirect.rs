//! Lua requests a basename and one subfolder. The launcher owns both absolute paths.
use moon_overlay::{ExtraKind, ExtraLink};
use std::{collections::BTreeMap, fs, path::Path};

fn component(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        && !matches!(
            name.to_ascii_uppercase().as_str(),
            "CON"
                | "AUX"
                | "PRN"
                | "NUL"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        )
}

pub(super) fn links(
    documents: &Path,
    game: &Path,
    requests: &BTreeMap<String, String>,
) -> Result<Vec<ExtraLink>, String> {
    let root = documents.join("My Games");
    if game.parent() != Some(root.as_path()) || game.file_name().is_none() {
        return Err("INI redirection requires a game documents folder directly under Documents/My Games".into());
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut links = Vec::new();
    for (name, folder) in requests {
        let valid = name.rsplit_once('.').is_some_and(|(stem, ext)| component(stem) && ext.eq_ignore_ascii_case("ini"));
        if !valid || !component(folder) || !seen.insert(name.to_ascii_lowercase()) {
            return Err(format!("Invalid or duplicate INI redirect: {name} -> {folder}"));
        }
        // usvfs source is the physical file. The program opens the virtual target.
        links.push(ExtraLink { source: game.join(folder).join(name), target: root.join(name), kind: ExtraKind::File });
    }
    Ok(links)
}

/// A launched program may create the INI on its first write. Don't replace either file.
pub(super) fn prepare(links: &[ExtraLink]) -> Result<(), String> {
    for link in links {
        let dir = link.source.parent().ok_or("Missing INI directory")?;
        let root = link.target.parent().ok_or("Missing My Games directory")?;
        let game = dir.parent().ok_or("Missing game directory")?;
        for (part, is_dir) in
            [(game, true), (dir, true), (link.source.as_path(), false), (link.target.as_path(), false)]
        {
            match fs::symlink_metadata(part) {
                Ok(meta) if redirected(&meta) || meta.is_dir() != is_dir => {
                    return Err(format!("Unexpected INI redirect path: {}", part.display()));
                }
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
                _ => {}
            }
        }
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        if !dir.canonicalize().map_err(|e| e.to_string())?.starts_with(root.canonicalize().map_err(|e| e.to_string())?)
        {
            return Err("INI redirect leaves Documents/My Games".into());
        }
    }
    Ok(())
}

fn redirected(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        // A junction can leave the game folder, just like a symbolic link.
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_only_the_stray_file_and_preserves_both_files() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("My Games");
        let game = root.join("Skyrim Special Edition");
        let requests = BTreeMap::from([("Skyrim.INI".into(), "SKSE".into())]);
        let links = links(temp.path(), &game, &requests).unwrap();
        prepare(&links).unwrap();
        assert_eq!(links[0].target, root.join("Skyrim.INI"));
        assert_eq!(links[0].source, game.join("SKSE/Skyrim.INI"));
        assert!(!links[0].source.exists());
        fs::write(&links[0].source, "SKSE").unwrap();
        fs::write(&links[0].target, "original").unwrap();
        prepare(&links).unwrap();
        assert_eq!(fs::read_to_string(&links[0].target).unwrap(), "original");
        assert_eq!(fs::read_to_string(&links[0].source).unwrap(), "SKSE");
    }

    #[test]
    fn rejects_other_paths_and_files() {
        let docs = Path::new("Documents");
        let game = docs.join("My Games/Skyrim Special Edition");
        for (name, folder) in
            [("../x.ini", "SKSE"), ("x.ini", r"..\other"), ("x.exe", "SKSE"), ("NUL.ini", "SKSE"), ("x.ini", "C:")]
        {
            assert!(links(docs, &game, &BTreeMap::from([(name.into(), folder.into())])).is_err());
        }
    }
}
