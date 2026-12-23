// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Mod Organizer 2 (https://github.com/ModOrganizer2/modorganizer):
// - src/settings.cpp, src/instancemanager.cpp (ModOrganizer.ini keys and directory defaults)

//! Interoperability with Mod Organizer 2.
//!
//! Strategy: share the mods, convert the small state. Instances use MO2's directory layout
//! for mods and overwrite, so
//!
//! * **import** creates an instance whose directories point at the MO2 instance's (no mod is
//!   copied; both managers keep working on the same mods) and copies each profile's
//!   `modlist.txt` into the store, and
//! * **export** writes a `ModOrganizer.ini` that points MO2 at this instance's directories and
//!   a `modlist.txt` for each profile.

pub mod game_plugins;
pub mod ini;
pub mod instances;
pub mod modlist_txt;
mod profile_files;

use std::path::{Path, PathBuf};

use self::ini::Ini;
use crate::{
    AppHome, GameRegistry, Instance, InstanceConfig,
    error::{Error, IoAt as _, Result},
    instance::{Executable, ProfileSettings},
};

/// MO2's instance file.
pub const INI_FILE: &str = "ModOrganizer.ini";
/// MO2's mod list of a profile.
pub const MODLIST_FILE: &str = "modlist.txt";
/// MO2's plugin files of a profile (the same formats as the game's).
const PLUGINS_FILE: &str = "plugins.txt";
const LOADORDER_FILE: &str = "loadorder.txt";
const EXE_SECTION: &str = "customExecutables";

/// Create an instance that uses the MO2 instance in `mo2_dir` (the directory holding
/// `ModOrganizer.ini`) in place.
///
/// # Errors
/// Fails when the INI cannot be read, names an unknown game, or the instance name is taken.
pub fn import(home: &AppHome, games: &GameRegistry, mo2_dir: &Path, name: &str) -> Result<Instance> {
    let config = read_config(games, mo2_dir)?;
    import_config(home, games, name, config)
}

/// The instance configuration an MO2 instance describes: game, paths, executables.
/// Nothing is written: the GUI shows it for review before [`import_config`].
///
/// # Errors
/// Fails when the INI cannot be read or names an unknown game.
pub fn read_config(games: &GameRegistry, mo2_dir: &Path) -> Result<InstanceConfig> {
    let (game_name, mut config) = read_raw(mo2_dir)?;
    config.game = games.by_mo2_name(&game_name).ok_or(Error::UnknownGame(game_name))?.id.clone();
    Ok(config)
}

/// MO2's game name and the configuration, with `game` left empty: for games this manager
/// does not know yet (MO2 plugins installed by the user), so a front end can define the game
/// first.
///
/// # Errors
/// Fails when the INI cannot be read or has no game.
pub fn read_raw(mo2_dir: &Path) -> Result<(String, InstanceConfig)> {
    let ini_path = mo2_dir.join(INI_FILE);
    let ini = Ini::parse(&std::fs::read_to_string(&ini_path).at(&ini_path)?);
    let general = |key: &str| ini.get("General", key).filter(|v| !v.is_empty());
    let settings = |key: &str| ini.get("Settings", key).filter(|v| !v.is_empty());

    let game_name =
        general("gameName").ok_or_else(|| Error::Invalid(format!("{}: no gameName", ini_path.display())))?;
    let game_dir = general("gamePath").ok_or_else(|| Error::Invalid(format!("{}: no gamePath", ini_path.display())))?;

    let mut config = InstanceConfig::new("", game_dir);
    config.mode = Some(crate::InstanceMode::Mo2);
    // MO2's default base directory is the instance directory itself.
    config.base_dir = Some(settings("base_directory").map_or_else(|| mo2_dir.to_path_buf(), PathBuf::from));
    let dir = |key: &str, slot: &mut String| {
        if let Some(value) = settings(key) {
            *slot = value;
        }
    };
    dir("mod_directory", &mut config.mods_dir);
    dir("profiles_directory", &mut config.profiles_dir);
    dir("overwrite_directory", &mut config.overwrite_dir);
    dir("download_directory", &mut config.downloads_dir);
    if let Some(profile) = general("selected_profile") {
        config.selected_profile = profile;
    }
    config.executables = read_executables(&ini);
    Ok((game_name, config))
}

