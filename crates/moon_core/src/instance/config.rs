//! `instance.toml`: where an instance keeps its data.
//!
//! Paths are templates so the heavy directories can live anywhere (another drive, a NAS) while
//! the instance file stays in the portable home. The placeholders are MO2's, so values copied
//! from a `ModOrganizer.ini` work unchanged:
//!
//! * `%BASE_DIR%`: `base_dir`, or the instance directory when unset;
//! * `%GAME_DIR%`: the game's root directory.
//!
//! A placeholder is one only at the start of a path: further on it is a folder's name, as
//! `%GAME_DIR%` is in a mod (its files for the game folder, see `session::root`).
//!
//! A relative path is relative to `%BASE_DIR%`.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

pub const BASE_DIR: &str = "%BASE_DIR%";
pub const GAME_DIR: &str = "%GAME_DIR%";

/// Which VFS backend launches a program.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackendChoice {
    /// usvfs on Windows when its DLL is present, links otherwise.
    #[default]
    Auto,
    Usvfs,
    Link,
    Steam,
}

/// A program started through the VFS.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Executable {
    pub title: String,
    /// Path template of the program.
    pub binary: String,
    #[serde(default)]
    pub arguments: String,
    /// Path template; empty = the program's directory.
    #[serde(default)]
    pub working_dir: String,
    /// Overrides the Steam app id (`SteamAppId` environment variable); empty = unset.
    /// Needed by tools that start the game through Steam's API, as in MO2.
    #[serde(default)]
    pub steam_app_id: String,
    /// Inherit the global backend unless explicitly overridden, including with Auto.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<BackendChoice>,
    /// Mod that receives files the program creates; empty = the overwrite directory
    /// (MO2's "Create files in mod instead of overwrite").
    #[serde(default)]
    pub output_mod: String,
    /// Files of other mods that the program changes are changed as copies in `output_mod`
    /// (see [`moon_overlay::MountPlan::keep_mods`]). Without an output mod it does nothing.
    #[serde(default)]
    pub keep_mods: bool,
    /// Also shown as a button on the tool bar.
    #[serde(default)]
    pub toolbar: bool,
    /// Alignment above the run pane when pinned.
    #[serde(default)]
    pub toolbar_side: ToolbarSide,
    /// Left out of the run list (kept for MO2 round trips).
    #[serde(default)]
    pub hidden: bool,
    /// Minimize the manager after this program starts, until the run ends.
    #[serde(default)]
    pub minimize_while_running: bool,
    /// Logical CPUs the program may use (bit `n` = CPU `n`); `None` = all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_affinity: Option<u64>,
    /// Process priority; `None` = what Windows gives (normal).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<ProcessPriority>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolbarSide {
    Left,
    #[default]
    Right,
}

/// A program's process priority. No "realtime": it can starve input and the OS itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessPriority {
    Idle,
    BelowNormal,
    Normal,
    AboveNormal,
    High,
}

/// A context-menu command or a user-defined submenu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ModMenuItem {
    Command(String),
    Submenu { title: String, items: Vec<Self> },
    QuickActions { quick_actions: Vec<Self> },
}

impl ModMenuItem {
    pub fn command(key: impl Into<String>) -> Self {
        Self::Command(key.into())
    }

    pub fn submenu(title: impl Into<String>) -> Self {
        Self::Submenu { title: title.into(), items: Vec::new() }
    }
}

impl ProcessPriority {
    pub const ALL: [Self; 5] = [Self::Idle, Self::BelowNormal, Self::Normal, Self::AboveNormal, Self::High];
}

/// Mod layout and loader selected for a particular instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstanceMode {
    Mo2,
    #[serde(rename = "reloaded_ii")]
    ReloadedII,
    Flagrum,
    Parless,
}

impl InstanceMode {
    pub const fn for_game(game: &crate::GameDef) -> Self {
        if game.reloaded {
            Self::ReloadedII
        } else if game.flagrum {
            Self::Flagrum
        } else if game.parless {
            Self::Parless
        } else {
            Self::Mo2
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Mo2 => "MO2",
            Self::ReloadedII => "Reloaded-II",
            Self::Flagrum => "Flagrum",
            Self::Parless => "Parless",
        }
    }

