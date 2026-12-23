//! Lua data to JSON: how a table a plugin declares (a game definition) reaches a front end
//! that knows its shape, without this crate knowing it too.

use mlua::Value as LuaValue;
use serde_json::{Map, Number, Value};

/// Nesting a declared table can have: deeper is a table that holds itself.
const MAX_DEPTH: usize = 32;

/// `value` as JSON. A table with a sequence part (`{ 1, 2 }`) is an array, any other table
/// an object with string keys; an empty table is an array (the lists outnumber the tables in
/// what plugins declare, and `{}` for an empty list is the common case). An integral float is
/// an integer: Lua 5.4 gives `1e3` as a float, which an integer field would refuse.
///
/// # Errors
/// Fails on a function or userdata, a key that is not a string in an object, a table
/// mixing a sequence and named keys, or nesting deeper than [`MAX_DEPTH`].
pub(crate) fn to_json(value: &LuaValue) -> mlua::Result<Value> {
    convert(value, 0)
}

fn convert(value: &LuaValue, depth: usize) -> mlua::Result<Value> {
    Ok(match value {
        LuaValue::Nil => Value::Null,
        LuaValue::Boolean(b) => Value::Bool(*b),
        LuaValue::Integer(n) => Value::from(*n),
        LuaValue::Number(n) if n.fract() == 0.0 && n.abs() < 9.0e15 => Value::from(*n as i64),
        LuaValue::Number(n) => Number::from_f64(*n).map_or(Value::Null, Value::Number),
        LuaValue::String(s) => Value::String(s.to_str()?.to_owned()),
        LuaValue::Table(t) => {
            if depth >= MAX_DEPTH {
                return Err(mlua::Error::runtime("table nested too deep (does it hold itself?)"));
            }
            let len = t.raw_len();
            let mut pairs = 0usize;
            let mut map = Map::new();
            for pair in t.pairs::<LuaValue, LuaValue>() {
                let (key, value) = pair?;
                pairs = pairs.saturating_add(1);
                if len == 0 {
                    let LuaValue::String(key) = key else {
                        return Err(mlua::Error::runtime("a table key that is not a string"));
                    };
                    map.insert(key.to_str()?.to_owned(), convert(&value, depth.saturating_add(1))?);
                }
            }
            if len == 0 {
                return Ok(if map.is_empty() { Value::Array(Vec::new()) } else { Value::Object(map) });
            }
            if pairs != len {
                return Err(mlua::Error::runtime("a table that is both a list and a record"));
            }
            let list = t.sequence_values::<LuaValue>().map(|v| convert(&v?, depth.saturating_add(1)));
            Value::Array(list.collect::<mlua::Result<_>>()?)
        }
        other => return Err(mlua::Error::runtime(format!("a {} cannot be data", other.type_name()))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(src: &str) -> mlua::Result<Value> {
        let lua = mlua::Lua::new();
        to_json(&lua.load(src).eval::<LuaValue>()?)
    }

    #[test]
    fn tables_become_arrays_or_objects() {
        let got = json(r#"{ id = "g", ids = { 1, 2e0 }, ratio = 0.5, none = {}, nested = { on = true } }"#).unwrap();
        assert_eq!(
            got,
            serde_json::json!({ "id": "g", "ids": [1, 2], "ratio": 0.5, "none": [], "nested": { "on": true } })
        );
    }

    #[test]
    fn code_and_odd_tables_are_refused() {
        assert!(json("{ f = function() end }").is_err());
        assert!(json(r#"{ 1, x = 2 }"#).is_err());
        assert!(json("{ [1.5] = 1 }").is_err());
        assert!(json("local t = {}; t.t = t; return t").is_err());
    }
}
