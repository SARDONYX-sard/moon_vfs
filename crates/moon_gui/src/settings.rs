//! GUI settings: one row of the home's store (portable, next to the executable).

use std::path::PathBuf;

use egui_glass::{Backdrop, WindowControls};
use moon_core::{AppHome, home::ns};
use moon_deploy::link::LinkMode;
use moon_grid::ViewState;
use serde::{Deserialize, Serialize};

/// Key of the settings in the store's settings namespace.
const KEY: &str = "gui";

/// Ordered as in the usvfs parameter block.
#[repr(u8)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) enum LogLevel {
    Debug = 0,
    #[default]
    Info = 1,
    Warning = 2,
    Error = 3,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum ModDoubleClick {
    #[default]
    Information,
    OpenFolder,
    ToggleEnabled,
    Nothing,
}

pub(crate) use moon_core::instance::config::BackendChoice;

/// The sizes offered in Settings: compact is the layout the widgets are designed at.
pub(crate) const UI_SCALES: [(moon_i18n::Key, f32); 3] = [
    (moon_i18n::k::settings::SIZE_COMPACT, 1.0),
    (moon_i18n::k::settings::SIZE_NORMAL, 1.15),
    (moon_i18n::k::settings::SIZE_LARGE, 1.3),
];

/// Where the main window was: restored at the next start.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) struct WindowGeometry {
    /// Outer top-left corner, in points.
    pub pos: [f32; 2],
    /// Inner size, in points.
    pub size: [f32; 2],
    pub maximized: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct GuiSettings {
    /// Preset name, theme file stem in `<home>/themes`, or `system`.
    pub theme: String,
    pub backdrop: Backdrop,
    /// Transparent OS window: needed for OS backdrops and rounded corners. Takes a restart.
    pub transparent: bool,
    /// Draw our own title bar instead of the OS one. Takes a restart.
    pub custom_title_bar: bool,
    pub window_controls: WindowControls,
    /// UI language: a file stem of `<home>/locales` or a built-in one, or `system`.
    pub language: String,
    /// Size of everything (text, rows, buttons): 1.0 is the compact layout.
    pub ui_scale: f32,
    /// Multiplies the glass alpha (0 = clear, 1 = theme, 2 = twice as opaque).
    pub glass_opacity: f32,
    /// Strength of the stripes on every other row of a list, in percent; 0: none.
    pub list_stripe: f32,
    /// The lists that differ from it, by the ids of `ui::stripes`.
    pub list_stripes: std::collections::BTreeMap<String, f32>,
    /// A picture drawn over the window's background; empty: none.
    pub background_image: String,
    /// The picture is drawn: off keeps the path for turning it back on.
    pub background_enabled: bool,
    pub background_opacity: f32,
    pub view: ViewState,
    pub show_toolbar: bool,
    pub show_menu_bar: bool,
    pub mod_double_click: ModDoubleClick,
    pub mod_alt_click: ModDoubleClick,
    pub auto_translate: bool,
    pub follow_files: Vec<String>,
    pub follow_origin: bool,
    pub plugin_records: bool,
    pub plugins_follow_origin: Option<bool>,
    pub log_level: LogLevel,
    pub toolbar_order: Vec<String>,
    pub toolbar_hidden: Vec<String>,
    /// Columns and sort of the side panel lists, by list id.
    pub lists: moon_grid::ListViews,
    pub last_instance: Option<String>,
    /// Scroll offset of the mod list in points, by instance name.
    pub mod_scroll: std::collections::BTreeMap<String, f32>,
    /// Name of the mod that took files of the overwrite last, by instance name.
    pub overwrite_mod: std::collections::BTreeMap<String, String>,
    /// Id of the side panel tab shown last (ids survive tabs being added or reordered).
    pub side_tab: String,
    /// Width of the right pane in logical points. The mod list fills the rest.
    pub side_width: Option<f32>,
    /// Ids of side panel tabs the user hid (right-click on the tabs).
    pub hidden_tabs: Vec<String>,
    /// Optional Files tab in the mod information window.
    pub mod_info_files: bool,
    pub backend: BackendChoice,
    pub link_mode: LinkMode,
    /// Custom usvfs-compatible DLL. By default, look in `usvfs/` beside the executable.
    pub usvfs_dll: Option<PathBuf>,
    /// The key of CurseForge's API, for its mod browser (free, from console.curseforge.com).
    pub curseforge_key: String,
    /// The main window's last place; `None` until it was first closed.
    pub window: Option<WindowGeometry>,
    /// Text editors (the INI editor) use Vim keys instead of plain editing.
    pub editor_vim: bool,
    pub vim_navigation: bool,
}

