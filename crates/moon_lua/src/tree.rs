//! The `tree` an installer plugin gets: the archive's files as paths it can move, rename and
//! drop. Nothing on disk changes while the plugin runs; what it leaves becomes a list of
//! moves the install applies afterwards (as the FOMOD installer's plan is).

use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, MetaMethod, UserData, UserDataMethods, Value};

use crate::api::bind::{self, LuaTy};

/// One archive file: where it is in the archive, and where it goes (`None`: dropped).
#[derive(Debug, Clone)]
struct File {
    from: String,
    to: Option<String>,
}

/// The files of one install, shared by the tree and its entries.
#[derive(Debug, Clone)]
pub(crate) struct Tree {
    files: Rc<RefCell<Vec<File>>>,
}

/// A file or a folder of a [`Tree`], by its current path.
#[derive(Debug, Clone)]
struct Entry {
    tree: Tree,
    path: String,
    dir: bool,
}

impl Tree {
    /// A tree of `files` (archive paths with `/`).
    pub(crate) fn new(files: &[String]) -> Self {
        let files = files.iter().map(|f| File { from: f.clone(), to: Some(f.clone()) }).collect();
        Self { files: Rc::new(RefCell::new(files)) }
    }

    /// `(archive path, mod path)` of every file the plugin kept.
    pub(crate) fn moves(&self) -> Vec<(String, String)> {
        self.files.borrow().iter().filter_map(|f| Some((f.from.clone(), f.to.clone()?))).collect()
    }

    fn current(&self) -> Vec<String> {
        let mut out: Vec<String> = self.files.borrow().iter().filter_map(|f| f.to.clone()).collect();
        out.sort_by_cached_key(|p| p.to_lowercase());
        out
    }

    /// Every folder that holds a file, sorted.
    fn dirs(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for file in self.current() {
            let mut at = file.as_str();
            while let Some((parent, _)) = at.rsplit_once('/') {
                if !out.iter().any(|d| d.eq_ignore_ascii_case(parent)) {
                    out.push(parent.to_owned());
                }
                at = parent;
            }
        }
        out.sort_by_cached_key(|p| p.to_lowercase());
        out
    }

    fn entry(&self, path: String, dir: bool) -> Entry {
        Entry { tree: self.clone(), path, dir }
    }

    /// The entry at `path`: a file of that path, else a folder holding files.
    fn find(&self, path: &str) -> Option<Entry> {
        let files = self.current();
        if let Some(file) = files.iter().find(|f| f.eq_ignore_ascii_case(path)) {
            return Some(self.entry(file.clone(), false));
        }
        files.iter().any(|f| under(f, path)).then(|| self.entry(path.to_owned(), true))
    }

    /// Move the entry at `from` (a file, or a folder and all below it) to `to`.
    fn rename_path(&self, from: &str, to: &str, dir: bool) {
        for file in self.files.borrow_mut().iter_mut() {
            let Some(at) = &file.to else { continue };
            if !dir && at.eq_ignore_ascii_case(from) {
                file.to = Some(to.to_owned());
            } else if dir && under(at, from) {
                file.to = Some(join(to, &at[from.len().saturating_add(1)..]));
            }
        }
    }

    fn remove_path(&self, path: &str, dir: bool) {
        for file in self.files.borrow_mut().iter_mut() {
            if file.to.as_deref().is_some_and(|at| if dir { under(at, path) } else { at.eq_ignore_ascii_case(path) }) {
                file.to = None;
            }
        }
    }
}

/// Whether `path` is below folder `dir` (`""` is the top, which holds everything).
fn under(path: &str, dir: &str) -> bool {
    dir.is_empty()
        || path.len() > dir.len()
            && path.as_bytes()[dir.len()] == b'/'
            && path.get(..dir.len()).is_some_and(|p| p.eq_ignore_ascii_case(dir))
}

