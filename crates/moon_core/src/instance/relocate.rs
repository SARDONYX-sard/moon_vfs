//! A Steam game moved to another library (another drive): its folder in the instance
//! (and in an MO2 instance it came from) is stale, and nothing can be overlaid on a folder
//! that is gone. Steam knows where the game is now.

use std::path::{Component, Path, PathBuf};

use super::Instance;

impl Instance {
    /// When the game folder is gone, find the game in the Steam libraries (by its app id,
    /// else by its folder name) and point the instance at it: the game folder and the Run
    /// list's paths below it. Returns `(old, new)`; the configuration is not saved.
    pub fn relocate_steam_game(&mut self, steam: &moon_steam::Steam) -> Option<(PathBuf, PathBuf)> {
        let old = self.config.game_dir.clone();
        if old.is_dir() {
            return None;
        }
        let (app_dir, below) = split_steam_path(&old)?;
        let app = self
            .game
            .steam_ids
            .iter()
            .find_map(|&id| steam.find_app(id))
            .or_else(|| steam.find_install_dir(&app_dir))?;
        let new = if below.as_os_str().is_empty() { app.path } else { app.path.join(below) };
        if !new.is_dir() {
            return None;
        }
        let (from, to) = (slashed(&old), slashed(&new));
        for exe in &mut self.config.executables {
            exe.binary = rebase(&exe.binary, &from, &to);
            exe.working_dir = rebase(&exe.working_dir, &from, &to);
        }
        self.config.game_dir.clone_from(&new);
        Some((old, new))
    }
}

/// `<library>/steamapps/common/<app>/<below>` as (`<app>`, `<below>`).
fn split_steam_path(dir: &Path) -> Option<(String, PathBuf)> {
    let parts: Vec<Component<'_>> = dir.components().collect();
    let is = |c: &Component<'_>, name: &str| c.as_os_str().eq_ignore_ascii_case(name);
    let at = parts.windows(2).position(|w| is(&w[0], "steamapps") && is(&w[1], "common"))?;
    let [_, _, app, below @ ..] = parts.get(at..)? else { return None };
    Some((app.as_os_str().to_str()?.to_owned(), below.iter().collect()))
}

fn slashed(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/").trim_end_matches('/').to_owned()
}

/// `path` with its prefix `from` (a folder, case ignored, either separator) replaced by `to`;
/// unchanged when it is not below `from`.
fn rebase(path: &str, from: &str, to: &str) -> String {
    let p = path.replace('\\', "/");
    match (p.get(..from.len()), p.get(from.len()..)) {
        (Some(head), Some(rest)) if head.eq_ignore_ascii_case(from) && (rest.is_empty() || rest.starts_with('/')) => {
            format!("{to}{rest}")
        }
        _ => path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::{AppHome, GameRegistry, InstanceConfig, instance::Executable};

    #[test]
    fn a_game_moved_to_another_library_is_found_again() {
        let tmp = tempfile::tempdir().unwrap();
        // Steam's root library knows the second one, where the game is now.
        let (root, lib) = (tmp.path().join("steam"), tmp.path().join("G/SteamLibrary"));
        fs::create_dir_all(root.join("steamapps")).unwrap();
        let vdf = format!(r#""libraryfolders" {{ "1" {{ "path" "{}" }} }}"#, slashed(&lib));
        fs::write(root.join("steamapps/libraryfolders.vdf"), vdf).unwrap();
        let game = lib.join("steamapps/common/FINAL FANTASY VII REBIRTH");
        fs::create_dir_all(&game).unwrap();
        let manifest = r#""AppState" { "name" "FF7R" "installdir" "FINAL FANTASY VII REBIRTH" }"#;
        fs::write(lib.join("steamapps/appmanifest_2909400.acf"), manifest).unwrap();
        let steam = moon_steam::Steam::from_root(root);

        let home = AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
        let old = tmp.path().join("E/SteamLibrary/steamapps/common/FINAL FANTASY VII REBIRTH");
        let mut config = InstanceConfig::new("skyrimse", &old);
        let exe = format!("{}/ff7rebirth.exe", slashed(&old).to_uppercase());
        config.executables = vec![
            Executable { binary: exe, working_dir: slashed(&old), ..Executable::default() },
            Executable { binary: "D:/Tools/x.exe".into(), ..Executable::default() },
        ];
        let mut instance = Instance::create(&home, &GameRegistry::default(), "I", config).unwrap();

        // Skyrim's app id is not installed: found by the folder name.
        assert_eq!(instance.relocate_steam_game(&steam), Some((old, game.clone())));
        assert_eq!(instance.config.game_dir, game);
        let exes = &instance.config.executables;
        assert_eq!(exes[0].binary, format!("{}/ff7rebirth.exe", slashed(&game)));
        assert_eq!(exes[0].working_dir, slashed(&game));
        assert_eq!(exes[1].binary, "D:/Tools/x.exe");
        assert_eq!(instance.relocate_steam_game(&steam), None, "found: nothing to do");
    }

    #[test]
    fn keeps_the_folder_below_the_app() {
        let (app, below) = split_steam_path(Path::new("E:/Lib/steamapps/common/KH3/KH3/Binaries/Win64")).unwrap();
        assert_eq!((app.as_str(), below), ("KH3", PathBuf::from("KH3/Binaries/Win64")));
        assert_eq!(split_steam_path(Path::new("E:/Games/KH3")), None);
        assert_eq!(rebase("E:/a/bc/x", "E:/a/b", "G:/b"), "E:/a/bc/x");
    }
}
