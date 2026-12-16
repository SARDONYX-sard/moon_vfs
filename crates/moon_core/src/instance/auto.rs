//! Instances suggested from installed games with a known definition.
//!
//! Detection only *suggests*: the user picks the games to make instances of. Creating one per
//! installed game unasked filled the list with games the user never mods.

use std::path::PathBuf;

use crate::{AppHome, GameDef, GameRegistry, Instance, InstanceConfig, InstanceMode, error::Result};

/// A supported game without an instance in its default mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameCandidate {
    pub game: GameDef,
    /// The game's directory.
    pub path: PathBuf,
}

/// Backwards-compatible name for a candidate found through Steam.
pub type SteamCandidate = GameCandidate;

/// Only the games from the given Steam library.
///
/// # Errors
/// Fails when the home's instances cannot be listed.
pub fn steam_candidates(home: &AppHome, games: &GameRegistry, steam: &moon_steam::Steam) -> Result<Vec<GameCandidate>> {
    candidates(home, games, Some(steam), Vec::new(), Vec::new())
}

/// Supported installations known to Steam, MO2 or Reloaded-II.
///
/// # Errors
/// Fails when the home's instances cannot be listed.
pub fn supported_candidates(home: &AppHome, games: &GameRegistry) -> Result<Vec<GameCandidate>> {
    let programs = moon_reloaded::LoaderConfig::load()
        .map(|loader| moon_reloaded::app_config::installed_programs(&loader.apps_dir))
        .unwrap_or_default();
    candidates(home, games, moon_steam::Steam::locate().as_ref(), crate::mo2::instances::known_instances(), programs)
}

fn candidates(
    home: &AppHome,
    games: &GameRegistry,
    steam: Option<&moon_steam::Steam>,
    mo2: Vec<crate::mo2::instances::FoundInstance>,
    programs: Vec<PathBuf>,
) -> Result<Vec<GameCandidate>> {
    let mut seen: rustc_hash::FxHashSet<_> = home
        .instance_names()?
        .iter()
        .filter_map(|name| Instance::open(home, games, name).ok().map(|i| (i.mode(), i.game.id)))
        .collect();
    let mut found = Vec::new();
    let mut add = |game: &GameDef, path: PathBuf| {
        if path.is_dir() && seen.insert((InstanceMode::for_game(game), game.id.clone())) {
            found.push(GameCandidate { game: game.clone(), path });
        }
    };
    if let Some(steam) = steam {
        for (game, app) in games.detect_steam(steam) {
            add(game, app.path);
        }
    }
    for instance in mo2 {
        if let (Some(game), Some(path)) = (games.by_mo2_name(&instance.game), instance.game_dir) {
            add(game, path);
        }
    }
    for program in programs {
        let (Some(dir), Some(binary)) = (program.parent(), program.file_name().and_then(|n| n.to_str())) else {
            continue;
        };
        for game in games.all().iter().filter(|g| g.reloaded) {
            if game.executables.iter().any(|exe| exe.binary.eq_ignore_ascii_case(binary)) {
                add(game, dir.to_owned());
            }
        }
    }
    found.sort_by_cached_key(|c| c.game.name.to_lowercase());
    Ok(found)
}

impl GameCandidate {
    /// Make the instance, named after the game, with the game's programs.
    ///
    /// # Errors
    /// Fails when the instance cannot be created.
    pub fn create(&self, home: &AppHome, games: &GameRegistry) -> Result<Instance> {
        let name = unique_name(home, &sanitize(&self.game.name));
        let mut config = InstanceConfig::new(&self.game.id, self.path.clone());
        config.executables = self
            .game
            .executables
            .iter()
            .map(|e| crate::instance::Executable {
                title: e.title.clone(),
                binary: format!("{}/{}", crate::instance::config::GAME_DIR, e.binary),
                ..Default::default()
            })
            .collect();
        Instance::create(home, games, &name, config)
    }
}

/// A directory-safe instance name (game names contain `'` or `:`).
fn sanitize(name: &str) -> String {
    name.chars().map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') { c } else { '_' }).collect()
}

fn unique_name(home: &AppHome, base: &str) -> String {
    (1..)
        .map(|n| if n == 1 { base.to_owned() } else { format!("{base} {n}") })
        .find(|name| {
            !home.instance_dir(name).exists() && !home.store().contains(crate::home::ns::INSTANCE, name).unwrap_or(true)
        })
        .unwrap_or_else(|| base.to_owned())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use crate::{AppHome, GameRegistry};

    #[test]
    fn supported_games_without_steam_ignore_unknown_and_duplicate_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join("home")).unwrap();
        let games = GameRegistry::default();
        let apps = tmp.path().join("Apps");
        let app = apps.join("persona");
        fs::create_dir_all(&app).unwrap();
        fs::write(app.join("AppConfig.json"), r#"{"AppLocation":"../../p5r.exe"}"#).unwrap();
        fs::write(tmp.path().join("p5r.exe"), []).unwrap();
        // An existing MO2 instance must not hide the dedicated Reloaded-II mode.
        let mut plain = crate::InstanceConfig::new("persona5royal", tmp.path());
        plain.mode = Some(crate::InstanceMode::Mo2);
        crate::Instance::create(&home, &games, "MO2", plain).unwrap();
        let programs = moon_reloaded::app_config::installed_programs(&apps);
        let mo2 = |name: &str| crate::mo2::instances::FoundInstance {
            name: name.into(),
            game: name.into(),
            base: tmp.path().into(),
            dir: tmp.path().into(),
            game_dir: Some(tmp.path().into()),
        };
        let found =
            super::candidates(&home, &games, None, vec![mo2("Fallout 4"), mo2("Unknown"), mo2("Fallout 4")], programs)
                .unwrap();
        assert_eq!(found.iter().map(|c| c.game.id.as_str()).collect::<Vec<_>>(), ["fallout4", "persona5royal"]);
        assert_eq!(found[1].create(&home, &games).unwrap().mode(), crate::InstanceMode::ReloadedII);
    }

    #[test]
    fn detection_suggests_and_creates_only_when_asked() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
        let games = GameRegistry::default();
        let steam_root = tmp.path().join("steam");
        let apps = steam_root.join("steamapps");
        fs::create_dir_all(apps.join("common/Fallout 4")).unwrap();
        fs::write(apps.join("appmanifest_377160.acf"), r#""AppState" { "name" "Fallout 4" "installdir" "Fallout 4" }"#)
            .unwrap();
        let steam = moon_steam::Steam::from_root(steam_root);

        let found = super::steam_candidates(&home, &games, &steam).unwrap();
        assert_eq!(found.len(), 1);
        assert!(home.instance_names().unwrap().is_empty(), "nothing is created by detection");
        let created = found[0].create(&home, &games).unwrap();
        assert_eq!(created.name(), "Fallout 4");
        assert!(created.config.executables[0].binary.starts_with("%GAME_DIR%"));
        assert!(super::steam_candidates(&home, &games, &steam).unwrap().is_empty());
    }
}
