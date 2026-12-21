//! Find games installed through Steam.
//!
//! Used to create instances automatically: the manager knows a game's Steam app id, this crate
//! turns it into the game's install directory.
//!
//! How Steam records installs:
//!
//! 1. `<steam>/steamapps/libraryfolders.vdf` lists every library folder (they may be on other
//!    drives) and the app ids installed in each.
//! 2. `<library>/steamapps/appmanifest_<id>.acf` names the app's `installdir`.
//! 3. The game lives in `<library>/steamapps/common/<installdir>`.

mod locate;
#[cfg(windows)]
pub use locate::app_running;
pub mod vdf;

use std::{
    fs,
    path::{Path, PathBuf},
};

pub use self::locate::{active_steam_id, steam_roots};

/// A game installed in a Steam library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppInstall {
    pub app_id: u32,
    pub name: String,
    /// The game's root directory.
    pub path: PathBuf,
}

/// A Steam client installation.
#[derive(Debug, Clone)]
pub struct Steam {
    root: PathBuf,
    libraries: Vec<PathBuf>,
}

impl Steam {
    /// The Steam of this user, if one is installed.
    pub fn locate() -> Option<Self> {
        steam_roots().into_iter().next().map(Self::from_root)
    }

    /// Read a Steam installation at `root` (the directory holding `steamapps`).
    pub fn from_root(root: PathBuf) -> Self {
        let libraries = read_libraries(&root);
        Self { root, libraries }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Library folders, the Steam root first.
    pub fn libraries(&self) -> &[PathBuf] {
        &self.libraries
    }

    /// Find an installed app by id.
    ///
    /// The manifest is checked in every library instead of trusting the `apps` list of
    /// `libraryfolders.vdf`, which Steam updates lazily after a game is moved.
    pub fn find_app(&self, app_id: u32) -> Option<AppInstall> {
        self.libraries.iter().find_map(|lib| read_manifest(lib, app_id))
    }

    /// The installed app whose folder is `steamapps/common/<install_dir>` in any library
    /// (case ignored): a game moved to another library keeps its folder name.
    pub fn find_install_dir(&self, install_dir: &str) -> Option<AppInstall> {
        self.libraries.iter().find_map(|lib| app_in(&lib.join("steamapps"), install_dir))
    }

    /// Every installed app of every library, sorted by name.
    ///
    /// Not limited to known games: this is what the "add a game" dialog lists, so a game the
    /// manager has never heard of can be set up from the GUI without writing a plugin.
    pub fn installed_apps(&self) -> Vec<AppInstall> {
        let mut apps: Vec<AppInstall> = self
            .libraries
            .iter()
            .filter_map(|lib| fs::read_dir(lib.join("steamapps")).ok().map(|entries| (lib, entries)))
            .flat_map(|(lib, entries)| {
                entries.filter_map(|e| e.ok()).filter_map(move |entry| {
                    let name = entry.file_name().into_string().ok()?;
                    let id = name.strip_prefix("appmanifest_")?.strip_suffix(".acf")?.parse().ok()?;
                    read_manifest(lib, id)
                })
            })
            .collect();
        apps.sort_by_cached_key(|a| a.name.to_lowercase());
        apps.dedup_by_key(|a| a.app_id); // the same app listed in two libraries
        apps
    }
}

/// The Steam app installed at `game_dir` or a folder above it (MO2 instances of Unreal games
/// often point at `<game>/<project>/Binaries/Win64`), found from the manifests of its library
/// (`<library>/steamapps/common/<installdir>`): a game set up from a folder or an MO2 instance
/// gets its app id without Steam being located.
pub fn app_at(game_dir: &Path) -> Option<AppInstall> {
    game_dir.ancestors().find_map(|dir| {
        let common = dir.parent().filter(|c| c.file_name().is_some_and(|n| n.eq_ignore_ascii_case("common")))?;
        let steamapps = common.parent()?;
        app_in(steamapps, dir.file_name()?.to_str()?)
    })
}

/// The app of `steamapps` whose manifest names `install_dir`.
fn app_in(steamapps: &Path, install_dir: &str) -> Option<AppInstall> {
    let library = steamapps.parent()?;
    fs::read_dir(steamapps).ok()?.filter_map(|e| e.ok()).find_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        let id = name.strip_prefix("appmanifest_")?.strip_suffix(".acf")?.parse().ok()?;
        read_manifest(library, id).filter(|app| {
            app.path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case(install_dir))
        })
    })
}

