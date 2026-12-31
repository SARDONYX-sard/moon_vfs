//! Extension API of the GUI.
//!
//! MO2's strength is that plugins can add to its UI. Here the same seams are traits:
//!
//! * [`Column`]: a column of the mod grid (cell content, optional sort value);
//! * [`Panel`]: a tab of the side panel showing the selected mods.
//!
//! The GUI's own columns and panels are implemented with these traits too, so the API is
//! exercised by every build and cannot silently rot. A [`Plugin`] bundles contributions; the
//! [`Registry`] holds what the GUI shows.
//!
//! These are compiled in; plugins loaded at run time are Lua (`moon_lua`). The traits use
//! only data types (no GUI internals), so a built-in column or panel cannot reach into the
//! app's state.

use moon_core::{ModEntry, ModId, Session};
pub(crate) use moon_grid::SortValue;

/// What a cell asks the grid to do; the grid owns the mutable state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowAction {
    /// Flip the enabled state of a mod.
    ToggleEnabled(ModId),
    HiddenFiles(ModId),
    ReloadedSettings(ModId),
}

/// Everything a cell may read about its row.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RowCtx<'a> {
    pub(crate) entry: &'a ModEntry,
    /// Index in the mod list (0 = lowest).
    pub(crate) priority: usize,
    pub(crate) session: &'a Session,
    /// The separator's group is folded (only meaningful for separators).
    pub(crate) collapsed: bool,
    pub(crate) configurable: bool,
}

/// A column of the mod grid.
pub(crate) trait Column {
    /// Stable id: stored in settings (sort column, order, widths).
    fn id(&self) -> &'static str;

    fn title(&self) -> &str;

    fn applies(&self, _session: &Session) -> bool {
        true
    }

    /// Initial width in points.
    fn width(&self) -> f32 {
        120.0
    }

    /// Draw the cell. Returns an action when the cell was interacted with.
    fn cell(&self, ui: &mut egui::Ui, row: &RowCtx<'_>) -> Option<RowAction>;

    /// Whether a header click sorts by this column. Asked without a row, so the header
    /// can be drawn before (or without) any data.
    fn sortable(&self) -> bool {
        false
    }

    /// The value to sort by. Only called when [`Self::sortable`] is true.
    fn sort_value(&self, _row: &RowCtx<'_>) -> Option<SortValue> {
        None
    }
}

/// What a panel asks the app to do; the app owns the state and the disk.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub(crate) enum Request {
    /// Install a mod from an archive (asks for the name first).
    Install(std::path::PathBuf),
    /// Open a file or directory with the system's handler.
    OpenPath(std::path::PathBuf),
    /// Inspect a mod file without launching its associated application.
    Preview(std::path::PathBuf),
    PreviewMember(std::path::PathBuf, String),
    AddExecutable(std::path::PathBuf),
    /// Show a file or directory selected in the system's file manager.
    Reveal(std::path::PathBuf),
    RevealMany(Vec<std::path::PathBuf>),
    /// Use Vim keys in text editors (`true`) or plain editing; saved in the settings.
    EditorVim(bool),
    /// Look a download up on Nexus by its MD5 and record what it is (MO2's "Query info").
    QueryNexus(std::path::PathBuf),
    /// Move files to the recycle bin (saves, downloads).
    Trash(Vec<std::path::PathBuf>),
    /// Scan every mod's files again (files changed outside the app).
    Rescan,
    /// Select a mod in the grid.
    Select(ModId),
    /// Show the information window for the providing mod.
    ModInfo(ModId),
    /// Hide files of a mod from the game (MO2's `.mohidden` rename); paths as the overlay
    /// shows them, relative to the mod.
    HideFiles(ModId, Vec<String>),
    /// Unhide files of a mod: paths with the `.mohidden` suffix.
    UnhideFiles(ModId, Vec<String>),
    /// Move a file or folder of a mod (`None`: of the overwrite directory) into another folder
    /// of it; an empty folder path is its root.
    MoveFile(Option<ModId>, String, String),
    /// Ask for the mod that takes a file or folder of the overwrite directory.
    SendOverwrite(String),
    /// Ask to delete a file or folder of a mod (`None`: of the overwrite directory).
    DeleteFile(Option<ModId>, String),
    /// Enable mods (a save's "Fix enabled mods"); applied before the requests after it.
    EnableMods(Vec<ModId>),
    /// Enable or disable plugins (`.esp`/`.esm`/`.esl`) by name.
    SetPluginsEnabled(Vec<String>, bool),
    /// Pin plugins at their current priorities or release the pins for this profile.
    SetPluginsLocked(Vec<String>, bool),
    /// Move plugins (by name) to an index of the load order.
    MovePlugins(Vec<String>, usize),
    /// Ask for a numeric priority for the selected movable plugins.
    AskPluginPriority(Vec<String>),
    /// Sort the load order with LOOT (MO2's "Sort" button).
    SortPlugins,
    /// Back up the plugin load order of the open profile.
    BackupPlugins,
    /// Show the load order backups to restore one.
    RestorePlugins,
    /// Write a file (a tool's edit, such as a game INI).
    WriteFile(std::path::PathBuf, Vec<u8>),
    /// Stop a running download, or forget a failed one ([`Transfer::id`]).
    CancelDownload(u64),
}

