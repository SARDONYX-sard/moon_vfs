//! Namespaces as a tree: `a`, `a/b` and `a/b/c` belong to `a`. An application keys related
//! namespaces under one prefix (everything of an instance), and removes or renames them as
//! one.

use rusqlite::params;

use crate::{Batch, Result};

/// Matches `ns` itself and every namespace below it. `substr` instead of `LIKE`: names may
/// hold `%` and `_`.
const UNDER: &str = "(ns = ?1 OR substr(ns, 1, length(?1) + 1) = ?1 || '/')";

impl Batch<'_> {
    /// Remove `ns` and every namespace below it; returns how many values went.
    ///
    /// # Errors
    /// Fails on a database error.
    pub fn clear_tree(&self, ns: &str) -> Result<usize> {
        Ok(self.conn.prepare_cached(&format!("DELETE FROM kv WHERE {UNDER}"))?.execute([ns])?)
    }

    /// Move `from` and every namespace below it to `to` (`from/x` becomes `to/x`). Values
    /// already under `to` make it fail: a primary key clash, rolled back with the batch.
    ///
    /// # Errors
    /// Fails on a database error.
    pub fn rename_tree(&self, from: &str, to: &str) -> Result<usize> {
        let sql = format!("UPDATE kv SET ns = ?2 || substr(ns, length(?1) + 1) WHERE {UNDER}");
        Ok(self.conn.prepare_cached(&sql)?.execute(params![from, to])?)
    }

    /// Make `to` a copy of `from` with every namespace below it; what was in `to` goes.
    ///
    /// # Errors
    /// Fails on a database error.
    pub fn copy_tree(&self, from: &str, to: &str) -> Result<()> {
        self.clear_tree(to)?;
        let sql = format!(
            "INSERT INTO kv (ns, key, value) \
             SELECT ?2 || substr(ns, length(?1) + 1), key, value FROM kv WHERE {UNDER}"
        );
        self.conn.prepare_cached(&sql)?.execute(params![from, to])?;
        Ok(())
    }

    /// Make the value at `to` the one at `from`, not decoded; without one, `to` is removed.
    ///
    /// # Errors
    /// Fails on a database error.
    pub fn copy(&self, ns: &str, from: &str, to: &str) -> Result<()> {
        self.remove(ns, to)?;
        let sql = "INSERT INTO kv (ns, key, value) SELECT ns, ?3, value FROM kv WHERE ns = ?1 AND key = ?2";
        self.conn.prepare_cached(sql)?.execute(params![ns, from, to])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::Store;

    #[test]
    fn a_tree_is_the_namespace_and_those_below_it() {
        let store = Store::memory().unwrap();
        for ns in ["a", "a/x", "a/x/y", "ab", "b/a"] {
            store.put(ns, "k", &1u8).unwrap();
        }
        store.batch(|b| b.rename_tree("a", "c")).unwrap();
        for (ns, there) in [("c", true), ("c/x", true), ("c/x/y", true), ("ab", true), ("a", false), ("b/a", true)] {
            assert_eq!(store.contains(ns, "k").unwrap(), there, "{ns}");
        }
        assert_eq!(store.batch(|b| b.clear_tree("c")).unwrap(), 3);
        assert!(store.contains("ab", "k").unwrap());
    }
    #[test]
    fn a_copy_replaces_what_was_there() {
        let store = Store::memory().unwrap();
        for (ns, key, value) in [("a", "k", 1u8), ("a/x", "k", 2), ("b/old", "k", 3), ("n", "from", 4), ("n", "to", 5)]
        {
            store.put(ns, key, &value).unwrap();
        }
        store.batch(|b| b.copy_tree("a", "b")).unwrap();
        store.batch(|b| b.copy("n", "from", "to")).unwrap();
        let get = |ns: &str, key: &str| store.get::<u8>(ns, key).unwrap();
        assert_eq!([get("a", "k"), get("a/x", "k"), get("b", "k"), get("b/x", "k")], [1, 2, 1, 2].map(Some));
        assert_eq!((get("b/old", "k"), get("n", "to"), get("n", "from")), (None, Some(4), Some(4)));
        store.batch(|b| b.copy("n", "gone", "to")).unwrap();
        assert_eq!(get("n", "to"), None);
    }
}
