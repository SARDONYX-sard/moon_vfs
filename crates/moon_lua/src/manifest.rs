//! What a plugin says about itself: the table its `init.lua` returns.
//!
//! Only the descriptive part is read here; the functions (`installer.install`, `tool.run`,
//! `on.*`) stay in the plugin's Lua state and are looked up when called.

use std::collections::{BTreeMap, BTreeSet};

use mlua::{Table, Value as LuaValue};
use serde::{Deserialize, Serialize};

use crate::permission;

/// A setting's (or a dialog field's) value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Bool(bool),
    Number(f64),
    Text(String),
}

impl Value {
    pub(crate) fn from_lua(value: &LuaValue) -> Option<Self> {
        match value {
            LuaValue::Boolean(b) => Some(Self::Bool(*b)),
            LuaValue::Integer(n) => Some(Self::Number(*n as f64)),
            LuaValue::Number(n) => Some(Self::Number(*n)),
            LuaValue::String(s) => Some(Self::Text(s.to_string_lossy())),
            _ => None,
        }
    }

    pub(crate) fn to_lua(&self, lua: &mlua::Lua) -> mlua::Result<LuaValue> {
        Ok(match self {
            Self::Bool(b) => LuaValue::Boolean(*b),
            Self::Number(n) => LuaValue::Number(*n),
            Self::Text(s) => LuaValue::String(lua.create_string(s)?),
        })
    }
}

/// Values by setting (or field) id.
pub type Values = BTreeMap<String, Value>;

/// The kind of a setting or a dialog field: what control edits it.
#[derive(Debug, Clone, PartialEq)]
pub enum FieldKind {
    Bool,
    Text,
    Number { min: Option<f64>, max: Option<f64> },
    Choice(Vec<String>),
}

/// A typed field: a declared setting, or a field of a tool's dialog. The front end draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub id: String,
    pub label: String,
    pub kind: FieldKind,
    pub default: Value,
}

impl Field {
    /// Read `{ id = "x", kind = "bool", label = "...", default = ... }`.
    pub(crate) fn from_table(t: &Table) -> mlua::Result<Self> {
        let id: String = t.get("id")?;
        let label = t.get::<Option<String>>("label")?.unwrap_or_else(|| id.clone());
        let default = Value::from_lua(&t.get::<LuaValue>("default")?);
        let kind = match t.get::<Option<String>>("kind")?.as_deref().unwrap_or("text") {
            "bool" => FieldKind::Bool,
            "number" => FieldKind::Number { min: t.get("min")?, max: t.get("max")? },
            "choice" => FieldKind::Choice(t.get::<Option<Vec<String>>>("choices")?.unwrap_or_default()),
            "text" => FieldKind::Text,
            other => return Err(mlua::Error::runtime(format!("field `{id}`: unknown kind `{other}`"))),
        };
        // A missing or mistyped default gets the kind's empty value: the control needs one.
        let default = match (&kind, default) {
            (FieldKind::Bool, Some(v @ Value::Bool(_)))
            | (FieldKind::Number { .. }, Some(v @ Value::Number(_)))
            | (FieldKind::Text | FieldKind::Choice(_), Some(v @ Value::Text(_))) => v,
            (FieldKind::Bool, _) => Value::Bool(false),
            (FieldKind::Number { min, .. }, _) => Value::Number(min.unwrap_or(0.0)),
            (FieldKind::Choice(c), _) => Value::Text(c.first().cloned().unwrap_or_default()),
            (FieldKind::Text, _) => Value::Text(String::new()),
        };
        Ok(Self { id, label, kind, default })
    }
}

/// Read a list of field tables.
pub(crate) fn fields(t: Option<Table>) -> mlua::Result<Vec<Field>> {
    let Some(t) = t else { return Ok(Vec::new()) };
    t.sequence_values::<Table>().map(|f| Field::from_table(&f?)).collect()
}

/// A plugin as the front end lists it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Info {
    pub id: String,
    pub name: String,
    pub version: String,
    /// The moon_vfs versions it is for (`^0.5`).
    pub moon_version: String,
    pub author: String,
    pub description: String,
    /// An SPDX expression as in `Cargo.toml` (`MIT OR Apache-2.0`); empty: not said.
    pub license: String,
    /// Game ids it is for; empty: every game.
    pub games: Vec<String>,
    pub settings: Vec<Field>,
    /// The installer's priority, when the plugin has one.
    pub installer: Option<i64>,
    /// The Tools menu entry, when the plugin has a tool.
    pub tool: Option<String>,
    /// An entry in a regular mod's context menu.
    pub mod_action: Option<String>,
    /// Names of the events it handles.
    pub events: Vec<String>,
    /// What it asks to do beyond the sandbox, as `verb:scope` (see [`crate::permission`]).
    pub permissions: Vec<String>,
    /// Games it adds (`game_db`), as JSON: the front end reads them as its game definitions,
    /// a shape this crate does not know.
    pub game_db: Vec<serde_json::Value>,
}

/// Read `game_db`: a list of game tables.
fn game_db(t: Option<Table>) -> mlua::Result<Vec<serde_json::Value>> {
    let Some(t) = t else { return Ok(Vec::new()) };
    t.sequence_values::<Table>()
        .enumerate()
        .map(|(i, game)| {
            crate::json::to_json(&LuaValue::Table(game?))
                .map_err(|e| mlua::Error::runtime(format!("game_db[{}]: {e}", i.saturating_add(1))))
        })
        .collect()
}

