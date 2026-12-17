//! Content types of a mod, from the file index before game-root files are split off.

use crate::{ModId, Session};
use moon_overlay::ModFiles;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ContentKind {
    Plugins,
    Archives,
    Textures,
    Meshes,
    Scripts,
    Audio,
    Interface,
    Animations,
    Config,
    Libraries,
    Other,
}

fn kind(path: &str) -> ContentKind {
    use ContentKind::*;
    let dir = path.split_once('/').map_or("", |(d, _)| d);
    let ext = path.rsplit_once('.').map_or("", |(_, e)| e);
    match (dir, ext) {
        ("", "esm" | "esp" | "esl") => Plugins,
        ("", "bsa" | "ba2" | "pak" | "earc") => Archives,
        ("interface", _) | (_, "swf" | "gfx") => Interface,
        ("animations", _) | (_, "hkx" | "kf") => Animations,
        ("textures", _) | (_, "dds" | "tga") => Textures,
        ("meshes", _) | (_, "nif" | "tri") => Meshes,
        ("scripts", _) | (_, "pex" | "psc" | "lua") => Scripts,
        ("sound" | "music", _) | (_, "wav" | "xwm" | "fuz" | "mp3" | "ogg") => Audio,
        (_, "ini" | "cfg" | "toml" | "json" | "yaml" | "yml") => Config,
        (_, "dll" | "asi" | "so") => Libraries,
        _ => Other,
    }
}

pub(super) fn classify(files: &ModFiles) -> Vec<ContentKind> {
    let mut kinds = Vec::new();
    for file in files.iter() {
        let value = kind(&file.key);
        if !kinds.contains(&value) {
            kinds.push(value);
        }
    }
    kinds.sort_unstable();
    kinds
}

impl Session {
    pub fn mod_content(&self, id: ModId) -> &[ContentKind] {
        self.contents.get(&id).map_or(&[], Vec::as_slice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_uses_visible_files_and_keeps_each_type_once() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir(temp.path().join("Meshes")).unwrap();
        for path in ["Test.ESP", "Test.bsa", "meta.ini", "Test.ini.mohidden", "Meshes/a.nif", "b.NIF", "Meshes/a.hkx"] {
            std::fs::write(temp.path().join(path), "").unwrap();
        }
        use ContentKind::*;
        assert_eq!(classify(&moon_overlay::scan_dir(temp.path()).unwrap()), [Plugins, Archives, Meshes, Animations]);
    }
}
