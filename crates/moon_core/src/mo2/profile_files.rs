// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Mod Organizer 2 (https://github.com/ModOrganizer2/modorganizer):
// - src/profile.cpp (settings.ini keys, lockedorder.txt, archives.txt)
// - src/modlistview.cpp, src/pluginlistview.cpp (backups as `<file>.<yyyy_MM_dd_hh_mm_ss>`)

//! The files of an MO2 profile beside `modlist.txt`: its settings, locked plugins, archive
//! order, and the backups MO2's "create backup" buttons wrote next to the lists.

use std::path::Path;

use super::{LOADORDER_FILE, MODLIST_FILE, PLUGINS_FILE, ini::Ini, modlist_txt};
use crate::{
    Instance,
    error::Result,
    instance::ProfileSettings,
    session::{BackupKind, backup_ns},
};

/// Read `settings.ini`, `lockedorder.txt` and `archives.txt` of a profile folder.
pub(crate) fn settings(dir: &Path) -> ProfileSettings {
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap_or_default();
    let ini = Ini::parse(&read("settings.ini"));
    let flag = |key: &str| ini.get("General", key).is_some_and(|v| v.eq_ignore_ascii_case("true"));
    let collapsed = ini
        .get("UserInterface", "collapsed_separators")
        .map(|v| v.split(", ").map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect())
        .unwrap_or_default();
    let lines = |text: String| -> Vec<String> {
        text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(str::to_owned).collect()
    };
    let locked_plugins = lines(read("lockedorder.txt"))
        .into_iter()
        .filter_map(|l| {
            let (name, index) = l.rsplit_once('|')?;
            Some((name.to_owned(), index.trim().parse().ok()?))
        })
        .collect();
    ProfileSettings {
        local_saves: flag("LocalSaves"),
        local_inis: flag("LocalSettings"),
        archive_invalidation: flag("AutomaticArchiveInvalidation"),
        collapsed,
        locked_plugins,
        archives: lines(read("archives.txt")),
        // Not read from MO2; the import keeps the stored ones.
        sync_order: false,
        order_from: None,
        forced_libraries: Default::default(),
    }
}

/// Copy MO2's backups of a profile (`modlist.txt.2026_04_05_13_06_05`,
/// `plugins.txt.<time>` with `loadorder.txt.<same time>`) into this manager's backups.
/// Returns how many were copied.
pub(crate) fn import_backups(instance: &Instance, profile: &str, dir: &Path) -> Result<usize> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Ok(0) };
    let store = instance.store();
    let mut count = 0;
    for entry in entries.filter_map(|e| e.ok()) {
        let name = entry.file_name().to_string_lossy().into_owned();
        let (kind, stamp) = if let Some(stamp) = name.strip_prefix(&format!("{MODLIST_FILE}.")) {
            (BackupKind::Mods, stamp)
        } else if let Some(stamp) = name.strip_prefix(&format!("{PLUGINS_FILE}.")) {
            (BackupKind::Plugins, stamp)
        } else {
            continue;
        };
        let Some(secs) = parse_stamp(stamp) else { continue };
        let Ok(text) = std::fs::read_to_string(entry.path()) else { continue };
        let ns = backup_ns(instance.name(), profile, kind);
        let key = format!("{secs:012}");
        match kind {
            BackupKind::Mods => instance.profile(profile, modlist_txt::parse(&text)).save_as(&ns, &key)?,
            BackupKind::Plugins => {
                let loadorder = std::fs::read_to_string(dir.join(format!("{LOADORDER_FILE}.{stamp}"))).ok();
                store.put(&ns, &key, &crate::plugins::txt::parse(&text, loadorder.as_deref()))?;
            }
        }
        count += 1;
    }
    Ok(count)
}

/// `2026_04_05_13_06_05` (MO2 writes local time; read as UTC, only the order matters) to
/// Unix seconds.
fn parse_stamp(stamp: &str) -> Option<u64> {
    let parts: Vec<u64> = stamp.split('_').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let &[y, mo, d, h, mi, s] = parts.as_slice() else { return None };
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) {
        return None;
    }
    let days = days_from_civil(i64::try_from(y).ok()?, mo, d);
    u64::try_from(days).ok().map(|days| days * 86_400 + h * 3600 + mi * 60 + s)
}

/// Days since 1970-01-01 of a calendar date (Howard Hinnant's algorithm).
const fn days_from_civil(y: i64, m: u64, d: u64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_and_settings() {
        assert_eq!(parse_stamp("1970_01_02_00_00_01"), Some(86_401));
        assert_eq!(parse_stamp("2026_04_05_13_06_05"), Some(1_775_394_365));
        assert_eq!(parse_stamp("2026_04_05"), None);

        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join("settings.ini"),
            "[General]\nLocalSaves=false\nLocalSettings=true\n[UserInterface]\ncollapsed_separators=A, B C\n",
        )
        .unwrap();
        std::fs::write(tmp.path().join("lockedorder.txt"), "# x\nUnofficial.esp|5\n").unwrap();
        std::fs::write(tmp.path().join("archives.txt"), "Skyrim - Misc.bsa\n").unwrap();
        let s = settings(tmp.path());
        assert!(s.local_inis && !s.local_saves);
        assert_eq!(s.collapsed, ["A", "B C"]);
        assert_eq!(s.locked_plugins, [("Unofficial.esp".to_owned(), 5)]);
        assert_eq!(s.archives, ["Skyrim - Misc.bsa"]);
    }
}
