//! `moon_vfs --test-plugin <dir>`: run a plugin's `tests/*.lua` without the GUI or a game.
//!
//! Tests run in the plugin's own sandbox with the time budget. `require("init")` gives the
//! plugin's table (LuaLS follows it to `init.lua`, types included), `require("moon.test")`
//! [`module`]:
//!
//! - `t.case(name, fn)`, `t.eq(actual, expected, message?)` (tables compared deeply),
//!   `t.ok(value, message?)`
//! - `t.ctx(spec?)`: a real `ctx` over a made-up instance. Nothing it asks for is done:
//!   `ctx.calls` lists it (`{ "notify", text }`, `{ "set_enabled", names, on }`,
//!   `{ "log", level, text }`, `{ "ask", title }`, `{ "edit", plan, success }`); dialogs take
//!   `spec.answers` in order.
//! - `t.tree(files)`: an installer's tree; `t.run(spec?)`: a run table.

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, VecDeque},
    fmt::Write as _,
    path::Path,
    rc::Rc,
};

use mlua::{Function, Lua, Table, Value as LuaValue};

use crate::{
    Answer, AskKind, Effect, Level, Message,
    api::bind,
    ctx::{self, Effects},
    dialog::Asker,
    locale::{Locales, Tr},
    manifest::{Info, Value, Values},
    mod_action::{ModTarget, Reach, Scope},
    sandbox,
    snapshot::{Game, Instance, Mod, Profile, Snapshot},
    tree::Tree,
};

/// How a test run went.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    pub passed: usize,
    pub failed: usize,
    /// `ok` / `FAILED` lines, then the counts.
    pub report: String,
}

/// The `calls` table of the newest `t.ctx` (Lua app data): where effects are recorded.
pub(crate) struct Recorder(pub(crate) Table);

/// Record `effect` in the test's `ctx.calls`, if a test runs.
pub(crate) fn record(lua: &Lua, effect: &Effect) {
    let Some(calls) = lua.app_data_ref::<Recorder>().map(|r| r.0.clone()) else { return };
    let row = match effect {
        Effect::Log(level, text) => {
            let level = match level {
                Level::Info => "info",
                Level::Warn => "warn",
                Level::Error => "error",
            };
            lua.create_sequence_from(["log", level, text.as_str()])
        }
        Effect::Notify(text) => lua.create_sequence_from(["notify", text.as_str()]),
        Effect::SetEnabled(names, on) => (|| {
            let t = lua.create_table()?;
            t.push("set_enabled")?;
            t.push(names.clone())?;
            t.push(*on)?;
            Ok(t)
        })(),
    };
    if let Ok(row) = row {
        let _ = calls.push(row);
    }
}

/// Record a plan of `ctx.unsafe.mod_files.edit`, as the plugin gave it.
pub(crate) fn record_edit(lua: &Lua, plan: &Table, success: &str) {
    let Some(calls) = lua.app_data_ref::<Recorder>().map(|r| r.0.clone()) else { return };
    let row = lua.create_table().and_then(|row| {
        row.push("edit")?;
        row.push(plan)?;
        row.push(success)?;
        Ok(row)
    });
    if let Ok(row) = row {
        let _ = calls.push(row);
    }
}

/// Run every `tests/*.lua` of the plugin in `dir`.
pub fn run(dir: &Path) -> Summary {
    let mut summary = Summary::default();
    let folder = dir.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let mut files: Vec<_> = std::fs::read_dir(dir.join("tests"))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "lua"))
        .collect();
    files.sort();
    if files.is_empty() {
        let _ = writeln!(summary.report, "no tests: {} has no tests/*.lua", dir.display());
    }
    for file in files {
        let name = file.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        match run_file(dir, &folder, &file) {
            Ok(cases) => {
                for (case, error) in cases {
                    match error {
                        None => {
                            summary.passed = summary.passed.saturating_add(1);
                            let _ = writeln!(summary.report, "ok      {name}: {case}");
                        }
                        Some(e) => {
                            summary.failed = summary.failed.saturating_add(1);
                            let _ = writeln!(summary.report, "FAILED  {name}: {case}\n{}", indent(&e));
                        }
                    }
                }
            }
            Err(e) => {
                summary.failed = summary.failed.saturating_add(1);
                let _ = writeln!(summary.report, "FAILED  {name}: could not run\n{}", indent(&e.to_string()));
            }
        }
    }
    let _ = writeln!(summary.report, "\n{} passed, {} failed", summary.passed, summary.failed);
    summary
}