    pub(super) fn apply(self, game: &mut crate::GameDef) {
        game.reloaded = self == Self::ReloadedII;
        game.flagrum = self == Self::Flagrum;
        game.parless = self == Self::Parless;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceConfig {
    /// Game id (see `GameRegistry`).
    pub game: String,
    /// Unset until creation or the first open of a legacy instance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<InstanceMode>,
    pub game_dir: PathBuf,
    /// Overrides the game's data directory (relative to `game_dir`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_dir: Option<String>,
    /// The folder of the game's mod loader (Reloaded-II's or Flagrum's), used instead of the
    /// one found on this machine: its mods are imported from there and its loader DLLs used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loader_dir: Option<PathBuf>,
    /// Root of the instance's data; defaults to the instance directory in the home.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_dir: Option<PathBuf>,
    #[serde(default = "defaults::mods")]
    pub mods_dir: String,
    #[serde(default = "defaults::profiles")]
    pub profiles_dir: String,
    #[serde(default = "defaults::overwrite")]
    pub overwrite_dir: String,
    #[serde(default = "defaults::downloads")]
    pub downloads_dir: String,
    #[serde(default = "defaults::profile")]
    pub selected_profile: String,
    #[serde(default)]
    pub executables: Vec<Executable>,
    /// Last program selected in the run pane.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_program: Option<String>,
    /// Lua plugin IDs omitted from the default Actions submenu.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    hidden_mod_actions: BTreeSet<String>,
    /// New instances use the compact default; old records retain the classic layout.
    #[serde(default)]
    pub compact_mod_menu: bool,
    /// Custom layouts keyed by menu. A missing entry uses the default layout.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) mod_menu_layouts: BTreeMap<String, Vec<ModMenuItem>>,
}

mod defaults {
    pub(super) fn mods() -> String {
        "%BASE_DIR%/mods".into()
    }
    pub(super) fn profiles() -> String {
        "%BASE_DIR%/profiles".into()
    }
    pub(super) fn overwrite() -> String {
        "%BASE_DIR%/overwrite".into()
    }
    pub(super) fn downloads() -> String {
        "%BASE_DIR%/downloads".into()
    }
    pub(super) fn profile() -> String {
        "Default".into()
    }
}

impl InstanceConfig {
    /// A config with every directory at its default place.
    pub fn new(game: impl Into<String>, game_dir: impl Into<PathBuf>) -> Self {
        Self {
            game: game.into(),
            mode: None,
            game_dir: game_dir.into(),
            data_dir: None,
            base_dir: None,
            mods_dir: defaults::mods(),
            profiles_dir: defaults::profiles(),
            overwrite_dir: defaults::overwrite(),
            downloads_dir: defaults::downloads(),
            selected_profile: defaults::profile(),
            executables: Vec::new(),
            selected_program: None,
            hidden_mod_actions: BTreeSet::new(),
            loader_dir: None,
            compact_mod_menu: true,
            mod_menu_layouts: BTreeMap::new(),
        }
    }

    /// Resolve the saved selection, falling back to the first visible program.
    pub fn selected_program_index(&self) -> usize {
        self.selected_program
            .as_ref()
            .and_then(|title| self.executables.iter().position(|exe| !exe.hidden && &exe.title == title))
            .or_else(|| self.executables.iter().position(|exe| !exe.hidden))
            .unwrap_or(0)
    }

    /// Whether a plugin action is included in the default Actions submenu.
    pub fn mod_action_visible(&self, plugin: &str) -> bool {
        !self.hidden_mod_actions.contains(plugin)
    }

    /// The saved item order, or the default layout when `None`.
    pub fn mod_menu_layout(&self, menu: &str) -> Option<&[ModMenuItem]> {
        self.mod_menu_layouts.get(menu).map(Vec::as_slice)
    }

    /// The base directory, given the instance's own directory.
    pub fn base(&self, instance_dir: &Path) -> PathBuf {
        self.base_dir.clone().unwrap_or_else(|| instance_dir.to_path_buf())
    }

    /// Expand a path template (see the module docs).
    pub fn expand(&self, template: &str, instance_dir: &Path) -> PathBuf {
        let base = self.base(instance_dir);
        let path = if let Some(rest) = template.strip_prefix(BASE_DIR) {
            PathBuf::from(format!("{}{rest}", base.to_string_lossy()))
        } else if let Some(rest) = template.strip_prefix(GAME_DIR) {
            PathBuf::from(format!("{}{rest}", self.game_dir.to_string_lossy()))
        } else {
            PathBuf::from(template)
        };
        if path.is_absolute() { path } else { base.join(path) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inherited_backend_is_distinct_from_explicit_auto() {
        let mut exe: Executable = toml::from_str("title = 'Tool'\nbinary = 'tool.exe'").unwrap();
        assert_eq!(exe.backend, None);
        assert!(!toml::to_string(&exe).unwrap().contains("backend"));
        exe.backend = Some(BackendChoice::Auto);
        assert_eq!(toml::from_str::<Executable>(&toml::to_string(&exe).unwrap()).unwrap(), exe);
    }

    #[test]
    fn minimizing_is_opt_in_per_program() {
        let mut exe: Executable = toml::from_str(
            "title = 'Tool'
binary = 'tool.exe'",
        )
        .unwrap();
        assert!(!exe.minimize_while_running);
        exe.minimize_while_running = true;
        assert_eq!(toml::from_str::<Executable>(&toml::to_string(&exe).unwrap()).unwrap(), exe);
    }

    #[test]
    fn existing_pins_default_to_right_and_left_pins_round_trip() {
        let mut exe: Executable = toml::from_str(
            "title = 'Tool'
binary = 'tool.exe'
toolbar = true",
        )
        .unwrap();
        assert_eq!(exe.toolbar_side, ToolbarSide::Right);
        exe.toolbar_side = ToolbarSide::Left;
        assert_eq!(toml::from_str::<Executable>(&toml::to_string(&exe).unwrap()).unwrap(), exe);
    }

    #[test]
    fn expands_placeholders_and_relative_paths() {
        let mut cfg = InstanceConfig::new("skyrimse", "/games/skyrim");
        let dir = Path::new("/home/i");
        assert_eq!(cfg.expand(&cfg.mods_dir, dir), Path::new("/home/i/mods"));

        cfg.base_dir = Some("/mnt/e/modding".into());
        assert_eq!(cfg.expand("%BASE_DIR%/mods", dir), Path::new("/mnt/e/modding/mods"));
        assert_eq!(cfg.expand("dl", dir), Path::new("/mnt/e/modding/dl"));
        assert_eq!(cfg.expand("%GAME_DIR%/skse.exe", dir), Path::new("/games/skyrim/skse.exe"));
        // Further on, a placeholder is a folder's name: a mod's files for the game folder.
        assert_eq!(
            cfg.expand("/mnt/e/modding/mods/SKSE/%GAME_DIR%/skse.exe", dir),
            Path::new("/mnt/e/modding/mods/SKSE/%GAME_DIR%/skse.exe")
        );
    }
}
