//! The built-in plugin: the grid's columns and the side panel's tabs.
//!
//! Written against `crate::plugin_api` exactly like a third-party plugin would be, so the plugin
//! API is complete enough for the app's own UI.

mod archives;
mod columns;
mod content;
mod data;
pub(crate) use data::archive_name;
mod downloads;
mod ini_editor;
pub(crate) use ini_editor::Ini;
mod list;
pub(crate) use list::copy_path_item;
pub(crate) mod mod_files;
mod plugins;
pub(crate) use plugins::order_hash;
pub(crate) mod saves;
mod saves_fix;

use crate::plugin_api::{Column, Panel, Plugin, Tool};

#[derive(Debug)]
pub(crate) struct Builtin;

impl Plugin for Builtin {
    fn name(&self) -> &str {
        "builtin"
    }

    fn columns(&self) -> Vec<Box<dyn Column>> {
        vec![
            Box::new(columns::Enabled),
            Box::new(columns::Name),
            Box::new(columns::ReloadedSettings),
            Box::new(columns::Flags),
            Box::new(content::Content),
            Box::new(columns::Conflicts),
            Box::new(columns::Files),
            Box::new(columns::Priority),
            Box::new(columns::Version),
            Box::new(columns::LatestVersion),
            Box::new(columns::Metadata::NexusId),
            Box::new(columns::Metadata::Notes),
            Box::new(columns::Installed),
        ]
    }

    fn tools(&self) -> Vec<Box<dyn Tool>> {
        vec![Box::new(ini_editor::IniEditor::default())]
    }

    fn panels(&self) -> Vec<Box<dyn Panel>> {
        // MO2's order (plugins, archives, data, saves, downloads), then this app's
        // per-mod view.
        vec![
            Box::new(plugins::PluginsPanel::default()),
            Box::new(archives::ArchivesPanel::default()),
            Box::new(data::DataPanel::default()),
            Box::new(saves::SavesPanel::default()),
            Box::new(downloads::DownloadsPanel::default()),
            Box::new(mod_files::ModFilesPanel::default()),
        ]
    }
}
