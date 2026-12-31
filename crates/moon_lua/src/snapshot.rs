//! What a plugin call sees of the open instance, copied for the call: plain data the GUI
//! builds, so the plugin thread never touches the session (and the GUI never waits for Lua
//! to read it).

/// The game of the open instance.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Game {
    pub id: String,
    pub name: String,
    pub dir: String,
    pub data_dir: String,
    pub documents_dir: String,
    pub saves_dir: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Instance {
    pub name: String,
    pub dir: String,
    pub mods_dir: String,
    pub downloads_dir: String,
    pub overwrite_dir: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub dir: String,
    pub local_inis: bool,
    pub local_saves: bool,
}

/// A mod of the open profile.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mod {
    pub name: String,
    pub enabled: bool,
    /// 0 is the lowest; a higher one wins a file conflict.
    pub priority: usize,
    pub version: String,
    pub nexus_id: Option<u64>,
    /// `regular`, `separator` or `foreign`.
    pub kind: &'static str,
}

/// Everything a call sees.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub game: Game,
    pub instance: Instance,
    pub profile: Profile,
    pub mods: Vec<Mod>,
    /// What `ctx.game.glob` lists instead of the data folder on disk (paths with `/`): set
    /// by plugin tests, `None` in the app.
    pub game_files: Option<Vec<String>>,
    /// What `ctx.mods.file_version` answers instead of reading files: set by plugin tests.
    pub file_versions: Option<std::collections::BTreeMap<String, String>>,
    /// The UI language (`ja`, `en`): what `ctx.tr` and `@key` labels of dialogs use.
    pub lang: String,
}

/// A program about to start (the `before_run` and `after_run` events). `before_run` may
/// change all but the program.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Run {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// Empty: the program's folder.
    pub cwd: String,
    /// Virtual file path -> physical file path for reads and writes.
    pub path_redirects: std::collections::BTreeMap<String, String>,
}
