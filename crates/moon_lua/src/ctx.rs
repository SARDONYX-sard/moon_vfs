//! The `ctx` table a plugin function gets: the snapshot as Lua values, and the functions that
//! ask the host for something. Requests are collected as [`Effect`]s during the call and
//! handed to the GUI afterwards, which applies them through its usual edit path.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    rc::Rc,
};

use mlua::{Lua, Table};

use crate::{
    Message, Outcome,
    api::bind::{self, MOD, Typed},
    dialog::Asker,
    manifest::Values,
    permission::{Verb, allows},
    snapshot::{Mod, Run, Snapshot},
};

/// How bad a log line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

/// Something a plugin asked the host to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// A line for the log window.
    Log(Level, String),
    /// A short message for the status bar.
    Notify(String),
    /// Check or uncheck these mods of the open profile.
    SetEnabled(Vec<String>, bool),
}

/// The effects of the running call (Lua app data).
#[derive(Default)]
pub(crate) struct Effects(pub(crate) RefCell<Vec<Effect>>);

pub(crate) fn push(lua: &Lua, effect: Effect) {
    crate::testing::record(lua, &effect);
    if let Some(effects) = lua.app_data_ref::<Effects>() {
        effects.0.borrow_mut().push(effect);
    }
}

/// Show a line with a spinner now, not with the effects at the end of the call: it tells what
/// the user is waiting for. The effects so far go first, to keep the log in order.
fn busy(lua: &Lua, level: Level, text: String) {
    crate::testing::record(lua, &Effect::Log(level, text.clone()));
    let Some(asker) = lua.app_data_ref::<Asker>() else { return };
    let plugin = &asker.plugin;
    let effects = lua.app_data_ref::<Effects>().map(|e| e.0.take()).unwrap_or_default();
    if !effects.is_empty() {
        (asker.notify)(Message::Done(Outcome { plugin: plugin.clone(), effects, error: None }));
    }
    asker.busy.set(true);
    (asker.notify)(Message::Busy { plugin: plugin.clone(), line: Some((level, text)) });
}

/// `ctx` for one call.
pub(crate) fn build(lua: &Lua, snap: &Snapshot, settings: &Values, granted: &BTreeSet<String>) -> mlua::Result<Table> {
    let ctx = lua.create_table()?;
    let strings = |pairs: &[(&str, &str)]| -> mlua::Result<Table> {
        let t = lua.create_table()?;
        for (k, v) in pairs {
            t.set(*k, *v)?;
        }
        Ok(t)
    };
    let g = &snap.game;
    let game = strings(&[
        ("id", &g.id),
        ("name", &g.name),
        ("dir", &g.dir),
        ("data_dir", &g.data_dir),
        ("documents_dir", &g.documents_dir),
        ("saves_dir", &g.saves_dir),
    ])?;
    crate::game_files::add(lua, &game, g.data_dir.clone(), snap.game_files.clone())?;
    ctx.set("game", game)?;
    let i = &snap.instance;
    ctx.set(
        "instance",
        strings(&[
            ("name", &i.name),
            ("dir", &i.dir),
            ("mods_dir", &i.mods_dir),
            ("downloads_dir", &i.downloads_dir),
            ("overwrite_dir", &i.overwrite_dir),
        ])?,
    )?;
    let profile = strings(&[("name", &snap.profile.name), ("dir", &snap.profile.dir)])?;
    profile.set("local_inis", snap.profile.local_inis)?;
    profile.set("local_saves", snap.profile.local_saves)?;
    ctx.set("profile", profile)?;
    let mods = mods(lua, &Rc::new(snap.mods.clone()), snap.instance.mods_dir.clone())?;
    crate::mod_action::add_find(lua, &mods, granted)?;
    file_version(lua, &mods, snap)?;
    ctx.set("mods", mods)?;

    let values = lua.create_table()?;
    for (id, value) in settings {
        values.set(id.as_str(), value.to_lua(lua)?)?;
    }
    ctx.set("settings", values)?;

    let log = lua.create_table()?;
    for (name, level) in [("info", Level::Info), ("warn", Level::Warn), ("error", Level::Error)] {
        bind::function(lua, &log, "moon.Log", name, move |lua, (text, options): (String, Option<Table>)| {
            let spinner = options.map_or(Ok(None), |o| o.get::<Option<bool>>("spinner"))?;
            if spinner == Some(true) {
                busy(lua, level, text);
            } else {
                push(lua, Effect::Log(level, text));
            }
            Ok(())
        })?;
    }
    ctx.set("log", log)?;
    let ui = lua.create_table()?;
    bind::function(lua, &ui, "moon.Ui", "notify", |lua, text: String| {
        push(lua, Effect::Notify(text));
        Ok(())
    })?;
    crate::dialog::add(lua, &ui)?;
    crate::locale::add(lua, &ctx)?;
    crate::mod_action::add(lua, &ctx, granted)?;
    ctx.set("ui", ui)?;
    Ok(ctx)
}

