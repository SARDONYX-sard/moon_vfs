// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Mod Organizer 2 (https://github.com/ModOrganizer2/modorganizer):
// - src/pluginlist.cpp (plugins.txt / loadorder.txt formats)

//! `plugins.txt` and `loadorder.txt`, the files the games read their load order from.
//!
//! * Star format (Skyrim SE, Fallout 4, Starfield): every plugin in order, `*` marks enabled.
//! * Plain format (Oblivion, Fallout 3/NV, Skyrim LE): only enabled plugins in `plugins.txt`;
//!   the full order in `loadorder.txt`.
//!
//! Primary plugins are left out of `plugins.txt` (the game loads them anyway), as MO2 does.

use super::{Plugin, Stored};

const HEADER: &str = "# This file is used by the game to keep track of your downloaded content.\r\n";

/// `plugins.txt` content for `plugins`.
pub fn plugins_txt(plugins: &[Plugin], star: bool) -> String {
    let mut out = String::from(HEADER);
    for p in plugins.iter().filter(|p| !p.primary) {
        match (star, p.enabled) {
            (true, true) => out.push('*'),
            (false, false) => continue,
            _ => {}
        }
        out.push_str(&p.name);
        out.push_str("\r\n");
    }
    out
}

/// `loadorder.txt` content: every plugin, in order.
pub fn loadorder_txt(plugins: &[Plugin]) -> String {
    let mut out = String::from(HEADER);
    for p in plugins {
        out.push_str(&p.name);
        out.push_str("\r\n");
    }
    out
}

/// Read MO2's files of a profile into the stored form. `loadorder`: `loadorder.txt`, when
/// present, gives the order of plain-format lists.
pub fn parse(plugins_txt: &str, loadorder: Option<&str>) -> Stored {
    let lines = |text: &str| -> Vec<String> {
        text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(str::to_owned).collect()
    };
    let listed = lines(plugins_txt);
    let star = listed.iter().any(|l| l.starts_with('*'));
    if star {
        return Stored(
            listed
                .into_iter()
                .map(|l| l.strip_prefix('*').map_or((l.clone(), false), |n| (n.to_owned(), true)))
                .collect(),
        );
    }
    let enabled: rustc_hash::FxHashSet<String> = listed.iter().map(|l| l.to_lowercase()).collect();
    let order = loadorder.map(lines).unwrap_or(listed);
    Stored(order.into_iter().map(|n| (n.to_lowercase(), n)).map(|(key, n)| (n, enabled.contains(&key))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::{Header, PluginFile};

    fn plugin(name: &str, enabled: bool, primary: bool) -> Plugin {
        Plugin { file: PluginFile::new(name, None, Header::default(), name.into()).into(), enabled, primary }
    }

    #[test]
    fn star_and_plain_formats_round_trip() {
        let list = [plugin("Skyrim.esm", true, true), plugin("a.esp", true, false), plugin("b.esp", false, false)];
        let star = plugins_txt(&list, true);
        assert!(star.ends_with("*a.esp\r\nb.esp\r\n") && !star.contains("Skyrim.esm"));
        assert_eq!(parse(&star, None), Stored(vec![("a.esp".into(), true), ("b.esp".into(), false)]));

        let plain = plugins_txt(&list, false);
        assert!(plain.ends_with("a.esp\r\n") && !plain.contains("b.esp"));
        let order = loadorder_txt(&list);
        assert_eq!(
            parse(&plain, Some(&order)),
            Stored(vec![("Skyrim.esm".into(), false), ("a.esp".into(), true), ("b.esp".into(), false)])
        );
    }
}
