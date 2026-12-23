//! The Lua state a plugin runs in: only the safe standard libraries, `require` limited to the
//! plugin's folder, and a time budget per call.
//!
//! Plugins are code from strangers. They get no `io`, `os`, `debug` or `package` (no C
//! modules), no `load`/`dofile` (precompiled chunks can break out of the VM) and no
//! `string.dump`; files and programs only through the `ctx` functions the host hands them.

use std::{
    cell::Cell,
    path::{Component, Path, PathBuf},
    time::{Duration, Instant},
};

use mlua::{HookTriggers, Lua, LuaOptions, StdLib, Table, VmState};

/// How long one call into a plugin may run (dialog time excluded).
pub(crate) const BUDGET: Duration = Duration::from_secs(5);

/// When the running call must stop; `None` while no call runs or a dialog waits.
struct Deadline(Cell<Option<Instant>>);

/// A fresh state for the plugin in `dir`.
pub(crate) fn new_state(dir: &Path) -> mlua::Result<Lua> {
    let libs = StdLib::COROUTINE | StdLib::TABLE | StdLib::STRING | StdLib::UTF8 | StdLib::MATH;
    let lua = Lua::new_with(libs, LuaOptions::default())?;
    let globals = lua.globals();
    for name in ["dofile", "loadfile", "load", "loadstring"] {
        globals.raw_set(name, mlua::Value::Nil)?;
    }
    globals.get::<Table>("string")?.raw_set("dump", mlua::Value::Nil)?;
    globals.raw_set("require", require(&lua, dir.to_path_buf())?)?;
    crate::paths::install(&lua)?;

    lua.set_app_data(Deadline(Cell::new(None)));
    let mut triggers = HookTriggers::new();
    // Often enough to stop a runaway loop within milliseconds, rare enough to cost nothing.
    triggers.every_nth_instruction = Some(20_000);
    lua.set_hook(triggers, |lua, _| {
        let late = lua.app_data_ref::<Deadline>().and_then(|d| d.0.get()).is_some_and(|d| Instant::now() > d);
        if late {
            Err(mlua::Error::runtime(format!("took longer than {} s: stopped", BUDGET.as_secs())))
        } else {
            Ok(VmState::Continue)
        }
    })?;
    Ok(lua)
}

/// Run `f` (a call into the plugin) within the time budget.
pub(crate) fn timed<R>(lua: &Lua, f: impl FnOnce() -> mlua::Result<R>) -> mlua::Result<R> {
    set_deadline(lua, Instant::now().checked_add(BUDGET));
    let result = f();
    set_deadline(lua, None);
    result
}

/// Run `f` (waiting on the user) outside the budget; the call gets a fresh budget after.
pub(crate) fn paused<R>(lua: &Lua, f: impl FnOnce() -> R) -> R {
    set_deadline(lua, None);
    let out = f();
    set_deadline(lua, Instant::now().checked_add(BUDGET));
    out
}

fn set_deadline(lua: &Lua, at: Option<Instant>) {
    if let Some(d) = lua.app_data_ref::<Deadline>() {
        d.0.set(at);
    }
}

/// `require "name"`: `name.lua`, `lib/name.lua` or `name/init.lua` in the plugin's folder
/// (dots are folders, as in Lua), run once and cached.
fn require(lua: &Lua, dir: PathBuf) -> mlua::Result<mlua::Function> {
    let loaded = lua.create_table()?;
    lua.create_function(move |lua, name: String| {
        if let Some(module) = loaded.raw_get::<Option<mlua::Value>>(name.as_str())? {
            return Ok(module);
        }
        let rel = PathBuf::from(name.replace('.', "/"));
        if !rel.components().all(|c| matches!(c, Component::Normal(_))) {
            return Err(mlua::Error::runtime(format!("require `{name}`: outside the plugin folder")));
        }
        let candidates =
            [rel.with_extension("lua"), Path::new("lib").join(&rel).with_extension("lua"), rel.join("init.lua")];
        let Some(file) = candidates.iter().map(|c| dir.join(c)).find(|p| p.is_file()) else {
            return Err(mlua::Error::runtime(format!("require `{name}`: no such file in the plugin folder")));
        };
        let source =
            std::fs::read_to_string(&file).map_err(|e| mlua::Error::runtime(format!("{}: {e}", file.display())))?;
        let module: mlua::Value = lua.load(source).set_name(format!("@{}", file.display())).eval()?;
        // A module returning nothing is cached as `true`, as Lua's own `require` does.
        let module = if module.is_nil() { mlua::Value::Boolean(true) } else { module };
        loaded.raw_set(name.as_str(), &module)?;
        Ok(module)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_safe_libraries_and_folder_require() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("lib")).unwrap();
        std::fs::write(tmp.path().join("lib/helpers.lua"), "return { two = function() return 2 end }").unwrap();
        let lua = new_state(tmp.path()).unwrap();
        let absent: bool =
            lua.load("return io == nil and os == nil and load == nil and string.dump == nil").eval().unwrap();
        assert!(absent);
        let two: i64 = lua.load("return require('helpers').two()").eval().unwrap();
        assert_eq!(two, 2);
        assert!(lua.load("return require('../secret')").eval::<mlua::Value>().is_err());
    }

    #[test]
    fn a_runaway_loop_is_stopped() {
        let tmp = tempfile::tempdir().unwrap();
        let lua = new_state(tmp.path()).unwrap();
        set_deadline(&lua, Some(Instant::now() + Duration::from_millis(50)));
        let err = lua.load("while true do end").exec().unwrap_err();
        assert!(err.to_string().contains("stopped"), "{err}");
    }
}