/// Run every plugin under `dir`. A plugin without test cases fails the batch.
pub fn run_all(dir: &Path) -> Summary {
    let mut batch = Summary::default();
    let plugins = crate::host::folders(dir);
    if plugins.is_empty() {
        let _ = writeln!(batch.report, "no plugins: {} has no plugin folders", dir.display());
    }

    for (name, path) in plugins {
        let summary = run(&path);
        let _ = writeln!(batch.report, "{name}\n{}", summary.report);
        batch.passed = batch.passed.saturating_add(summary.passed);
        batch.failed = batch.failed.saturating_add(summary.failed);

        if summary.passed == 0 && summary.failed == 0 {
            let _ = writeln!(batch.report, "FAILED  {name}: no test cases\n");
            batch.failed = batch.failed.saturating_add(1);
        }
    }

    let _ = writeln!(batch.report, "Lua tests: {} passed, {} failed", batch.passed, batch.failed);
    batch
}

fn indent(text: &str) -> String {
    text.lines().map(|l| format!("        {l}")).collect::<Vec<_>>().join("\n")
}

/// The cases of one test file, each with its error.
fn run_file(dir: &Path, folder: &str, file: &Path) -> mlua::Result<Vec<(String, Option<String>)>> {
    let lua = sandbox::new_state(dir)?;
    let (_, info) = crate::compat::load(&lua, dir, folder)?;
    let info = Rc::new(info);
    let cases = lua.create_table()?;
    let locales = Rc::new(Locales::load(dir).map_err(mlua::Error::runtime)?);
    let t = module(&lua, &cases, &info, &locales)?;
    // `require("moon.test")` beside the plugin's own modules.
    let wrap: Function = lua
        .load("local t, inner = ...; return function(name) if name == 'moon.test' then return t end return inner(name) end")
        .into_function()?;
    lua.globals().set("require", wrap.call::<Function>((t, lua.globals().get::<Function>("require")?))?)?;

    let source = std::fs::read_to_string(file).map_err(mlua::Error::external)?;
    let name = file.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    sandbox::timed(&lua, || lua.load(source).set_name(format!("@{folder}/tests/{name}")).exec())?;

    let mut out = Vec::new();
    for pair in cases.sequence_values::<Table>() {
        let case = pair?;
        let (title, f): (String, Function) = (case.get(1)?, case.get(2)?);
        lua.set_app_data(Effects::default());
        let result = sandbox::timed(&lua, || f.call::<()>(()));
        lua.remove_app_data::<Recorder>();
        lua.remove_app_data::<Asker>();
        lua.remove_app_data::<Scope>();
        lua.remove_app_data::<Tr>();
        out.push((title, result.err().map(|e| e.to_string())));
    }
    Ok(out)
}

/// The `moon.test` module.
pub(crate) fn module(lua: &Lua, cases: &Table, info: &Rc<Info>, locales: &Rc<Locales>) -> mlua::Result<Table> {
    const CLASS: &str = "moon.Test";
    let t = lua.create_table()?;
    let list = cases.clone();
    bind::function(lua, &t, CLASS, "case", move |lua, (name, f): (String, Function)| {
        list.push(lua.create_sequence_from([LuaValue::String(lua.create_string(name)?), LuaValue::Function(f)])?)
    })?;
    bind::function(lua, &t, CLASS, "eq", |_, (actual, expected, message): (LuaValue, LuaValue, Option<String>)| {
        if same(&actual, &expected) {
            return Ok(());
        }
        let what = message.map(|m| format!("{m}: ")).unwrap_or_default();
        Err(mlua::Error::runtime(format!("{what}expected {}, got {}", show(&expected), show(&actual))))
    })?;
    bind::function(lua, &t, CLASS, "ok", |_, (value, message): (LuaValue, Option<String>)| {
        if matches!(value, LuaValue::Nil | LuaValue::Boolean(false)) {
            Err(mlua::Error::runtime(message.unwrap_or_else(|| "expected a true value".into())))
        } else {
            Ok(())
        }
    })?;
    let (info, locales) = (Rc::clone(info), Rc::clone(locales));
    bind::function(lua, &t, CLASS, "ctx", move |lua, spec: Option<Table>| fake_ctx(lua, &info, &locales, spec))?;
    bind::function(lua, &t, CLASS, "tree", |_, files: Vec<String>| Ok(Tree::new(&files)))?;
    bind::function(lua, &t, CLASS, "run", |lua, spec: Option<Table>| {
        let run = ctx::run_table(lua, &crate::Run { program: "game.exe".into(), ..crate::Run::default() })?;
        if let Some(spec) = spec {
            for pair in spec.pairs::<LuaValue, LuaValue>() {
                let (k, v) = pair?;
                run.set(k, v)?;
            }
        }
        Ok(run)
    })?;
    Ok(t)
}