fn join(dir: &str, rest: &str) -> String {
    if dir.is_empty() { rest.to_owned() } else { format!("{dir}/{rest}") }
}

/// A path a plugin gave, with `/`, and no leading or trailing one. A path that leaves the mod
/// (`..`, a drive, an absolute path) is refused: a plugin places files only inside it.
pub(crate) fn clean(path: &str) -> mlua::Result<String> {
    let path = path.replace('\\', "/");
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    if path.starts_with('/') || parts.iter().any(|p| *p == ".." || p.contains(':')) {
        return Err(mlua::Error::runtime(format!("`{path}` is not a path inside the mod")));
    }
    Ok(parts.join("/"))
}

impl LuaTy for Tree {
    fn ty() -> String {
        "moon.Tree".to_owned()
    }
}

impl LuaTy for Entry {
    fn ty() -> String {
        "moon.Entry".to_owned()
    }
}

impl UserData for Tree {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        const CLASS: &str = "moon.Tree";
        bind::method(methods, CLASS, "files", |_, this, ()| {
            Ok(this.current().into_iter().map(|p| this.entry(p, false)).collect::<Vec<_>>())
        });
        bind::method(methods, CLASS, "entries", |_, this, ()| {
            let dirs = this.dirs().into_iter().map(|p| this.entry(p, true));
            Ok(dirs.chain(this.current().into_iter().map(|p| this.entry(p, false))).collect::<Vec<_>>())
        });
        bind::method(methods, CLASS, "find", |_, this, path: String| Ok(this.find(&clean(&path)?)));
        bind::method(methods, CLASS, "glob", |_, this, pattern: String| {
            let pattern = moon_glob::Pattern::new(&pattern.replace('\\', "/")).map_err(mlua::Error::external)?;
            let found = this.current().into_iter().filter(|p| pattern.matches(p));
            Ok(found.map(|p| this.entry(p, false)).collect::<Vec<_>>())
        });
        // Move a folder's content up into its parent folder (a wrapper folder).
        bind::method(methods, CLASS, "merge", |_, this, dir: String| {
            let dir = clean(&dir)?;
            let parent = dir.rsplit_once('/').map_or("", |(p, _)| p);
            this.rename_path(&dir, parent, true);
            Ok(())
        });
        bind::method(methods, CLASS, "move", |_, this, (from, to): (String, String)| {
            let (from, to) = (clean(&from)?, clean(&to)?);
            let entry = this.find(&from).ok_or_else(|| mlua::Error::runtime(format!("no `{from}` in the archive")))?;
            this.rename_path(&entry.path, &to, entry.dir);
            Ok(())
        });
        bind::method(methods, CLASS, "remove", |_, this, path: String| {
            let path = clean(&path)?;
            if let Some(entry) = this.find(&path) {
                this.remove_path(&entry.path, entry.dir);
            }
            Ok(())
        });
    }
}

impl UserData for Entry {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        const CLASS: &str = "moon.Entry";
        bind::method(methods, CLASS, "name", |_, this, ()| {
            Ok(this.path.rsplit('/').next().unwrap_or_default().to_owned())
        });
        bind::method(methods, CLASS, "path", |_, this, ()| Ok(this.path.clone()));
        bind::method(methods, CLASS, "is_dir", |_, this, ()| Ok(this.dir));
        bind::method(methods, CLASS, "parent", |_, this, ()| {
            Ok(this.path.rsplit_once('/').map(|(p, _)| this.tree.entry(p.to_owned(), true)))
        });
        // The files and folders right inside this folder.
        bind::method(methods, CLASS, "children", |_, this, ()| {
            let direct = |p: &String| under(p, &this.path) && !p[this.path.len().saturating_add(1)..].contains('/');
            let dirs = this.tree.dirs().into_iter().filter(direct).map(|p| this.tree.entry(p, true));
            let files = this.tree.current().into_iter().filter(direct).map(|p| this.tree.entry(p, false));
            Ok(dirs.chain(files).collect::<Vec<_>>())
        });
        bind::method_mut(methods, CLASS, "move_to", |_, this, to: String| {
            let to = clean(&to)?;
            this.tree.rename_path(&this.path, &to, this.dir);
            this.path = to;
            Ok(())
        });
        bind::method_mut(methods, CLASS, "rename", |_, this, name: String| {
            if name.contains(['/', '\\']) {
                return Err(mlua::Error::runtime("a name has no `/`: use move_to"));
            }
            let to = clean(&join(this.path.rsplit_once('/').map_or("", |(p, _)| p), &name))?;
            this.tree.rename_path(&this.path, &to, this.dir);
            this.path = to;
            Ok(())
        });
        bind::method(methods, CLASS, "remove", |_, this, ()| {
            this.tree.remove_path(&this.path, this.dir);
            Ok(())
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| Ok(this.path.clone()));
    }
}

