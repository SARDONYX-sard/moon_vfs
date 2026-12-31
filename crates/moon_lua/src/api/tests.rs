use std::collections::BTreeSet;

use mlua::{Lua, Table, Value};

use super::{bind::Record, *};
use crate::{
    Event, Run, ctx,
    manifest::Values,
    mod_action::{Reach, Scope},
    snapshot::{Mod, Snapshot},
};

fn records() -> Vec<Record> {
    let records = bind::record();
    assert!(!records.is_empty(), "the API could not be built");
    records
}

#[test]
fn every_binding_has_prose_and_the_other_way() {
    let records = records();
    for r in &records {
        let f = funcs().iter().find(|f| f.class == r.class && f.name == r.name);
        let f = f.unwrap_or_else(|| panic!("{}.{}: add it to api/funcs.rs", r.class, r.name));
        assert_eq!(f.params.len(), r.params.len(), "{}.{}: one name per argument", r.class, r.name);
        assert!(f.returns.is_empty() || f.returns.len() == r.returns.len(), "{}.{}: returns", r.class, r.name);
        let shaped = f.params.iter().zip(&r.params).chain(f.returns.iter().zip(&r.returns));
        for (prop, derived) in shaped.filter(|(p, _)| !p.ty.is_empty()) {
            // A written type only where the binding cannot tell: elsewhere it would drift.
            assert!(
                ["table", "any", "function"].iter().any(|bare| derived.contains(bare))
                    // A string narrowed to the texts the binding accepts.
                    || (derived == "string" && prop.ty.split('|').all(|t| t.starts_with('"') && t.ends_with('"'))),
                "{}.{}: `{}` comes from the binding ({derived}); leave its type empty",
                r.class,
                r.name,
                prop.name
            );
        }
    }
    for f in funcs() {
        assert!(
            records.iter().any(|r| r.class == f.class && r.name == f.name),
            "{}.{}: no binding has this name",
            f.class,
            f.name
        );
    }
}

/// The class a field of class `class` holds (`moon.Mods` for `ctx.mods`).
fn field_class(class: &str, name: &str) -> String {
    let class = classes().iter().find(|c| c.name == class).unwrap();
    class.fields.iter().find(|f| f.name == name).map_or_else(String::new, |f| f.ty.trim_end_matches('?').to_owned())
}

/// Every function in `t` (of class `class`) and the tables below it went through `bind`.
fn all_bound(class: &str, path: &str, t: &Table, records: &[Record]) {
    for pair in t.pairs::<String, Value>() {
        let (key, value) = pair.unwrap();
        match value {
            Value::Function(_) => assert!(
                records.iter().any(|r| r.class == class && r.name == key),
                "{path}.{key}: register it with api::bind::function"
            ),
            Value::Table(inner) => {
                let inner_class = field_class(class, &key);
                if classes().iter().any(|c| c.name == inner_class) {
                    all_bound(&inner_class, &format!("{path}.{key}"), &inner, records);
                }
            }
            _ => {}
        }
    }
}

#[test]
fn every_function_in_ctx_went_through_bind() {
    let lua = Lua::new();
    lua.set_app_data(Scope::new(Reach::Target, Box::new(Vec::new)));
    let all: BTreeSet<String> = [crate::permission::WRITE_TARGET_MOD.to_owned()].into();
    let ctx = ctx::build(&lua, &Snapshot::default(), &Values::new(), &all).unwrap();
    assert!(ctx.get::<Table>("unsafe").is_ok(), "the permission is granted: ctx.unsafe is there");
    all_bound("moon.Ctx", "ctx", &ctx, &records());
}

/// The Lua type name the first part of a definition type stands for.
fn lua_type(ty: &str) -> &'static str {
    let first = ty.trim_start_matches('(').split(['|', '?']).next().unwrap_or("");
    match first {
        _ if first.ends_with("[]") || first.starts_with("table") => "table",
        "string" | "\"regular\"" => "string",
        "boolean" => "boolean",
        "integer" => "integer",
        "number" => "number",
        _ => "table",
    }
}

/// The class fields of `class` match the keys and value types of `t`.
fn same_fields(class: &str, t: &Table) {
    let class = classes().iter().find(|c| c.name == class).unwrap();
    // Functions are described in funcs.rs, not as fields.
    let mut keys: Vec<String> =
        t.pairs::<String, Value>().map(Result::unwrap).filter(|(_, v)| !v.is_function()).map(|(k, _)| k).collect();
    keys.sort();
    let mut described: Vec<&str> = class.fields.iter().map(|f| f.name).collect();
    described.sort_unstable();
    assert_eq!(keys, described, "{}", class.name);
    for f in class.fields {
        let value: Value = t.get(f.name).unwrap();
        assert_eq!(value.type_name(), lua_type(f.ty), "{}.{}", class.name, f.name);
    }
}

#[test]
fn the_classes_of_ctx_match_what_ctx_holds() {
    let lua = Lua::new();
    let snap = Snapshot {
        mods: vec![Mod { name: "M".into(), nexus_id: Some(1), kind: "regular", ..Mod::default() }],
        ..Snapshot::default()
    };
    let ctx = ctx::build(&lua, &snap, &Values::new(), &BTreeSet::new()).unwrap();
    for (key, class) in [("game", "moon.Game"), ("instance", "moon.Instance"), ("profile", "moon.Profile")] {
        same_fields(class, &ctx.get(key).unwrap());
    }
    lua.globals().set("ctx", &ctx).unwrap();
    let list: Table = lua.load("return ctx.mods.list()").eval().unwrap();
    same_fields("moon.Mod", &list.get(1).unwrap());
    same_fields("moon.Run", &ctx::run_table(&lua, &Run::default()).unwrap());
}

#[test]
fn the_events_class_lists_every_event() {
    let events = [
        Event::InstanceOpened,
        Event::ProfileChanged { old: String::new(), new: String::new() },
        Event::Installed { name: String::new(), files: Vec::new() },
        Event::ModToggled { names: Vec::new(), enabled: true },
        Event::AfterRun { run: Run::default(), exit_code: None },
        Event::Started { run: Run::default(), pid: 1 },
    ];
    let mut names: Vec<&str> = events.iter().map(Event::name).chain(["before_run"]).collect();
    names.sort_unstable();
    let class = classes().iter().find(|c| c.name == "moon.Events").unwrap();
    let mut described: Vec<&str> = class.fields.iter().map(|f| f.name).collect();
    described.sort_unstable();
    assert_eq!(names, described);
}

#[test]
fn every_function_has_an_example_that_parses() {
    let lua = Lua::new();
    for f in funcs() {
        assert!(!f.example.is_empty() && !f.summary.is_empty(), "{}.{}", f.class, f.name);
        let chunk = lua.load(f.example).set_name(format!("{}.{}", f.class, f.name));
        assert!(chunk.into_function().is_ok(), "{}.{}: the example does not parse", f.class, f.name);
        assert!(classes().iter().any(|c| c.name == f.class), "{}: no such class", f.class);
    }
}

/// The definitions in `examples/plugins/types` follow the API; `cargo xtask lua-types`
/// writes them again. The version line is left out: a release bumps it.
#[test]
fn the_example_definitions_are_current() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/types/moon.lua");
    let on_disk = std::fs::read_to_string(file).unwrap_or_default();
    let skip_stamp = |s: &str| s.lines().filter(|l| !l.starts_with("-- moon_vfs ")).collect::<Vec<_>>().join("\n");
    assert!(skip_stamp(&on_disk) == skip_stamp(&luals()), "stale: run `cargo xtask lua-types`");
}
