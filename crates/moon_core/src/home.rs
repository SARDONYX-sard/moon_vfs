//! The manager's own directory.
//!
//! Portable by design: everything the manager itself owns (instance definitions, themes, user
//! game definitions, GUI settings) lives in `.moon_vfs` next to the executable, so the manager can
//! be carried on a USB drive or kept per game without touching the user profile or registry.
//! The heavy data (mods, downloads, profiles) is *not* stored here: each instance points at its
//! own directories, which may be on other drives (as MO2 does with `base_directory`).
//!
//! ```text
//! <exe dir>/.moon_vfs/
//!   moon_vfs.db         everything the manager writes itself (see below)
//!   games.toml          hand-written game definitions to share (optional, see `game`)
//!   themes/*.toml       hand-written GUI themes (optional)
//!   cache/              what can be made again (program icons); may be deleted
//!   instances/<name>/   default base directory of an instance (mods, overwrite, ...)
//! ```
//!
//! State nobody edits by hand (instance configs, profiles, games made in the GUI, front-end
//! settings) is kept in one SQLite store ([`moon_store`]) instead of a file per item: one open
//! at startup, and each edit updates a single row atomically instead of rewriting a file.

use std::path::{Path, PathBuf};

use moon_store::Store;

use crate::error::{IoAt as _, Result};

/// Name of the manager directory next to the executable.
pub const HOME_DIR_NAME: &str = ".moon_vfs";

/// The store file inside the home.
pub const STORE_FILE: &str = "moon_vfs.db";

/// Namespaces of the store.
pub mod ns {
    /// Instance name -> `InstanceConfig`.
    pub const INSTANCE: &str = "instance";
    /// Game id -> `GameDef` made in a front end.
    pub const GAME: &str = "game";
    /// `plugins/<instance>`: profile name -> plugin load order.
    pub const PLUGINS: &str = "plugins";
    /// Front-end name (`gui`, ...) -> its settings.
    pub const SETTINGS: &str = "settings";
    /// `backup/<instance>/<profile>/<kind>`: backups of mod lists and load orders.
    pub const BACKUP: &str = "backup";
    /// Game id -> where loose files go by extension (`install::layout::PlaceRule`s).
    pub const PLACE_RULES: &str = "place_rules";

    /// Profile name -> mod list, one namespace per instance.
    pub fn profiles(instance: &str) -> String {
        format!("profile/{instance}")
    }
}

/// Environment variable that overrides the home directory (tests, several setups side by side).
pub const HOME_ENV: &str = "MOON_VFS_HOME";

/// The home directory and its open store. Cheap to clone (the store is shared).
#[derive(Debug, Clone)]
pub struct AppHome {
    root: PathBuf,
    store: Store,
}

impl AppHome {
    /// `$MOON_VFS_HOME`, or `<exe dir>/.moon_vfs`.
    ///
    /// # Errors
    /// Fails when the executable's path cannot be determined and no override is set.
    pub fn portable() -> Result<Self> {
        if let Some(root) = std::env::var_os(HOME_ENV) {
            return Self::open(root);
        }
        let exe = std::env::current_exe().at("<current exe>")?;
        let dir = exe.parent().unwrap_or(Path::new("."));
        Self::open(dir.join(HOME_DIR_NAME))
    }

    /// Open (or create) the home at an explicit directory.
    ///
    /// # Errors
    /// Fails when the directory or its store cannot be created.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        let store = Store::open(&root.join(STORE_FILE))?;
        Ok(Self { root, store })
    }

    /// The store of everything the manager writes itself.
    pub const fn store(&self) -> &Store {
        &self.store
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn instances_dir(&self) -> PathBuf {
        self.root.join("instances")
    }

    pub fn instance_dir(&self, name: &str) -> PathBuf {
        self.instances_dir().join(name)
    }

    /// Hand-written game definitions (optional).
    pub fn games_file(&self) -> PathBuf {
        self.root.join("games.toml")
    }

    /// Lua plugins, one folder each.
    pub fn plugins_dir(&self) -> PathBuf {
        self.root.join("plugins")
    }

    pub fn themes_dir(&self) -> PathBuf {
        self.root.join("themes")
    }

    /// User icons (`<name>.svg` or `.png`) replacing the built-in ones of the same name.
    pub fn icons_dir(&self) -> PathBuf {
        self.root.join("icons")
    }

    /// What only saves time and can be made again.
    pub fn cache_dir(&self) -> PathBuf {
        self.root.join("cache")
    }

    /// Names of the instances, sorted case-insensitively.
    ///
    /// # Errors
    /// Fails on a store error.
    pub fn instance_names(&self) -> Result<Vec<String>> {
        let mut names = self.store.keys(ns::INSTANCE)?;
        // Cached key: one lowercase copy per name, not one per comparison.
        names.sort_by_cached_key(|n| n.to_lowercase());
        Ok(names)
    }
}