/// The tree a plugin's `install` returned, or `None` for `nil` (cancel).
///
/// # Errors
/// Anything else was returned.
pub(crate) fn returned(value: &Value) -> mlua::Result<Option<Vec<(String, String)>>> {
    match value {
        Value::Nil => Ok(None),
        Value::UserData(ud) => Ok(Some(ud.borrow::<Tree>()?.moves())),
        other => {
            Err(mlua::Error::runtime(format!("install returned a {}: return the tree, or nil", other.type_name())))
        }
    }
}

/// Make `tree` the global-free userdata a call passes.
pub(crate) fn userdata(lua: &Lua, tree: &Tree) -> mlua::Result<mlua::AnyUserData> {
    lua.create_userdata(tree.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(files: &[&str], script: &str) -> Vec<(String, String)> {
        let lua = Lua::new();
        let tree = Tree::new(&files.iter().map(|f| (*f).to_owned()).collect::<Vec<_>>());
        let f: mlua::Function = lua.load(script).eval().unwrap();
        let value: Value = f.call(userdata(&lua, &tree).unwrap()).unwrap();
        let mut moves = returned(&value).unwrap().unwrap();
        moves.sort();
        moves
    }

    #[test]
    fn globs_follow_folders() {
        let glob = |p: &str, s: &str| moon_glob::Pattern::new(p).unwrap().matches(s);
        assert!(glob("**/*.pak", "a.pak") && glob("**/*.pak", "x/y/A.PAK"));
        assert!(glob("*.pak", "a.pak") && !glob("*.pak", "x/a.pak"));
        assert!(glob("natives/**", "natives/stm/x.tex") && !glob("a?c", "a/c"));
    }

    #[test]
    fn moves_renames_merges_and_removes() {
        let moves = run(
            &["Wrapper/x.pak", "Wrapper/readme.txt", "Wrapper/natives/stm/a.tex"],
            r#"return function(tree)
                tree:merge("Wrapper")
                for _, pak in ipairs(tree:glob("**/*.pak")) do pak:move_to("pak_mods/" .. pak:name()) end
                tree:find("readme.txt"):remove()
                tree:find("natives"):rename("NATIVES")
                return tree
            end"#,
        );
        let want = [("Wrapper/natives/stm/a.tex", "NATIVES/stm/a.tex"), ("Wrapper/x.pak", "pak_mods/x.pak")];
        assert_eq!(moves, want.map(|(a, b)| (a.to_owned(), b.to_owned())));
    }

    #[test]
    fn paths_outside_the_mod_are_refused() {
        let lua = Lua::new();
        let tree = Tree::new(&["a.txt".to_owned()]);
        let f: mlua::Function = lua.load(r#"return function(t) t:move("a.txt", "../evil.dll") end"#).eval().unwrap();
        assert!(f.call::<()>(userdata(&lua, &tree).unwrap()).is_err());
        assert!(clean("C:/x").is_err() && clean("/x").is_err());
        assert_eq!(clean("a\\./b/").unwrap(), "a/b");
    }
}