/// Create an instance from a configuration read by [`read_config`] (possibly edited).
/// [`Instance::create`] copies the MO2 profiles found in its profiles directory.
///
/// # Errors
/// Fails when the name is taken or a profile cannot be stored.
pub fn import_config(home: &AppHome, games: &GameRegistry, name: &str, config: InstanceConfig) -> Result<Instance> {
    Instance::create(home, games, name, config)
}

/// Copy every `<profiles dir>/<name>/modlist.txt` into the store; returns the profile names.
///
/// Called for every new instance, not only MO2 imports: a profiles directory picked by hand
/// in the paths step is often an MO2 one, and its order, separators and checks must survive.
///
/// A missing profiles directory, and subdirectories without `modlist.txt`, hold no profile;
/// any other read failure is an error naming the path, not a profile silently left out.
pub(crate) fn import_profiles(instance: &Instance) -> Result<Vec<String>> {
    let dir = instance.profiles_dir();
    let mut names = Vec::new();
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(names),
        Err(e) => return Err(e).at(&dir),
    };
    for entry in entries {
        let entry = entry.at(&dir)?;
        if !entry.path().is_dir() {
            continue;
        }
        let file = entry.path().join(MODLIST_FILE);
        let text = match std::fs::read_to_string(&file) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue, // not a profile
            Err(e) => return Err(e).at(&file),
        };
        let name = entry
            .file_name()
            .into_string()
            .map_err(|n| Error::Invalid(format!("{}: profile name is not valid Unicode", dir.join(n).display())))?;
        instance.create_profile(&name, modlist_txt::parse(&text))?;
        // The plugin order of the profile, when the game has plugins.
        if let Ok(plugins) = std::fs::read_to_string(entry.path().join(PLUGINS_FILE)) {
            let loadorder = std::fs::read_to_string(entry.path().join(LOADORDER_FILE)).ok();
            let stored = crate::plugins::txt::parse(&plugins, loadorder.as_deref());
            instance.store().put(&format!("{}/{}", crate::home::ns::PLUGINS, instance.name()), &name, &stored)?;
        }
        // Settings, locked plugins, archive order and MO2's backups of the lists.
        // Not read from MO2 (the order another profile gives, the forced libraries): a re-import
        // keeps them.
        let before = instance.profile_settings(&name)?;
        let settings = ProfileSettings {
            sync_order: before.sync_order,
            order_from: before.order_from,
            forced_libraries: before.forced_libraries,
            ..profile_files::settings(&entry.path())
        };
        instance.save_profile_settings(&name, &settings)?;
        profile_files::import_backups(instance, &name, &entry.path())?;
        names.push(name);
    }
    Ok(names)
}