/// Library folders from `libraryfolders.vdf`, always including `root` itself.
fn read_libraries(root: &Path) -> Vec<PathBuf> {
    let mut libraries = vec![root.to_path_buf()];
    let file = root.join("steamapps").join("libraryfolders.vdf");
    let doc = fs::read_to_string(file).ok().and_then(|text| vdf::parse(&text));
    let Some(folders) = doc.as_ref().and_then(|doc| doc.get("libraryfolders")) else { return libraries };

    for (_, folder) in folders.entries() {
        // Old Steam versions stored the path directly as the value, newer ones in a block.
        let path = folder.as_str().or_else(|| folder.get("path").and_then(vdf::Value::as_str));
        if let Some(path) = path.map(PathBuf::from)
            && !libraries.contains(&path)
        {
            libraries.push(path);
        }
    }
    libraries
}

fn read_manifest(library: &Path, app_id: u32) -> Option<AppInstall> {
    let steamapps = library.join("steamapps");
    let text = fs::read_to_string(steamapps.join(format!("appmanifest_{app_id}.acf"))).ok()?;
    let doc = vdf::parse(&text)?;
    let state = doc.get("AppState")?;
    let install_dir = state.get("installdir")?.as_str()?;
    let path = steamapps.join("common").join(install_dir);
    let name = state.get("name").and_then(vdf::Value::as_str).unwrap_or(install_dir).to_owned();
    path.is_dir().then_some(AppInstall { app_id, name, path })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_app_of_a_game_folder() {
        let lib = tempfile::tempdir().unwrap();
        let apps = lib.path().join("steamapps");
        fs::create_dir_all(apps.join("common/Game One")).unwrap();
        fs::create_dir_all(apps.join("common/Other")).unwrap();
        fs::write(apps.join("appmanifest_7.acf"), r#""AppState" { "name" "Other" "installdir" "Other" }"#).unwrap();
        fs::write(apps.join("appmanifest_42.acf"), r#""AppState" { "name" "One" "installdir" "Game One" }"#).unwrap();
        assert_eq!(app_at(&apps.join("common/game one")).map(|a| a.app_id), Some(42));
        // A folder inside the game, as MO2 instances of Unreal games name it.
        assert_eq!(app_at(&apps.join("common/Game One/Game/Binaries/Win64")).map(|a| a.app_id), Some(42));
        assert_eq!(app_at(lib.path()), None);
    }

    #[test]
    fn finds_app_in_second_library() {
        let (root, lib) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let lib_path = lib.path().display().to_string().replace('\\', "\\\\");
        fs::create_dir_all(root.path().join("steamapps")).unwrap();
        fs::write(
            root.path().join("steamapps/libraryfolders.vdf"),
            format!(r#""libraryfolders" {{ "0" {{ "path" "{lib_path}" }} }}"#),
        )
        .unwrap();
        let apps = lib.path().join("steamapps");
        fs::create_dir_all(apps.join("common/Skyrim Special Edition")).unwrap();
        fs::write(
            apps.join("appmanifest_489830.acf"),
            r#""AppState" { "appid" "489830" "name" "Skyrim SE" "installdir" "Skyrim Special Edition" }"#,
        )
        .unwrap();

        let steam = Steam::from_root(root.path().to_path_buf());
        assert_eq!(steam.libraries().len(), 2);
        let app = steam.find_app(489_830).unwrap();
        assert_eq!(app.name, "Skyrim SE");
        assert_eq!(app.path, apps.join("common/Skyrim Special Edition"));
        assert!(steam.find_app(1).is_none());
        assert_eq!(steam.installed_apps(), [app]);
    }
}
