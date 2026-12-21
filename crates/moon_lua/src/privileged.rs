//! Permissions requested by plugins and the modules exposed through ctx.unsafe.

use std::collections::BTreeSet;

use mlua::{Lua, Table};

/// Every permission a manifest may ask for, with what it allows.
pub const PERMISSIONS: &[(&str, &str)] = &[
    (
        FILE_REDIRECT,
        "Redirect file reads and writes in game, profile, overwrite and user document folders while a program runs.",
    ),
    (MOD_FILES_READ, "List the files in a mod you open from its context menu."),
    (MOD_FILES_WRITE, "Rename and edit files in a mod you open from its context menu."),
];

pub const FILE_REDIRECT: &str = "file_redirect";

pub const MOD_FILES_READ: &str = "mod_files_read";
pub const MOD_FILES_WRITE: &str = "mod_files_write";

/// Only mod-file editing needs a privileged Lua module.
pub(crate) fn add(lua: &Lua, ctx: &Table, granted: &BTreeSet<String>) -> mlua::Result<()> {
    if !granted.contains(MOD_FILES_WRITE) {
        return Ok(());
    }
    let module = lua.create_table()?;
    crate::mod_action::add(lua, &module)?;
    ctx.set("unsafe", module)
}