fn mod_table(lua: &Lua, m: &Mod) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.set("name", m.name.as_str())?;
    t.set("enabled", m.enabled)?;
    t.set("priority", m.priority)?;
    t.set("version", m.version.as_str())?;
    t.set("nexus_id", m.nexus_id)?;
    t.set("kind", m.kind)?;
    Ok(t)
}

/// `ctx.mods`: `list()`, `get(name)`, `enabled(name)`, `set_enabled(names, on)`, `path(name)`.
fn mods(lua: &Lua, list: &Rc<Vec<Mod>>, mods_dir: String) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    let find = |list: &[Mod], name: &str| list.iter().position(|m| m.name.eq_ignore_ascii_case(name));
    let l = Rc::clone(list);
    bind::function(lua, &t, "moon.Mods", "list", move |lua, ()| {
        l.iter().map(|m| Ok(Typed::<MOD>(mod_table(lua, m)?))).collect::<mlua::Result<Vec<_>>>()
    })?;
    let l = Rc::clone(list);
    bind::function(lua, &t, "moon.Mods", "get", move |lua, name: String| {
        find(&l, &name).map(|i| Ok(Typed::<MOD>(mod_table(lua, &l[i])?))).transpose()
    })?;
    let l = Rc::clone(list);
    bind::function(lua, &t, "moon.Mods", "enabled", move |_, name: String| {
        Ok(find(&l, &name).is_some_and(|i| l[i].enabled))
    })?;
    let l = Rc::clone(list);
    bind::function(lua, &t, "moon.Mods", "set_enabled", move |lua, (names, on): (Vec<String>, bool)| {
        if let Some(missing) = names.iter().find(|n| find(&l, n).is_none()) {
            return Err(mlua::Error::runtime(format!("set_enabled: no mod `{missing}` in the profile")));
        }
        push(lua, Effect::SetEnabled(names, on));
        Ok(())
    })?;
    bind::function(lua, &t, "moon.Mods", "path", move |_, name: String| {
        let sep = if mods_dir.contains('\\') { '\\' } else { '/' };
        Ok(format!("{mods_dir}{sep}{name}"))
    })?;
    Ok(t)
}

/// `ctx.mods.file_version`: of the file the game would load, so from the overwrite folder, the
/// checked mods from the highest priority down, then the game.
fn file_version(lua: &Lua, mods: &Table, snap: &Snapshot) -> mlua::Result<()> {
    let mods_dir = Path::new(&snap.instance.mods_dir);
    let mut enabled: Vec<&Mod> = snap.mods.iter().filter(|m| m.enabled && m.kind == "regular").collect();
    enabled.sort_by_key(|m| std::cmp::Reverse(m.priority));
    let roots: Vec<PathBuf> = std::iter::once(PathBuf::from(&snap.instance.overwrite_dir))
        .chain(enabled.into_iter().map(|m| mods_dir.join(&m.name)))
        .chain([PathBuf::from(&snap.game.data_dir)])
        .collect();
    let fake = snap.file_versions.clone();
    bind::function(lua, mods, "moon.Mods", "file_version", move |_, path: String| {
        let path = crate::tree::clean(&path)?;
        Ok(match &fake {
            Some(versions) => versions.get(&path).cloned(),
            None => crate::file_version::first(roots.iter().cloned(), &path),
        })
    })
}

/// `run` of the run events: a table the plugin may change.
pub(crate) fn run_table(lua: &Lua, run: &Run) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.set("program", run.program.as_str())?;
    t.set("args", run.args.clone())?;
    let env = lua.create_table()?;
    for (k, v) in &run.env {
        env.set(k.as_str(), v.as_str())?;
    }
    t.set("env", env)?;
    t.set("cwd", run.cwd.as_str())?;
    t.set("path_redirects", run.path_redirects.clone())?;
    Ok(t)
}