/// `t.ctx(spec)`: a `ctx` over the instance `spec` describes, recording what it asks for.
fn fake_ctx(lua: &Lua, info: &Info, locales: &Rc<Locales>, spec: Option<Table>) -> mlua::Result<Table> {
    let spec = match spec {
        Some(s) => s,
        None => lua.create_table()?,
    };
    let text = |t: &Option<Table>, key: &str, default: &str| -> mlua::Result<String> {
        Ok(match t {
            Some(t) => t.get::<Option<String>>(key)?.unwrap_or_else(|| default.to_owned()),
            None => default.to_owned(),
        })
    };
    let game: Option<Table> = spec.get("game")?;
    let first_game = info.games.first().map_or("test", String::as_str);
    let instance: Option<Table> = spec.get("instance")?;
    let profile: Option<Table> = spec.get("profile")?;
    let mut mods = Vec::new();
    let mut targets = Vec::new();
    for (priority, m) in spec.get::<Option<Vec<LuaValue>>>("mods")?.unwrap_or_default().into_iter().enumerate() {
        let one = match m {
            LuaValue::String(name) => Mod { name: name.to_str()?.to_owned(), enabled: true, ..Mod::default() },
            LuaValue::Table(t) => {
                let name: String = t.get("name")?;
                let files = t.get::<Option<Vec<String>>>("files")?.unwrap_or_default();
                targets.push(ModTarget { name: name.clone(), files });
                Mod {
                    name,
                    enabled: t.get::<Option<bool>>("enabled")?.unwrap_or(true),
                    version: t.get::<Option<String>>("version")?.unwrap_or_default(),
                    nexus_id: t.get("nexus_id")?,
                    ..Mod::default()
                }
            }
            other => return Err(mlua::Error::runtime(format!("mods: a name or a table, not a {}", other.type_name()))),
        };
        mods.push(Mod { priority, kind: "regular", ..one });
    }
    let snap = Snapshot {
        game: Game {
            id: text(&game, "id", first_game)?,
            name: text(&game, "name", "Test game")?,
            dir: text(&game, "dir", "C:/Games/Test")?,
            data_dir: text(&game, "data_dir", "C:/Games/Test")?,
            documents_dir: text(&game, "documents_dir", "")?,
            saves_dir: text(&game, "saves_dir", "")?,
        },
        instance: Instance {
            name: text(&instance, "name", "Test")?,
            dir: text(&instance, "dir", "C:/moon/Test")?,
            mods_dir: text(&instance, "mods_dir", "C:/moon/Test/mods")?,
            downloads_dir: text(&instance, "downloads_dir", "C:/moon/Test/downloads")?,
            overwrite_dir: text(&instance, "overwrite_dir", "C:/moon/Test/overwrite")?,
        },
        profile: Profile {
            name: text(&profile, "name", "Default")?,
            dir: text(&profile, "dir", "C:/moon/Test/profiles/Default")?,
            local_inis: false,
            local_saves: false,
        },
        mods,
        game_files: Some(spec.get::<Option<Vec<String>>>("game_files")?.unwrap_or_default()),
        file_versions: Some(spec.get::<Option<_>>("file_versions")?.unwrap_or_default()),
        lang: spec.get::<Option<String>>("lang")?.unwrap_or_else(|| "en".to_owned()),
    };
    lua.set_app_data(Tr { lang: snap.lang.clone(), locales: Rc::clone(locales) });
    let mut given = Values::new();
    if let Some(settings) = spec.get::<Option<Table>>("settings")? {
        for pair in settings.pairs::<String, LuaValue>() {
            let (k, v) = pair?;
            if let Some(v) = Value::from_lua(&v) {
                given.insert(k, v);
            }
        }
    }
    // A test grants what it names; the plugin must also ask for it, as in the app.
    let named: BTreeSet<String> = crate::permission::from_table(spec.get("permissions")?)?.into_iter().collect();
    let granted = info.permissions.iter().filter(|p| named.contains(*p)).cloned().collect();
    // As in the app: the mod just installed in `installed`, every mod in a tool.
    let scope = match spec.get::<Option<String>>("installed")? {
        Some(name) => {
            targets.retain(|t| t.name == name);
            Scope::new(Reach::Installed, Box::new(move || targets))
        }
        None => Scope::new(Reach::All, Box::new(move || targets)),
    };
    lua.set_app_data(scope);
    let ctx = ctx::build(lua, &snap, &info.settings_with(&given), &granted)?;
    let calls = lua.create_table()?;
    ctx.set("calls", &calls)?;
    lua.set_app_data(Recorder(calls.clone()));
    let answers: VecDeque<LuaValue> = spec.get::<Option<Vec<LuaValue>>>("answers")?.unwrap_or_default().into();
    let answers = RefCell::new(answers);
    let notify = move |message: Message| {
        let Message::Ask(ask) = message else { return };
        let _ = calls.push(vec!["ask".to_owned(), ask.title.clone()]);
        let given = answers.borrow_mut().pop_front().unwrap_or(LuaValue::Nil);
        let answer = match (&ask.kind, given) {
            (_, LuaValue::Nil | LuaValue::Boolean(false)) => None,
            (AskKind::Fields(_), LuaValue::Table(t)) => Some(Answer::Values(
                t.pairs::<String, LuaValue>()
                    .filter_map(Result::ok)
                    .filter_map(|(k, v)| Some((k, Value::from_lua(&v)?)))
                    .collect(),
            )),
            (AskKind::Confirm(_), LuaValue::Boolean(true)) => Some(Answer::Yes),
            (AskKind::Choose { .. }, LuaValue::Integer(i)) if i >= 1 => {
                usize::try_from(i.saturating_sub(1)).ok().map(Answer::Choice)
            }
            _ => None,
        };
        ask.answer(answer);
    };
    lua.set_app_data(Asker { plugin: info.id.clone(), notify: Rc::new(notify), busy: Cell::default() });
    Ok(ctx)
}

