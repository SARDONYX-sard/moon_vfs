//! Access to the files of mods, scoped to one call: the mod whose context menu was opened, the
//! mod just installed, or every mod when the user runs the plugin's tool.

use std::{
    cell::{OnceCell, RefCell},
    collections::BTreeSet,
    rc::Rc,
};

use mlua::{Lua, Table};

use crate::api::bind::{self, MOD_FILE, Typed};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModTarget {
    pub name: String,
    pub files: Vec<String>,
}

/// Lists the mods of a tool's call, on the plugin thread and only when asked: a big instance
/// has some 100,000 files, too many to copy in the GUI for a tool that never looks.
pub type Listing = Box<dyn FnOnce() -> Vec<ModTarget> + Send>;

/// Which mods a call may reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// The mod of a `mod_action`.
    Target,
    /// The mod of an `installed` event.
    Installed,
    /// Every regular mod, in a `tool`.
    All,
}

impl Reach {
    pub(crate) const ALL: [Self; 3] = [Self::Target, Self::Installed, Self::All];

    /// The scope of `permissions.read` and `permissions.write`.
    pub const fn scope(self) -> &'static str {
        match self {
            Self::Target => "%TARGET_MOD%",
            Self::Installed => "%INSTALLED_MOD%",
            Self::All => "%ALL_MODS%",
        }
    }

    pub fn read(self) -> String {
        format!("read:{}", self.scope())
    }

    pub fn write(self) -> String {
        format!("write:{}", self.scope())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Replacement {
    pub from: String,
    pub to: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct FileEdit {
    pub from: String,
    pub to: String,
    pub replace: Vec<Replacement>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ModEdit {
    pub files: Vec<FileEdit>,
    pub success: String,
}

/// The edits of an `installed` event or a tool, by mod.
#[derive(Debug, PartialEq, Eq)]
pub struct EditBatch {
    pub mods: Vec<(String, Vec<FileEdit>)>,
    pub success: String,
}

struct Inner {
    reach: Reach,
    listing: RefCell<Option<Listing>>,
    mods: OnceCell<Vec<ModTarget>>,
    plan: RefCell<Option<EditBatch>>,
}

#[derive(Clone)]
pub(crate) struct Scope(Rc<Inner>);

impl Scope {
    pub(crate) fn new(reach: Reach, listing: Listing) -> Self {
        let listing = RefCell::new(Some(listing));
        Self(Rc::new(Inner { reach, listing, mods: OnceCell::new(), plan: RefCell::default() }))
    }

    pub(crate) fn one(reach: Reach, target: ModTarget) -> Self {
        Self::new(reach, Box::new(move || vec![target]))
    }

    pub(crate) fn take(&self) -> Option<EditBatch> {
        self.0.plan.borrow_mut().take()
    }

    fn mods(&self) -> &[ModTarget] {
        self.0.mods.get_or_init(|| self.0.listing.take().map(|list| list()).unwrap_or_default())
    }

    /// A function a plugin kept from an earlier call reaches nothing.
    fn check_current(&self, lua: &Lua) -> mlua::Result<()> {
        if lua.app_data_ref::<Self>().is_some_and(|current| Rc::ptr_eq(&current.0, &self.0)) {
            return Ok(());
        }
        Err(mlua::Error::runtime("the files of mods are only reachable during the call that got this ctx"))
    }

    fn submit(&self, lua: &Lua, plan: &Table, success: String) -> mlua::Result<()> {
        self.check_current(lua)?;
        if !(1..=50_000).contains(&plan.raw_len()) || self.0.plan.borrow().is_some() {
            return Err(mlua::Error::runtime("edit expects one nonempty plan of up to 50,000 files"));
        }

        let mut mods: Vec<(String, Vec<FileEdit>)> = Vec::new();
        for index in 1..=plan.raw_len() {
            let entry: Table = plan.raw_get(index)?;
            let name = self.mod_name(entry.raw_get("mod")?)?;
            let edit = file_edit(&entry)?;
            // Plans go through one mod after the other.
            match mods.last_mut().filter(|(last, _)| *last == name) {
                Some((_, files)) => files.push(edit),
                None => match mods.iter_mut().find(|(known, _)| *known == name) {
                    Some((_, files)) => files.push(edit),
                    None => mods.push((name, vec![edit])),
                },
            }
        }

        crate::testing::record_edit(lua, plan, &success);
        *self.0.plan.borrow_mut() = Some(EditBatch { mods, success });
        Ok(())
    }

    /// The mod an entry of a plan means: the only one of the call unless it names one.
    fn mod_name(&self, given: Option<String>) -> mlua::Result<String> {
        let mods = self.mods();
        match given {
            Some(name) if mods.iter().any(|m| m.name == name) => Ok(name),
            Some(name) => Err(mlua::Error::runtime(format!("edit: this call cannot reach the mod `{name}`"))),
            None if self.0.reach == Reach::All => Err(mlua::Error::runtime("edit: each entry needs its `mod`")),
            None => mods.first().map(|m| m.name.clone()).ok_or_else(|| mlua::Error::runtime("edit: no mod")),
        }
    }
}

/// `ctx.unsafe`, when the call reaches mods and the user allowed to change them.
pub(crate) fn add(lua: &Lua, ctx: &Table, granted: &BTreeSet<String>) -> mlua::Result<()> {
    let Some(scope) = lua.app_data_ref::<Scope>().map(|scope| scope.clone()) else { return Ok(()) };
    if !granted.contains(&scope.0.reach.write()) {
        return Ok(());
    }
    let files = lua.create_table()?;
    bind::function(lua, &files, "moon.ModFileAccess", "edit", move |lua, (plan, success): (Table, String)| {
        scope.submit(lua, &plan, success)
    })?;
    let module = lua.create_table()?;
    module.set("mod_files", files)?;
    ctx.set("unsafe", module)
}

/// `ctx.mods.find_files`: always there; `nil` where the call reaches no mod or may not read.
pub(crate) fn add_find(lua: &Lua, mods: &Table, granted: &BTreeSet<String>) -> mlua::Result<()> {
    let scope = lua.app_data_ref::<Scope>().map(|scope| scope.clone());
    let scope = scope.filter(|scope| granted.contains(&scope.0.reach.read()));
    bind::function(lua, mods, "moon.Mods", "find_files", move |lua, pattern: String| {
        let Some(scope) = &scope else { return Ok(None) };
        scope.check_current(lua)?;
        let pattern = moon_glob::Pattern::new(&pattern.replace('\\', "/")).map_err(mlua::Error::external)?;
        let mut found = Vec::new();
        for target in scope.mods() {
            for path in target.files.iter().filter(|path| pattern.matches(path)) {
                let file = lua.create_table()?;
                file.raw_set("mod", target.name.as_str())?;
                file.raw_set("path", path.as_str())?;
                found.push(Typed::<MOD_FILE>(file));
            }
        }
        Ok(Some(found))
    })
}

fn file_edit(entry: &Table) -> mlua::Result<FileEdit> {
    let from: String = entry.raw_get("from")?;
    let to = entry.raw_get::<Option<String>>("to")?.unwrap_or_else(|| from.clone());
    let mut replace = Vec::new();

    if let Some(rules) = entry.raw_get::<Option<Table>>("replace")? {
        if rules.raw_len() > 32 {
            return Err(mlua::Error::runtime("edit allows up to 32 replacements per file"));
        }

        for index in 1..=rules.raw_len() {
            let rule: Table = rules.raw_get(index)?;
            replace.push(Replacement { from: rule.raw_get("from")?, to: rule.raw_get("to")? });
        }
    }

    Ok(FileEdit { from, to, replace })
}
