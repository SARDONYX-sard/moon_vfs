// SPDX-License-Identifier: GPL-3.0-or-later

//! User settings for Reloaded-II mods. Read the native schema or existing JSON
//! settings without loading the mod's assemblies.

// Reloaded-II (GPL-3.0) https://github.com/Reloaded-Project/Reloaded-II/tree/4523c1bffadd9fb563d0afa3cee1078b440e006f

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde::Deserialize;
use serde_json::Value;

use crate::{LoaderConfig, ModConfig, text::strip_bom};

mod managed;
pub use managed::Help;

// ModConfigSchema.Parse reads the Configurations array.
// source/Reloaded.Mod.Launcher.Lib/Models/Model/Configuration/Native/ModConfigSchema.cs:53
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Schema {
    configurations: Vec<Configuration>,
}

// Configuration.Parse defines each page and its default file name.
// source/Reloaded.Mod.Launcher.Lib/Models/Model/Configuration/Native/Schema/Configuration.cs:39
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Configuration {
    file_name: Option<String>,
    display_name: Option<String>,
    properties: Vec<Property>,
}

// Property.Parse defines the type, default value and control metadata.
// source/Reloaded.Mod.Launcher.Lib/Models/Model/Configuration/Native/Schema/Property.cs:91
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Property {
    pub name: String,
    pub display_name: Option<String>,
    pub description: Option<String>,
    pub category: Option<String>,
    #[serde(default)]
    pub order: i32,
    #[serde(rename = "Type", default)]
    kind: String,
    pub default_value: Option<Value>,
    pub slider: Option<Slider>,
    #[serde(default)]
    pub values: Vec<Choice>,
    pub file_picker: Option<Value>,
    pub folder_picker: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Slider {
    pub minimum: f64,
    pub maximum: f64,
    pub small_change: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum Choice {
    Name(String),
    Labelled {
        #[serde(rename = "Name")]
        name: String,
        #[serde(rename = "DisplayName")]
        display_name: Option<String>,
    },
}

impl Choice {
    pub fn names(&self) -> (&str, &str) {
        match self {
            Self::Name(name) => (name, name),
            Self::Labelled { name, display_name } => (name, display_name.as_deref().unwrap_or(name)),
        }
    }
}

impl Property {
    pub fn is_integer(&self) -> bool {
        self.kind.eq_ignore_ascii_case("int")
    }

    fn default_setting(&self) -> Value {
        self.default_value.clone().unwrap_or_else(|| match self.kind.to_ascii_lowercase().as_str() {
            "bool" => false.into(),
            "int" => 0.into(),
            "float" | "double" => 0.0.into(),
            "enum" => self.values.first().map_or(Value::Null, |v| v.names().0.into()),
            _ => "".into(),
        })
    }
}

#[derive(Debug)]
pub struct SettingsFile {
    pub title: String,
    pub properties: Vec<Property>,
    pub values: Value,
    pub descriptions: std::sync::Arc<rustc_hash::FxHashMap<String, Help>>,
    path: PathBuf,
    original: Option<Vec<u8>>,
}

// A manifest or schema must never redirect a write outside this mod's folder.
fn component(name: &str) -> io::Result<&str> {
    if name.is_empty()
        || name.ends_with(['.', ' '])
        || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        || name.chars().any(char::is_control)
    {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("Invalid Reloaded-II name: {name:?}")));
    }
    Ok(name)
}

fn settings_name(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".json")
        && !["ModConfig.json", "ModUserConfig.json", "ConfigSchema.json"].iter().any(|s| name.eq_ignore_ascii_case(s))
}

fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

// Refuse redirected mod folders, including Windows junctions.
fn check_directory(dir: &Path) -> io::Result<()> {
    let meta = match fs::symlink_metadata(dir) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
    }
    if !meta.is_dir() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(())
}

/// Editable files of one mod, including pages with only schema defaults.
///
/// # Errors
/// Invalid manifest, unsafe file name, malformed schema or unreadable configuration.
pub fn for_mod(loader: &LoaderConfig, manifest: &Path) -> io::Result<Vec<SettingsFile>> {
    pages_for_mod(loader, manifest, true)
}

/// Check for editable pages without reading the managed assembly for tooltips.
///
/// # Errors
/// Returns the same manifest, schema and configuration errors as [`for_mod`].
pub fn has_settings(loader: &LoaderConfig, manifest: &Path) -> io::Result<bool> {
    pages_for_mod(loader, manifest, false).map(|pages| !pages.is_empty())
}