/// Equal values; tables by content, deeply.
fn same(a: &LuaValue, b: &LuaValue) -> bool {
    match (a, b) {
        (LuaValue::Table(x), LuaValue::Table(y)) => {
            let keys = |t: &Table| t.pairs::<LuaValue, LuaValue>().filter_map(Result::ok).count();
            keys(x) == keys(y)
                && x.pairs::<LuaValue, LuaValue>()
                    .filter_map(Result::ok)
                    .all(|(k, v)| y.get::<LuaValue>(k).is_ok_and(|w| same(&v, &w)))
        }
        (LuaValue::Integer(i), LuaValue::Number(n)) | (LuaValue::Number(n), LuaValue::Integer(i)) => *i as f64 == *n,
        _ => a == b,
    }
}

/// A value as Lua source, for failure messages.
fn show(v: &LuaValue) -> String {
    match v {
        LuaValue::String(s) => format!("{:?}", s.to_string_lossy()),
        LuaValue::Table(t) => {
            let items: Vec<String> = t
                .pairs::<LuaValue, LuaValue>()
                .filter_map(Result::ok)
                .map(|(k, v)| match k {
                    LuaValue::Integer(_) => show(&v),
                    k => format!("{} = {}", k.to_string().unwrap_or_default(), show(&v)),
                })
                .collect();
            format!("{{ {} }}", items.join(", "))
        }
        other => other.to_string().unwrap_or_else(|_| other.type_name().to_owned()),
    }
}