/// The run after `before_run`: the program stays what the user chose, and so does what the
/// plugin changed without a grant. That is logged: the launch goes on, unlike the plugin meant.
pub(crate) fn read_run(lua: &Lua, t: &Table, before: &Run, granted: &BTreeSet<String>) -> mlua::Result<Run> {
    let env: BTreeMap<String, String> = t.get("env")?;
    let may = |verb, scope: &str, shown: &str| {
        let ok = allows(granted, verb, scope);
        if !ok {
            push(lua, Effect::Log(Level::Warn, format!("{shown} ignored: permission not granted")));
        }
        ok
    };
    let mut run = before.clone();
    let args = t.get("args")?;
    if args != run.args && may(Verb::Launch, "args", "run.args") {
        run.args = args;
    }
    // As maps: the order of the variables is not a change.
    if env != run.env.iter().cloned().collect() && may(Verb::Launch, "env", "run.env") {
        run.env = env.into_iter().collect();
    }
    let cwd = t.get("cwd")?;
    if cwd != run.cwd && may(Verb::Launch, "cwd", "run.cwd") {
        run.cwd = cwd;
    }
    let redirects: BTreeMap<String, String> = t.get("path_redirects")?;
    for (from, to) in &redirects {
        if before.path_redirects.get(from) != Some(to)
            && [from, to].iter().all(|path| may(Verb::Redirect, path, &format!("run.path_redirects: {path}")))
        {
            run.path_redirects.insert(from.clone(), to.clone());
        }
    }
    // Taking back another plugin's redirect changes the same path.
    for from in before.path_redirects.keys().filter(|from| !redirects.contains_key(*from)) {
        if may(Verb::Redirect, from, &format!("run.path_redirects: {from}")) {
            run.path_redirects.remove(from);
        }
    }
    Ok(run)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctx_reads_the_snapshot_and_collects_effects() {
        let lua = Lua::new();
        lua.set_app_data(Effects::default());
        let snap = Snapshot {
            mods: vec![Mod { name: "SkyUI".into(), enabled: true, kind: "regular", ..Mod::default() }],
            ..Snapshot::default()
        };
        let ctx = build(&lua, &snap, &Values::new(), &BTreeSet::new()).unwrap();
        lua.globals().set("ctx", ctx).unwrap();
        let n: i64 = lua
            .load(
                r#"
                ctx.log.info("hi")
                ctx.mods.set_enabled({ "skyui" }, false)
                return #ctx.mods.list() + (ctx.mods.enabled("SKYUI") and 10 or 0)
                "#,
            )
            .eval()
            .unwrap();
        assert_eq!(n, 11);
        let effects = lua.app_data_ref::<Effects>().unwrap().0.borrow().clone();
        assert_eq!(effects, [Effect::Log(Level::Info, "hi".into()), Effect::SetEnabled(vec!["skyui".into()], false)]);
        assert!(lua.load(r#"ctx.mods.set_enabled({ "nope" }, true)"#).exec().is_err());
    }

    #[test]
    fn before_run_takes_only_granted_changes() {
        let lua = Lua::new();
        lua.set_app_data(Effects::default());
        let redirects = BTreeMap::from([("%PROFILE%/other".to_owned(), "%PROFILE%/x".to_owned())]);
        let run = Run {
            program: "game.exe".into(),
            args: vec!["-a".into()],
            env: vec![("B".into(), "2".into()), ("A".into(), "1".into())],
            path_redirects: redirects.clone(),
            ..Run::default()
        };
        let t = run_table(&lua, &run).unwrap();
        lua.globals().set("run", &t).unwrap();
        // Left alone, nothing is refused (whatever the order of the variables).
        assert_eq!(read_run(&lua, &t, &run, &BTreeSet::new()).unwrap(), run);
        assert!(lua.app_data_ref::<Effects>().unwrap().0.borrow().is_empty());
        lua.load(
            r#"run.program = "evil.exe"; run.args[#run.args + 1] = "-b"; run.env.X = "1"; run.cwd = "C:/"
            run.path_redirects = { ["%PROFILE%/a"] = "%PROFILE%/b", ["%PROFILE%/a/"] = "%OVERWRITE%/b/" }"#,
        )
        .exec()
        .unwrap();
        let logged = || std::mem::take(&mut *lua.app_data_ref::<Effects>().unwrap().0.borrow_mut()).len();
        // Without a grant nothing changes, and each attempt is logged.
        assert_eq!(read_run(&lua, &t, &run, &BTreeSet::new()).unwrap(), run);
        assert_eq!(logged(), 6);
        let granted = ["launch:args", "launch:env", "redirect:%PROFILE%/a", "redirect:%PROFILE%/b"];
        let after = read_run(&lua, &t, &run, &granted.map(str::to_owned).into()).unwrap();
        // The folder redirect, the folder and the other plugin's redirect stay out of reach.
        assert_eq!(logged(), 3);
        assert_eq!(after.cwd, "");
        let mut expected = redirects;
        expected.insert("%PROFILE%/a".into(), "%PROFILE%/b".into());
        assert_eq!(after.path_redirects, expected);
        assert_eq!(after.program, "game.exe");
        assert_eq!(after.args, ["-a", "-b"]);
        let env = [("A", "1"), ("B", "2"), ("X", "1")].map(|(k, v)| (k.to_owned(), v.to_owned()));
        assert_eq!(after.env, env);
    }
}