/// Write (or update) `<dest>/ModOrganizer.ini` so MO2 opens this instance's data.
///
/// Absolute paths are written: the MO2 instance directory is usually not this instance's
/// base directory, so `%BASE_DIR%` would point at the wrong place.
///
/// # Errors
/// Fails when the INI cannot be read or written.
pub fn export(instance: &Instance, dest: &Path) -> Result<PathBuf> {
    let path = dest.join(INI_FILE);
    let mut ini = match std::fs::read_to_string(&path) {
        Ok(text) => Ini::parse(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ini::default(),
        Err(e) => return Err(e).at(path),
    };
    let slash = |p: PathBuf| p.to_string_lossy().replace('\\', "/");
    let game_name = instance.game.mo2_names.first().unwrap_or(&instance.game.name);

    ini.set("General", "gameName", game_name);
    ini.set("General", "gamePath", &slash(instance.config.game_dir.clone()));
    ini.set("General", "selected_profile", &instance.config.selected_profile);
    ini.set("Settings", "base_directory", &slash(instance.config.base(instance.dir())));
    ini.set("Settings", "mod_directory", &slash(instance.mods_dir()));
    ini.set("Settings", "profiles_directory", &slash(instance.profiles_dir()));
    ini.set("Settings", "overwrite_directory", &slash(instance.overwrite_dir()));
    ini.set("Settings", "download_directory", &slash(instance.downloads_dir()));
    write_executables(&mut ini, instance);

    for name in instance.profile_names()? {
        let profile = instance.load_profile(&name)?;
        std::fs::create_dir_all(&profile.dir).at(&profile.dir)?;
        write_atomic(&profile.dir.join(MODLIST_FILE), &modlist_txt::write(&profile.mods))?;
        if instance.game.plugins.is_some() {
            // The plugin order needs the mods scanned: open a session for it.
            let session = crate::Session::open(instance.clone(), &name)?;
            for (file, text) in session.plugin_txt_files() {
                write_atomic(&profile.dir.join(file), &text)?;
            }
            let locks = instance.profile_settings(&name)?.locked_plugins;
            let path = profile.dir.join("lockedorder.txt");
            if !locks.is_empty() || path.exists() {
                let text: String = locks.iter().map(|(name, index)| format!("{name}|{index}\r\n")).collect();
                write_atomic(&path, &text)?;
            }
        }
    }
    std::fs::create_dir_all(dest).at(dest)?;
    std::fs::write(&path, ini.to_string()).at(&path)?;
    Ok(path)
}

/// Write through a temporary file and a rename, so MO2 never reads half a file.
fn write_atomic(path: &Path, text: &str) -> Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text).at(&tmp)?;
    std::fs::rename(&tmp, path).at(path)
}

fn read_executables(ini: &Ini) -> Vec<Executable> {
    let count: usize = ini.get(EXE_SECTION, "size").and_then(|s| s.parse().ok()).unwrap_or(0);
    (1..=count)
        .filter_map(|i| {
            let get = |key: &str| ini.get(EXE_SECTION, &format!("{i}\\{key}")).unwrap_or_default();
            let binary = get("binary");
            (!binary.is_empty()).then(|| Executable {
                title: get("title"),
                binary,
                arguments: get("arguments"),
                working_dir: get("workingDirectory"),
                steam_app_id: get("steamAppID"),
                toolbar: get("toolbar") == "true",
                hidden: get("hide") == "true",
                ..Executable::default()
            })
        })
        .collect()
}

fn write_executables(ini: &mut Ini, instance: &Instance) {
    ini.remove_section(EXE_SECTION);
    // MO2 expects absolute paths; expand our templates.
    let expand =
        |t: &str| if t.is_empty() { String::new() } else { instance.expand(t).to_string_lossy().replace('\\', "/") };
    for (i, exe) in instance.config.executables.iter().enumerate() {
        let i = i.saturating_add(1);
        ini.set(EXE_SECTION, &format!("{i}\\title"), &exe.title);
        ini.set(EXE_SECTION, &format!("{i}\\binary"), &expand(&exe.binary));
        ini.set(EXE_SECTION, &format!("{i}\\arguments"), &exe.arguments);
        ini.set(EXE_SECTION, &format!("{i}\\workingDirectory"), &expand(&exe.working_dir));
        ini.set(EXE_SECTION, &format!("{i}\\steamAppID"), &exe.steam_app_id);
        ini.set(EXE_SECTION, &format!("{i}\\toolbar"), if exe.toolbar { "true" } else { "false" });
        ini.set(EXE_SECTION, &format!("{i}\\hide"), if exe.hidden { "true" } else { "false" });
    }
    ini.set(EXE_SECTION, "size", &instance.config.executables.len().to_string());
}

#[cfg(test)]
mod tests {
    use std::fs;

    use crate::{AppHome, GameRegistry, Instance, InstanceConfig, ModKind, mo2};

    fn setup() -> (tempfile::TempDir, AppHome, GameRegistry) {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
        (tmp, home, GameRegistry::default())
    }

