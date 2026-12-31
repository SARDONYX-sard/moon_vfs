//! What a plugin may do beyond the sandbox: a verb and the scope it applies to.
//!
//! ```lua
//! permissions = {
//!   redirect = { moon.path.PROFILE .. "/custom/" },
//!   launch = { "args" },
//! }
//! ```
//!
//! Each scope is asked for, allowed and stored on its own as `verb:scope`, so an update that
//! wants more asks again for just what is new. There is no "everything" scope: the user could
//! not tell what it allows. The widest, `ALL_MODS`, counts only in a tool the user clicks.

use std::collections::BTreeSet;

use mlua::Table;
use serde_json::Value as Json;

use crate::mod_action::Reach;

/// What may be done to a scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    /// List files.
    Read,
    /// Rename and edit files.
    Write,
    /// Make a program use another file or folder than the one it opens. Apart from `Write`: it
    /// changes what the program reads and writes, not what the plugin does.
    Redirect,
    /// Change how a program is started.
    Launch,
    /// Load a library into a program.
    Load,
}

impl Verb {
    const ALL: [Self; 5] = [Self::Read, Self::Write, Self::Redirect, Self::Launch, Self::Load];

    const fn name(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Redirect => "redirect",
            Self::Launch => "launch",
            Self::Load => "load",
        }
    }

    fn check(self, scope: &str) -> Result<(), &'static str> {
        match self {
            Self::Read | Self::Write if Reach::ALL.iter().any(|reach| reach.scope() == scope) => Ok(()),
            Self::Read | Self::Write => Err("expected moon.path.TARGET_MOD, INSTALLED_MOD or ALL_MODS"),
            Self::Launch if LAUNCH.contains(&scope) => Ok(()),
            Self::Launch => Err("expected \"args\", \"env\" or \"cwd\""),
            Self::Load if !scope.is_empty() && !climbs(scope) => Ok(()),
            Self::Load => Err("expected a library, or a folder ending with /"),
            Self::Redirect => match scope.split_once('/') {
                Some((root, _)) if REDIRECT_ROOTS.contains(&root) && !climbs(scope) => Ok(()),
                _ => Err("expected a path below DOCUMENTS, GAME_DOCUMENTS, GAME_PATH, PROFILE or OVERWRITE"),
            },
        }
    }
}

const LAUNCH: [&str; 3] = ["args", "env", "cwd"];
const REDIRECT_ROOTS: [&str; 5] = ["%DOCUMENTS%", "%GAME_DOCUMENTS%", "%GAME_PATH%", "%PROFILE%", "%OVERWRITE%"];

pub const READ_TARGET_MOD: &str = "read:%TARGET_MOD%";
pub const WRITE_TARGET_MOD: &str = "write:%TARGET_MOD%";

/// `verb:scope` as its parts; `None` for what an older version stored.
pub fn split(permission: &str) -> Option<(Verb, &str)> {
    let (name, scope) = permission.split_once(':')?;
    Some((Verb::ALL.into_iter().find(|v| v.name() == name)?, scope))
}

/// Read `permissions`, in a fixed order: a Lua table has none.
pub(crate) fn from_table(t: Option<Table>) -> mlua::Result<Vec<String>> {
    let Some(t) = t else { return Ok(Vec::new()) };
    for pair in t.pairs::<mlua::Value, mlua::Value>() {
        let key = pair?.0.to_string()?;
        if !Verb::ALL.iter().any(|v| v.name() == key) {
            return Err(mlua::Error::runtime(format!(
                "permissions: expected read, write, redirect, launch or load, not `{key}`"
            )));
        }
    }
    let mut out = Vec::new();
    for verb in Verb::ALL {
        for scope in t.get::<Option<Vec<String>>>(verb.name())?.unwrap_or_default() {
            let scope = scope.replace('\\', "/");
            verb.check(&scope)
                .map_err(|e| mlua::Error::runtime(format!("permissions.{}: `{scope}`: {e}", verb.name())))?;
            let permission = format!("{}:{scope}", verb.name());
            if !out.contains(&permission) {
                out.push(permission);
            }
        }
    }
    Ok(out)
}

/// Whether `..` in `path` could leave the folder it seems to be in.
fn climbs(path: &str) -> bool {
    path.split('/').any(|part| part == "..")
}

/// Whether one of `permissions` lets `verb` be done to `what`: the scope itself, or anything
/// below a scope ending with `/`. Letter case is ignored, as Windows does.
pub(crate) fn allows<'a>(permissions: impl IntoIterator<Item = &'a String>, verb: Verb, what: &str) -> bool {
    let what = what.replace('\\', "/").to_lowercase();
    !climbs(&what)
        && permissions.into_iter().filter_map(|p| split(p)).filter(|(v, _)| *v == verb).any(|(_, scope)| {
            let scope = scope.to_lowercase();
            what == scope || (scope.ends_with('/') && what.starts_with(&scope))
        })
}

