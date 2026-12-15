// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Reloaded-II (GPL-3.0, https://github.com/Reloaded-Project/Reloaded-II):
// - source/Reloaded.Mod.Loader.IO/Config/ModConfig.cs (`ModConfig.json`'s fields)

//! A mod's `ModConfig.json`.

use serde::Deserialize;

use crate::text::{Text, or_default, strip_bom};

/// The file that makes a folder a Reloaded-II mod.
pub const FILE_NAME: &str = "ModConfig.json";

/// The parts of `ModConfig.json` the load order needs, borrowed from the file's bytes; the
/// rest (DLL paths, tags, update metadata) only matters to the loader itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct ModConfig<'a> {
    /// Unique id (`p5rpc.modloader`); mods and programs name mods by it.
    #[serde(borrow)]
    pub mod_id: Text<'a>,
    /// Display name.
    #[serde(borrow)]
    pub mod_name: Text<'a>,
    #[serde(borrow)]
    pub mod_version: Text<'a>,
    /// Ids of mods loaded before this one; the loader loads them even when not enabled.
    #[serde(borrow, deserialize_with = "or_default")]
    pub mod_dependencies: Vec<Text<'a>>,
    /// Programs the mod is for (lowercase file names); empty with [`Self::is_universal_mod`].
    #[serde(borrow, deserialize_with = "or_default")]
    pub supported_app_id: Vec<Text<'a>>,
    /// Shown for every program.
    pub is_universal_mod: bool,
    /// Only a dependency of other mods, never enabled by itself.
    pub is_library: bool,
}

impl<'a> ModConfig<'a> {
    /// Parse a `ModConfig.json`; strings borrow from `bytes`.
    ///
    /// # Errors
    /// The bytes are not a JSON object of this shape.
    pub fn parse(bytes: &'a [u8]) -> serde_json::Result<Self> {
        serde_json::from_slice(strip_bom(bytes))
    }

    /// Whether the mod is meant for the program `app_id` (as Reloaded-II's launcher lists
    /// mods for a program): universal, or the id is among [`Self::supported_app_id`].
    pub fn supports(&self, app_id: &str) -> bool {
        self.is_universal_mod || self.supported_app_id.iter().any(|id| id.eq_ignore_ascii_case(app_id))
    }
}

/// Whether the folded overlay key `key` (lowercase, `/` separated) is a `ModConfig.json`.
pub fn is_config_key(key: &str) -> bool {
    const LOWER: &str = "modconfig.json";
    key.strip_suffix(LOWER).is_some_and(|dir| dir.is_empty() || dir.ends_with('/'))
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::*;

    #[test]
    fn parses_a_real_config_borrowing_its_strings() {
        let json = "\u{feff}{
            \"ModId\": \"p5rpc.modloader\",
            \"ModName\": \"Persona 5 Royal Essentials\",
            \"ModAuthor\": \"Sewer56\",
            \"ModVersion\": \"1.4.0\",
            \"ModDll\": \"p5rpc.modloader.dll\",
            \"ModDependencies\": [\"reloaded.sharedlib.hooks\", \"CriFs.V2.Hook\"],
            \"OptionalDependencies\": [],
            \"SupportedAppId\": [\"p5r.exe\"],
            \"IsLibrary\": false,
            \"PluginData\": { \"GitHubRelease\": { \"UserName\": \"Sewer56\" } }
        }";
        let config = ModConfig::parse(json.as_bytes()).unwrap();
        assert_eq!(config.mod_id.as_str(), "p5rpc.modloader");
        assert!(matches!(config.mod_id.0, Cow::Borrowed(_)));
        assert_eq!(config.mod_dependencies.len(), 2);
        assert!(config.supports("P5R.exe") && !config.supports("p3r.exe"));
    }

    #[test]
    fn null_lists_are_empty() {
        let config = ModConfig::parse(br#"{"ModId":"a","ModDependencies":null}"#).unwrap();
        assert!(config.mod_dependencies.is_empty());
    }

    #[test]
    fn config_keys() {
        assert!(is_config_key("modconfig.json") && is_config_key("mod/sub/modconfig.json"));
        assert!(!is_config_key("mod/oldmodconfig.json") && !is_config_key("mod/modconfig.json.bak"));
    }
}