impl Default for GuiSettings {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            backdrop: Backdrop::default(),
            // Linux GL drivers often cannot create transparent windows.
            transparent: cfg!(not(target_os = "linux")),
            custom_title_bar: true,
            window_controls: if cfg!(target_os = "macos") { WindowControls::Mac } else { WindowControls::Windows },
            glass_opacity: 1.0,
            list_stripe: crate::ui::stripes::DEFAULT,
            list_stripes: std::collections::BTreeMap::new(),
            background_image: String::new(),
            background_enabled: true,
            background_opacity: 0.6,
            ui_scale: UI_SCALES[1].1,
            language: "system".into(),
            view: ViewState::new(),
            show_toolbar: true,
            show_menu_bar: true,
            mod_double_click: ModDoubleClick::default(),
            mod_alt_click: ModDoubleClick::OpenFolder,
            auto_translate: false,
            follow_files: Vec::new(),
            follow_origin: true,
            plugin_records: false,
            plugins_follow_origin: None,
            log_level: LogLevel::default(),
            toolbar_order: Vec::new(),
            toolbar_hidden: Vec::new(),
            lists: moon_grid::ListViews::new(),
            last_instance: None,
            mod_scroll: std::collections::BTreeMap::new(),
            overwrite_mod: std::collections::BTreeMap::new(),
            side_tab: String::new(),
            side_width: None,
            hidden_tabs: Vec::new(),
            mod_info_files: false,
            backend: BackendChoice::Auto,
            link_mode: LinkMode::default(),
            usvfs_dll: None,
            curseforge_key: String::new(),
            window: None,
            editor_vim: false,
            vim_navigation: false,
        }
    }
}

impl GuiSettings {
    /// Load the settings; missing or unreadable settings give the defaults (and an error to show).
    pub(crate) fn load(home: &AppHome) -> (Self, Option<String>) {
        match home.store().get(ns::SETTINGS, KEY) {
            Ok(settings) => {
                let mut settings: Self = settings.unwrap_or_default();
                // The Plugins tab also has "flags", but only mod flags are opt-in.
                for column in &mut settings.view.columns.0 {
                    if column.id == "flags" {
                        column.id = "mod_flags".into();
                    }
                }
                if settings.view.sort == moon_grid::SortBy::Column("flags".into()) {
                    settings.view.sort = moon_grid::SortBy::Column("mod_flags".into());
                }
                (settings, None)
            }
            Err(e) => (Self::default(), Some(e.to_string())),
        }
    }

    /// # Errors
    /// When the store cannot be written.
    pub(crate) fn save(&self, home: &AppHome) -> Result<(), String> {
        home.store().put(ns::SETTINGS, KEY, self).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_width_survives_restart_and_defaults_for_old_settings() {
        let mut settings: GuiSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings.side_width, None);
        settings.side_width = Some(513.5);
        let loaded: GuiSettings = serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        assert_eq!(loaded.side_width, Some(513.5));
    }

    #[test]
    fn list_preferences_round_trip() {
        let mut s: GuiSettings = serde_json::from_str("{}").unwrap();
        assert!(!s.auto_translate && s.follow_files.is_empty());
        assert_eq!(s.mod_alt_click, ModDoubleClick::OpenFolder);
        s.mod_alt_click = ModDoubleClick::Nothing;
        assert_eq!(s.plugins_follow_origin, None);
        assert!(!s.plugin_records);
        s.plugin_records = true;
        s.plugins_follow_origin = Some(false);
        s.auto_translate = true;
        s.follow_files.push("saves".into());
        let loaded: GuiSettings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(loaded.mod_alt_click, s.mod_alt_click);
        assert!(loaded.auto_translate);
        assert!(loaded.plugin_records);
        assert_eq!(loaded.plugins_follow_origin, Some(false));
        assert_eq!(loaded.follow_files, s.follow_files);
    }

    #[test]
    fn mod_info_files_is_opt_in_and_persists() {
        let mut settings: GuiSettings = serde_json::from_str("{}").unwrap();
        assert!(!settings.mod_info_files);
        settings.mod_info_files = true;
        let saved = serde_json::to_string(&settings).unwrap();
        let loaded: GuiSettings = serde_json::from_str(&saved).unwrap();
        assert!(loaded.mod_info_files);
        assert!(loaded.hidden_tabs.is_empty());
    }

    #[test]
    fn toolbar_preference_survives_retiring_the_status_bar_toggle() {
        let mut settings: GuiSettings = serde_json::from_str(r#"{"show_status_bar":false}"#).unwrap();
        assert!(settings.show_toolbar);
        assert!(settings.show_menu_bar);
        assert_eq!(settings.mod_double_click, ModDoubleClick::Information);
        assert_eq!(settings.log_level, LogLevel::Info);
        settings.log_level = LogLevel::Warning;
        settings.mod_double_click = ModDoubleClick::OpenFolder;
        settings.show_toolbar = false;
        settings.show_menu_bar = false;
        let saved = serde_json::to_string(&settings).unwrap();
        assert!(!saved.contains("show_status_bar"));
        let loaded: GuiSettings = serde_json::from_str(&saved).unwrap();
        assert!(!loaded.show_toolbar);
        assert!(!loaded.show_menu_bar);
        assert_eq!(loaded.mod_double_click, ModDoubleClick::OpenFolder);
        assert_eq!(loaded.log_level, LogLevel::Warning);
    }
}