impl Info {
    /// Read the table `init.lua` returned; `folder` is the plugin's folder name, the id when
    /// the table has none.
    pub(crate) fn from_table(t: &Table, folder: &str) -> mlua::Result<Self> {
        // First: anything else it says may be of a version this one cannot read.
        let moon_version = crate::compat::from_table(t)?;
        let text = |key: &str| t.get::<Option<String>>(key).map(Option::unwrap_or_default);
        let id = t.get::<Option<String>>("id")?.unwrap_or_else(|| folder.to_owned());
        let installer = match t.get::<Option<Table>>("installer")? {
            Some(i) => Some(i.get::<Option<i64>>("priority")?.unwrap_or(50)),
            None => None,
        };
        let permissions = permission::from_table(t.get("permissions")?)?;
        let game_db = game_db(t.get("game_db")?)?;
        for (i, game) in game_db.iter().enumerate() {
            permission::check_game(game, &permissions)
                .map_err(|e| mlua::Error::runtime(format!("game_db[{}]: {e}", i.saturating_add(1))))?;
        }
        let tool = match t.get::<Option<Table>>("tool")? {
            Some(tool) => Some(tool.get::<Option<String>>("title")?.unwrap_or_else(|| id.clone())),
            None => None,
        };
        let mod_action = t
            .get::<Option<Table>>("mod_action")?
            .map(|action| {
                action.get::<mlua::Function>("run")?;
                action.get::<Option<String>>("title").map(|title| title.unwrap_or_else(|| id.clone()))
            })
            .transpose()?;
        // Grants are stored by id: another folder must not take them over by naming it.
        if (mod_action.is_some() || !permissions.is_empty()) && id != folder {
            return Err(mlua::Error::runtime(
                "mod actions and permissions require the plugin id to match its folder name",
            ));
        }
        let mut events = Vec::new();
        if let Some(on) = t.get::<Option<Table>>("on")? {
            for pair in on.pairs::<String, LuaValue>() {
                let (name, f) = pair?;
                if f.is_function() {
                    events.push(name);
                }
            }
            events.sort();
        }
        Ok(Self {
            name: t.get::<Option<String>>("name")?.unwrap_or_else(|| id.clone()),
            id,
            version: text("version")?,
            moon_version,
            author: text("author")?,
            description: text("description")?,
            license: text("license")?,
            games: t.get::<Option<Vec<String>>>("games")?.unwrap_or_default(),
            settings: fields(t.get("settings")?)?,
            installer,
            tool,
            mod_action,
            events,
            permissions,
            game_db,
        })
    }

    /// Whether the plugin is for game `id`.
    pub fn applies_to(&self, game: &str) -> bool {
        self.games.is_empty() || self.games.iter().any(|g| g.eq_ignore_ascii_case(game))
    }

    /// The games it adds, without the libraries the user has not allowed (`granted`).
    pub fn granted_games(&self, granted: &BTreeSet<String>) -> Vec<serde_json::Value> {
        self.game_db.iter().map(|game| permission::granted_game(game, granted)).collect()
    }

    /// The declared settings' defaults overlaid with the stored `values`.
    pub fn settings_with(&self, values: &Values) -> Values {
        self.settings
            .iter()
            .map(|f| (f.id.clone(), values.get(&f.id).cloned().unwrap_or_else(|| f.default.clone())))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(src: &str) -> Info {
        let lua = mlua::Lua::new();
        let t: Table = lua.load(crate::compat::declare(src)).eval().unwrap();
        Info::from_table(&t, "folder").unwrap()
    }

    #[test]
    fn reads_the_plugin_table() {
        let i = info(
            r#"return {
                name = "Example plugin", version = "1.0", license = "MIT OR Apache-2.0", games = { "example_game" },
                settings = {
                    { id = "on", kind = "bool", label = "On", default = true },
                    { id = "mode", kind = "choice", choices = { "a", "b" } },
                    { id = "n", kind = "number", min = 2 },
                },
                installer = { install = function() end },
                tool = { title = "Rename", run = function() end },
                on = { before_run = function() end, note = "not a function" },
            }"#,
        );
        assert_eq!(
            (i.id.as_str(), i.name.as_str(), i.installer, i.tool.as_deref()),
            ("folder", "Example plugin", Some(50), Some("Rename"))
        );
        assert_eq!(i.events, ["before_run"]);
        assert_eq!(i.license, "MIT OR Apache-2.0");
        let defaults: Vec<_> = i.settings.iter().map(|f| f.default.clone()).collect();
        assert_eq!(defaults, [Value::Bool(true), Value::Text("a".into()), Value::Number(2.0)]);
        assert!(i.applies_to("EXAMPLE_GAME") && !i.applies_to("another_game"));
        let stored = Values::from([("n".to_owned(), Value::Number(5.0)), ("gone".to_owned(), Value::Bool(true))]);
        assert_eq!(i.settings_with(&stored).len(), 3);
        assert_eq!(i.settings_with(&stored)["n"], Value::Number(5.0));
        assert!(i.game_db.is_empty());
    }

    #[test]
    fn reads_the_games_it_adds() {
        let i = info(r#"return { game_db = { { id = "g", name = "G", steam_ids = { 7 } } } }"#);
        assert_eq!(i.game_db, [serde_json::json!({ "id": "g", "name": "G", "steam_ids": [7] })]);
        let lua = mlua::Lua::new();
        let t: Table =
            lua.load(crate::compat::declare("return { game_db = { { run = function() end } } }")).eval().unwrap();
        let e = Info::from_table(&t, "folder").unwrap_err().to_string();
        assert!(e.contains("game_db[1]"), "{e}");
    }
}