fn pages_for_mod(loader: &LoaderConfig, manifest: &Path, with_help: bool) -> io::Result<Vec<SettingsFile>> {
    let bytes = fs::read(manifest)?;
    let config = ModConfig::parse(&bytes)?;
    let id = component(config.mod_id.as_str())?;
    // ModUserConfig.GetUserConfigFolderForMod maps a ModId to its settings folder.
    // source/Reloaded.Mod.Loader.IO/Config/ModUserConfig.cs:42
    // LoaderAPI.GetModConfigDirectory resolves the same folder at runtime.
    // source/Reloaded.Mod.Loader/Mods/LoaderAPI.cs:150
    let user = loader.user_configs.join(id);
    let dir = manifest.parent().ok_or(io::ErrorKind::InvalidInput)?;
    check_directory(&user)?;
    let mut pages = Vec::new();
    // ConfigureModCommand.TryGetConfigurator checks for a native schema first.
    // source/Reloaded.Mod.Launcher.Lib/Commands/Mod/ConfigureModCommand.cs:76
    // ModConfigSchema.ExistsInFolder looks beside the manifest.
    // source/Reloaded.Mod.Launcher.Lib/Models/Model/Configuration/Native/ModConfigSchema.cs:38
    if let Some(bytes) = read(&dir.join("ConfigSchema.json"))? {
        let schema: Schema = serde_json::from_slice(strip_bom(&bytes))?;
        // ModConfigurator.GetConfigurations resolves each page in the user directory.
        // source/Reloaded.Mod.Launcher.Lib/Models/Model/Configuration/Native/ModConfigurator.cs:34
        for page in schema.configurations {
            let name = component(page.file_name.as_deref().unwrap_or("Config.json"))?;
            if !settings_name(name) {
                return Err(io::Error::new(io::ErrorKind::InvalidData, name.to_owned()));
            }
            let path = user.join(name);
            let mut file = SettingsFile::load(id, path, page.display_name, page.properties)?;
            // Read the legacy file without moving it. Save to the new location only on request.
            // source/Reloaded.Mod.Launcher.Lib/Models/Model/Configuration/Native/ModConfigurator.cs:71 (TryMigrate)
            if file.original.is_none()
                && let Some(old) = read(&dir.join(name))?
            {
                file.values = serde_json::from_slice(strip_bom(&old))?;
            }
            file.apply_defaults()?;
            pages.push(file);
        }
    } else {
        // Managed configurators normally use Config.json but can have several pages.
        // Configurator.SetConfigDirectory sets the managed configuration folder.
        // source/Reloaded.Mod.Template/templates/configurable/Template/Configuration/Configurator.cs:76
        // ConfiguratorMixinBase.MakeConfigurations uses Config.json by default.
        // source/Reloaded.Mod.Template/templates/configurable/Template/Configuration/ConfiguratorMixinBase.cs:17
        match fs::read_dir(&user) {
            Ok(entries) => {
                for entry in entries {
                    let entry = entry?;
                    if entry.file_type()?.is_file() && entry.file_name().to_str().is_some_and(settings_name) {
                        pages.push(SettingsFile::load(id, entry.path(), None, Vec::new())?);
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let legacy = dir.join("Config.json");
        if legacy.is_file() && !user.join("Config.json").exists() {
            pages.push(SettingsFile::load(id, legacy, None, Vec::new())?);
        }
        pages.sort_by(|a, b| a.path.cmp(&b.path));
        if with_help
            && !pages.is_empty()
            && let Some(descriptions) = managed::descriptions(dir, strip_bom(&bytes))
        {
            let descriptions = std::sync::Arc::new(descriptions);
            for page in &mut pages {
                page.descriptions = descriptions.clone();
            }
        }
    }
    Ok(pages)
}

impl SettingsFile {
    // ConfigIO.Apply loads native values over schema defaults.
    // source/Reloaded.Mod.Launcher.Lib/Models/Model/Configuration/Native/ConfigurableBase.cs:172
    // Configurable.ReadFrom loads managed JSON.
    // source/Reloaded.Mod.Template/templates/configurable/Template/Configuration/Configurable.cs:135
    fn load(id: &str, path: PathBuf, label: Option<String>, mut properties: Vec<Property>) -> io::Result<Self> {
        let original = read(&path)?;
        let values = match &original {
            Some(bytes) => serde_json::from_slice(strip_bom(bytes))?,
            None => serde_json::json!({}),
        };
        let label = label.unwrap_or_else(|| path.file_name().unwrap_or_default().to_string_lossy().into_owned());
        properties.sort_by_key(|p| p.order);
        Ok(Self {
            title: format!("{id} · {label}"),
            properties,
            values,
            descriptions: Default::default(),
            path,
            original,
        })
    }

    fn apply_defaults(&mut self) -> io::Result<()> {
        let object = self.values.as_object_mut().ok_or(io::ErrorKind::InvalidData)?;
        for p in &self.properties {
            object.entry(&p.name).or_insert_with(|| p.default_setting());
        }
        Ok(())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Apply edits from the text view only after parsing the entire document.
    ///
    /// # Errors
    /// Invalid JSON or a non-object supplied for a native schema.
    pub fn edit_json(&mut self, text: &str) -> io::Result<()> {
        let values: Value = serde_json::from_str(text)?;
        if !self.properties.is_empty() && !values.is_object() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.values = values;
        if !self.properties.is_empty() {
            self.apply_defaults()?;
        }
        Ok(())
    }

    // ConfigIO.Save stores native properties by name and enum values as strings.
    // source/Reloaded.Mod.Launcher.Lib/Models/Model/Configuration/Native/ConfigurableBase.cs:124
    // Configurable.OnSave serializes the managed configuration as JSON.
    // source/Reloaded.Mod.Template/templates/configurable/Template/Configuration/Configurable.cs:128
    /// Replace only an unchanged file, leaving external edits intact.
    ///
    /// # Errors
    /// Concurrent edits or a filesystem error.
    pub fn save(&mut self) -> io::Result<()> {
        let dir = self.path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        check_directory(dir)?;
        if read(&self.path)? != self.original {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "Settings changed on disk. Reopen the editor."));
        }
        fs::create_dir_all(dir)?;
        let bytes = serde_json::to_vec_pretty(&self.values)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(&bytes)?;
        temp.persist(&self.path).map_err(|e| e.error)?;
        self.original = Some(bytes);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn setup(dir: &Path) -> (LoaderConfig, PathBuf) {
        fs::create_dir_all(dir.join("Loader")).unwrap();
        let manifest = dir.join("Mods/Example/ModConfig.json");
        fs::create_dir_all(manifest.parent().unwrap()).unwrap();
        fs::write(&manifest, r#"{"ModId":"example.mod"}"#).unwrap();
        (LoaderConfig::from_dir(dir).unwrap(), manifest)
    }

    #[test]
    fn native_defaults_are_editable_before_first_run_and_do_not_change_the_mod() {
        let tmp = tempfile::tempdir().unwrap();
        let (loader, manifest) = setup(tmp.path());
        let schema = json!({"Configurations":[
            {"Properties":[
                {"Name":"Quality","Type":"enum","Values":["Low",{"Name":"High","DisplayName":"Best"}],"Order":2},
                {"Name":"Volume","Type":"int","DefaultValue":75,"Slider":{"Minimum":0,"Maximum":100}}
            ]},
            {"FileName":"Other.json","Properties":[{"Name":"Enabled","Type":"bool","DefaultValue":true}]}
        ]});
        fs::write(manifest.with_file_name("ConfigSchema.json"), schema.to_string()).unwrap();
        assert!(has_settings(&loader, &manifest).unwrap());
        let shipped = manifest.with_file_name("Config.json");
        fs::write(&shipped, r#"{"Quality":"High","Extra":42}"#).unwrap();
        let mut pages = for_mod(&loader, &manifest).unwrap();
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[1].values["Enabled"], true);
        let page = &mut pages[0];
        assert_eq!(page.properties[0].name, "Volume");
        assert_eq!(page.values, json!({"Volume":75,"Quality":"High","Extra":42}));
        assert!(!page.path().exists());
        assert!(page.edit_json("{").is_err());
        assert!(page.edit_json("[]").is_err());
        page.values["Volume"] = 20.into();
        page.save().unwrap();
        assert_eq!(page.path(), loader.user_configs.join("example.mod/Config.json"));
        assert_eq!(for_mod(&loader, &manifest).unwrap()[0].values, page.values);
        assert_eq!(fs::read_to_string(shipped).unwrap(), r#"{"Quality":"High","Extra":42}"#);
        assert!(!pages[1].path().exists());
    }

    #[test]
    fn managed_json_preserves_unknown_fields_and_detects_external_edits() {
        let tmp = tempfile::tempdir().unwrap();
        let (loader, manifest) = setup(tmp.path());
        let user = loader.user_configs.join("example.mod");
        fs::create_dir_all(&user).unwrap();
        fs::write(user.join("ModUserConfig.json"), "{}").unwrap();
        assert!(for_mod(&loader, &manifest).unwrap().is_empty());
        let config = user.join("Config.json");
        fs::write(&config, "\u{feff}{\"Items\":[1,2],\"Debug\":false}").unwrap();
        let mut files = for_mod(&loader, &manifest).unwrap();
        assert_eq!(files.len(), 1);
        files[0].values["Debug"] = true.into();
        files[0].save().unwrap();
        assert_eq!(for_mod(&loader, &manifest).unwrap()[0].values, json!({"Items":[1,2],"Debug":true}));
        fs::write(&config, "{}").unwrap();
        assert!(files[0].save().is_err());
        assert_eq!(fs::read_to_string(config).unwrap(), "{}");
    }

    #[test]
    fn rejects_unsafe_ids_and_schema_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let (loader, manifest) = setup(tmp.path());
        for file in ["../escape.json", "C:/bad.json", "ModUserConfig.json", "config.dll"] {
            let schema = json!({"Configurations":[{"FileName":file,"Properties":[]}]});
            fs::write(manifest.with_file_name("ConfigSchema.json"), schema.to_string()).unwrap();
            assert!(for_mod(&loader, &manifest).is_err());
        }
        fs::remove_file(manifest.with_file_name("ConfigSchema.json")).unwrap();
        fs::write(&manifest, r#"{"ModId":"../other"}"#).unwrap();
        assert!(for_mod(&loader, &manifest).is_err());
    }
}
