//! Every plugin API function is registered through [`function`] or [`method`]. Their Lua
//! types come from the Rust signature ([`LuaTy`]), so the definitions cannot claim another
//! argument or return type than the binding has; only the prose is written by hand
//! (`funcs.rs`).
//!
//! To list the API, [`record`] builds a `ctx` and the userdata once with recording on: what
//! got registered is the API.

use std::cell::RefCell;

use mlua::{FromLuaMulti, IntoLua, IntoLuaMulti, Lua, Table, UserData, UserDataMethods};

/// The Lua type of a Rust value crossing into or out of a plugin.
pub(crate) trait LuaTy {
    fn ty() -> String;
}

macro_rules! lua_ty {
    ($($t:ty => $name:literal),* $(,)?) => {
        $(impl LuaTy for $t {
            fn ty() -> String {
                $name.to_owned()
            }
        })*
    };
}

lua_ty! {
    String => "string",
    bool => "boolean",
    usize => "integer",
    u32 => "integer",
    i64 => "integer",
    u64 => "integer",
    f64 => "number",
    // Shapes the Rust type does not tell: the definition gives them (see `funcs.rs`).
    Table => "table",
    mlua::Function => "function",
    mlua::Value => "any",
}

impl<T: LuaTy> LuaTy for Vec<T> {
    fn ty() -> String {
        format!("{}[]", T::ty())
    }
}

impl<T: LuaTy> LuaTy for Option<T> {
    fn ty() -> String {
        let inner = T::ty();
        if inner.contains('|') { format!("({inner})?") } else { format!("{inner}?") }
    }
}

/// The types of all arguments or all return values: one for a plain type, one per element
/// for a tuple, none for `()`.
pub(crate) trait LuaTys {
    fn tys() -> Vec<String>;
}

impl<T: LuaTy> LuaTys for T {
    fn tys() -> Vec<String> {
        vec![T::ty()]
    }
}

impl LuaTys for () {
    fn tys() -> Vec<String> {
        Vec::new()
    }
}

macro_rules! lua_tys_tuple {
    ($($t:ident),+) => {
        impl<$($t: LuaTy),+> LuaTys for ($($t,)+) {
            fn tys() -> Vec<String> {
                vec![$($t::ty()),+]
            }
        }
    };
}
lua_tys_tuple!(A);
lua_tys_tuple!(A, B);
lua_tys_tuple!(A, B, C);

/// A Lua table that is a known class (`moon.Mod`): typed where a bare [`Table`] is not.
pub(crate) struct Typed<const N: usize>(pub Table);

/// The class names [`Typed`] can carry.
pub(crate) const MOD: usize = 0;
pub(crate) const MOD_FILE: usize = 1;
const TYPED_NAMES: [&str; 2] = ["moon.Mod", "moon.ModFile"];

impl<const N: usize> LuaTy for Typed<N> {
    fn ty() -> String {
        TYPED_NAMES[N].to_owned()
    }
}

impl<const N: usize> IntoLua for Typed<N> {
    fn into_lua(self, lua: &Lua) -> mlua::Result<mlua::Value> {
        self.0.into_lua(lua)
    }
}

/// One registered function: where, and its types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Record {
    pub class: &'static str,
    pub name: &'static str,
    pub method: bool,
    pub params: Vec<String>,
    pub returns: Vec<String>,
}

thread_local! {
    /// On while [`record`] runs.
    static RECORDS: RefCell<Option<Vec<Record>>> = const { RefCell::new(None) };
}

fn note<A: LuaTys, R: LuaTys>(class: &'static str, name: &'static str, method: bool) {
    RECORDS.with_borrow_mut(|r| {
        if let Some(r) = r {
            r.push(Record { class, name, method, params: A::tys(), returns: R::tys() });
        }
    });
}

/// Set `t[name]` to `f`, a function of class `class` (`moon.Mods`).
///
/// # Errors
/// As [`Lua::create_function`].
pub(crate) fn function<A, R, F>(lua: &Lua, t: &Table, class: &'static str, name: &'static str, f: F) -> mlua::Result<()>
where
    A: FromLuaMulti + LuaTys,
    R: IntoLuaMulti + LuaTys,
    F: Fn(&Lua, A) -> mlua::Result<R> + 'static,
{
    note::<A, R>(class, name, false);
    t.set(name, lua.create_function(f)?)
}

/// Add method `name` (called with `:`) to userdata `T` of class `class`.
pub(crate) fn method<T, M, A, R, F>(methods: &mut M, class: &'static str, name: &'static str, f: F)
where
    T: UserData,
    M: UserDataMethods<T>,
    A: FromLuaMulti + LuaTys,
    R: IntoLuaMulti + LuaTys,
    F: Fn(&Lua, &T, A) -> mlua::Result<R> + 'static,
{
    note::<A, R>(class, name, true);
    methods.add_method(name, f);
}

/// [`method`] that changes the userdata.
pub(crate) fn method_mut<T, M, A, R, F>(methods: &mut M, class: &'static str, name: &'static str, f: F)
where
    T: UserData,
    M: UserDataMethods<T>,
    A: FromLuaMulti + LuaTys,
    R: IntoLuaMulti + LuaTys,
    F: FnMut(&Lua, &mut T, A) -> mlua::Result<R> + 'static,
{
    note::<A, R>(class, name, true);
    methods.add_method_mut(name, f);
}

/// Register everything once and return what was registered, in order.
pub(crate) fn record() -> Vec<Record> {
    RECORDS.with_borrow_mut(|r| *r = Some(Vec::new()));
    let built = (|| -> mlua::Result<()> {
        let lua = Lua::new();
        lua.set_app_data(crate::mod_action::Scope::new(crate::mod_action::Reach::Target, Box::new(Vec::new)));
        // The permission with a module granted: it is part of the API.
        let all = [crate::permission::WRITE_TARGET_MOD.to_owned()].into();
        crate::ctx::build(&lua, &crate::Snapshot::default(), &crate::Values::new(), &all)?;
        // The userdata types register their methods when the first value is made.
        let tree = crate::tree::Tree::new(&["a/b".to_owned()]);
        lua.globals().set("tree", crate::tree::userdata(&lua, &tree)?)?;
        lua.load("tree:find('a')").exec()?;
        let cases = lua.create_table()?;
        crate::testing::module(&lua, &cases, &std::rc::Rc::default(), &std::rc::Rc::default()).map(drop)
    })();
    let records = RECORDS.with_borrow_mut(Option::take).unwrap_or_default();
    built.map(|()| records).unwrap_or_default()
}