/// The libraries `force_load` of a `game_db` entry names. Anything but the documented shape is
/// an error: the reader of the definitions takes more shapes, which must not get around the
/// permission.
fn libraries(game: &Json) -> Result<Vec<&str>, &'static str> {
    let game = game.as_object().ok_or("expected a table with named fields")?;
    let Some(rules) = game.get("force_load") else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for rule in rules.as_array().ok_or("force_load: expected a list")? {
        let rule = rule.as_object().ok_or("force_load: expected { process, libraries }")?;
        let Some(names) = rule.get("libraries") else { continue };
        for name in names.as_array().ok_or("force_load: libraries must be a list")? {
            out.push(name.as_str().ok_or("force_load: a library must be a string")?);
        }
    }
    Ok(out)
}

/// Refuse a game that loads a library the plugin does not ask for.
pub(crate) fn check_game(game: &Json, asked: &[String]) -> Result<(), String> {
    match libraries(game)?.into_iter().find(|l| !allows(asked, Verb::Load, l)) {
        Some(l) => Err(format!("force_load: `{l}` is not in permissions.load")),
        None => Ok(()),
    }
}

/// `game` without the libraries that are not `granted`.
pub(crate) fn granted_game(game: &Json, granted: &BTreeSet<String>) -> Json {
    let mut game = game.clone();
    for rule in game.get_mut("force_load").and_then(Json::as_array_mut).into_iter().flatten() {
        if let Some(names) = rule.get_mut("libraries").and_then(Json::as_array_mut) {
            names.retain(|l| l.as_str().is_some_and(|l| allows(granted, Verb::Load, l)));
        }
    }
    game
}

#[cfg(test)]
mod tests {
    use mlua::Lua;

    use super::*;

    fn read(src: &str) -> mlua::Result<Vec<String>> {
        let lua = Lua::new();
        crate::paths::install(&lua)?;
        from_table(lua.load(src).eval()?)
    }

    #[test]
    fn reads_scopes_by_verb() {
        let got = read(
            r#"return {
                launch = { "env", "args" },
                redirect = { moon.path.PROFILE .. "\\a/", moon.path.PROFILE .. "/a/" },
                read = { moon.path.TARGET_MOD, moon.path.ALL_MODS },
                write = { moon.path.INSTALLED_MOD },
            }"#,
        );
        assert_eq!(
            got.unwrap(),
            [
                READ_TARGET_MOD,
                "read:%ALL_MODS%",
                "write:%INSTALLED_MOD%",
                "redirect:%PROFILE%/a/",
                "launch:env",
                "launch:args"
            ]
        );
        for bad in [
            r#"{ "launch" }"#,
            r#"{ run = { "x" } }"#,
            r#"{ launch = { "program" } }"#,
            r#"{ read = { "C:/" } }"#,
            r#"{ redirect = { "C:/x" } }"#,
            r#"{ redirect = { "%PROFILE%" } }"#,
            r#"{ redirect = { "%PROFILE%/../x" } }"#,
            r#"{ redirect = { "%APPDATA%/x" } }"#,
            r#"{ load = { "" } }"#,
        ] {
            assert!(read(&format!("return {bad}")).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_scope_covers_itself_and_a_folder_what_is_below() {
        let granted = ["redirect:%PROFILE%/Dir/".to_owned(), "redirect:%PROFILE%/file".to_owned()];
        let ok = |what| allows(&granted, Verb::Redirect, what);
        assert!(ok("%PROFILE%/dir/") && ok(r"%PROFILE%\DIR\a.txt") && ok("%PROFILE%/FILE"));
        for no in ["%PROFILE%/dir", "%PROFILE%/dir2/a", "%PROFILE%/file/a", "%PROFILE%/dir/../x", "%PROFILE%/"] {
            assert!(!ok(no), "{no}");
        }
        assert!(!allows(&granted, Verb::Write, "%PROFILE%/file"));
    }

    #[test]
    fn libraries_need_a_request_and_a_grant() {
        let game = |force_load: Json| serde_json::json!({ "id": "g", "force_load": force_load });
        let rules = game(serde_json::json!([{ "process": "g.exe", "libraries": ["bin/a.dll", "C:/b.dll"] }]));
        let asked = ["load:bin/".to_owned(), "load:C:/b.dll".to_owned()];
        assert!(check_game(&rules, &asked).is_ok());
        assert!(check_game(&rules, &asked[..1]).is_err());
        let kept = granted_game(&rules, &BTreeSet::from([asked[0].clone()]));
        assert_eq!(kept["force_load"][0]["libraries"], serde_json::json!(["bin/a.dll"]));
        // Shapes serde would read as a rule or a game, too.
        assert!(check_game(&game(serde_json::json!([["g.exe", ["C:/b.dll"]]])), &asked).is_err());
        assert!(check_game(&serde_json::json!(["g", "G"]), &asked).is_err());
    }
}