    fn add_mod(instance: &Instance, name: &str, files: &[&str]) {
        for file in files {
            let path = instance.mods_dir().join(name).join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, name).unwrap();
        }
    }

    #[test]
    fn mo2_export_then_import_shares_the_data() {
        let (tmp, home, games) = setup();
        let instance =
            Instance::create(&home, &games, "Src", InstanceConfig::new("fallout4", tmp.path().join("fo4"))).unwrap();
        add_mod(&instance, "Mod_separator", &[]);
        fs::create_dir_all(instance.mods_dir().join("Mod_separator")).unwrap();
        instance.create_profile("Default", crate::ModList::new()).unwrap();

        let mo2_dir = tmp.path().join("mo2");
        mo2::export(&instance, &mo2_dir).unwrap();
        let imported = mo2::import(&home, &games, &mo2_dir, "Imported").unwrap();

        assert_eq!(imported.game.id, "fallout4");
        assert_eq!(imported.mods_dir(), instance.mods_dir());
        let profile = imported.load_profile("Default").unwrap();
        assert_eq!(profile.mods.entries()[0].kind, ModKind::Separator);
    }

    #[test]
    fn a_new_instance_keeps_the_mo2_profiles_of_its_directory() {
        let (tmp, home, games) = setup();
        let mut config = InstanceConfig::new("fallout4", tmp.path().join("fo4"));
        config.base_dir = Some(tmp.path().join("mo2data"));
        let profile = tmp.path().join("mo2data/profiles/Main");
        fs::create_dir_all(&profile).unwrap();
        fs::write(profile.join(mo2::MODLIST_FILE), "# x\n+High\n-Group_separator\n-Low\n").unwrap();
        for dir in ["High", "Group_separator", "Low"] {
            fs::create_dir_all(tmp.path().join("mo2data/mods").join(dir)).unwrap();
        }

        let instance = Instance::create(&home, &games, "I", config).unwrap();

        assert_eq!(instance.config.selected_profile, "Main");
        let mods = instance.load_profile("Main").unwrap().mods;
        let rows: Vec<_> = mods.entries().iter().map(|e| (e.name.as_str(), e.enabled, e.kind)).collect();
        assert_eq!(
            rows,
            [("Low", false, ModKind::Regular), ("Group", false, ModKind::Separator), ("High", true, ModKind::Regular)]
        );
        assert_eq!(instance.profile_names().unwrap(), ["Main"]);
    }

    #[test]
    fn mo2_profiles_chosen_after_creation_are_adopted() {
        let (tmp, home, games) = setup();
        let mut instance =
            Instance::create(&home, &games, "I", InstanceConfig::new("skyrimse", tmp.path().join("sse"))).unwrap();
        assert_eq!(instance.profile_names().unwrap(), ["Default"]);
        let mo2 = tmp.path().join("mo2data");
        for name in ["Survival", "Vanilla"] {
            fs::create_dir_all(mo2.join("profiles").join(name)).unwrap();
            fs::write(mo2.join("profiles").join(name).join(mo2::MODLIST_FILE), "+A\n").unwrap();
        }
        fs::write(mo2.join("profiles/notes.txt"), "not a profile").unwrap();
        fs::create_dir_all(mo2.join("profiles/empty")).unwrap();

        // The paths step: the base directory now points at the MO2 data.
        instance.config.base_dir = Some(mo2);
        let found = instance.adopt_mo2_profiles().unwrap();

        assert_eq!(found.len(), 2);
        assert_eq!(instance.config.selected_profile, "Survival");
        assert_eq!(instance.profile_names().unwrap(), ["Default", "Survival", "Vanilla"]);
    }

    #[test]
    fn an_unreadable_modlist_is_an_error_not_a_missing_profile() {
        let (tmp, home, games) = setup();
        let mut config = InstanceConfig::new("skyrimse", tmp.path().join("sse"));
        config.base_dir = Some(tmp.path().join("mo2data"));
        // A directory where modlist.txt should be: it exists but cannot be read as text.
        fs::create_dir_all(tmp.path().join("mo2data/profiles/Main").join(mo2::MODLIST_FILE)).unwrap();

        let err = Instance::create(&home, &games, "I", config).unwrap_err().to_string();
        assert!(err.contains(mo2::MODLIST_FILE), "{err}");
    }
}