/// A download running or failed, as the downloads tab shows it.
#[derive(Debug, Clone)]
pub(crate) struct Transfer {
    pub(crate) id: u64,
    pub(crate) task: std::sync::Arc<crate::jobs::Task>,
    /// Why it failed; `None`: still running.
    pub(crate) error: Option<String>,
}

/// What a panel may read, and where it puts its requests.
#[derive(Debug)]
pub(crate) struct PanelCtx<'a> {
    pub follow_origin: bool,
    pub plugin_records: bool,
    pub(crate) session: &'a Session,
    /// Selected mods, in list order.
    pub(crate) selection: &'a [ModId],
    /// The overwrite row is selected instead of mods (the selection is then empty).
    pub(crate) overwrite: bool,
    /// Text editors use Vim keys (Settings); changed with [`Request::EditorVim`].
    pub(crate) editor_vim: bool,
    /// Changes whenever the mod list or its files change: compare it to refresh caches.
    pub(crate) generation: u64,
    pub(crate) requests: &'a mut Vec<Request>,
    /// The user's layout of each list (columns, sort), by list id; saved by the app.
    pub(crate) lists: &'a mut moon_grid::ListViews,
    /// A plugin sort ([`Request::SortPlugins`]) is running: its button waits.
    pub(crate) sorting_plugins: bool,
    /// Downloads running or failed.
    pub(crate) transfers: &'a [Transfer],
    /// Downloads finished so far: a list of the downloads folder is stale when it changes.
    pub(crate) downloads_finished: u64,
}

/// A tab of the side panel.
pub(crate) trait Panel {
    fn id(&self) -> &'static str;

    fn title(&self) -> &str;

    /// Whether the tab applies to the open instance's game; hidden otherwise (a load order
    /// tab for a game without plugins only takes room).
    fn applies(&self, _session: &Session) -> bool {
        true
    }

    /// Select an item of the panel's list by name and scroll to it when the panel is drawn next
    /// (a click on a problem leads here).
    fn show_item(&mut self, _name: &str) {}

    fn ui(&mut self, ui: &mut egui::Ui, ctx: &mut PanelCtx<'_>);
}

/// A tool of the Tools menu (MO2's tool plugins): a window opened on demand.
pub(crate) trait Tool {
    fn id(&self) -> &'static str;

    fn title(&self) -> &str;

    /// Whether the tool applies to the open instance; hidden from the menu otherwise.
    fn applies(&self, _session: &Session) -> bool {
        true
    }

    /// The tool was chosen in the menu: read what it shows.
    fn open(&mut self, _session: &Session) {}

    fn ui(&mut self, ui: &mut egui::Ui, ctx: &mut PanelCtx<'_>);
}

/// A bundle of contributions.
pub(crate) trait Plugin {
    fn name(&self) -> &str;

    fn columns(&self) -> Vec<Box<dyn Column>> {
        Vec::new()
    }

    fn panels(&self) -> Vec<Box<dyn Panel>> {
        Vec::new()
    }

    fn tools(&self) -> Vec<Box<dyn Tool>> {
        Vec::new()
    }
}

/// The contributions of every registered plugin, in registration order.
#[derive(Default)]
pub(crate) struct Registry {
    plugins: Vec<String>,
    columns: Vec<Box<dyn Column>>,
    panels: Vec<Box<dyn Panel>>,
    tools: Vec<Box<dyn Tool>>,
}

impl std::fmt::Debug for Registry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Registry").field("plugins", &self.plugins).finish_non_exhaustive()
    }
}

impl Registry {
    pub(crate) fn register(&mut self, plugin: &dyn Plugin) {
        self.plugins.push(plugin.name().to_owned());
        self.columns.extend(plugin.columns());
        self.panels.extend(plugin.panels());
        self.tools.extend(plugin.tools());
    }

    pub(crate) fn columns(&self) -> &[Box<dyn Column>] {
        &self.columns
    }

    pub(crate) fn column(&self, id: &str) -> Option<&dyn Column> {
        self.columns.iter().find(|c| c.id() == id).map(|c| &**c)
    }

    pub(crate) fn panels_mut(&mut self) -> &mut [Box<dyn Panel>] {
        &mut self.panels
    }

    pub(crate) fn tools(&self) -> &[Box<dyn Tool>] {
        &self.tools
    }

    pub(crate) fn tools_mut(&mut self) -> &mut [Box<dyn Tool>] {
        &mut self.tools
    }
}
