//! Record comparisons are opt-in. Only the worker owns parsed plugins.
mod detail;
mod viewer;

use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
};

use esplugin::{GameId, ParseOptions, Plugin};
use moon_core::Session;
use moon_i18n::{k, t};

#[derive(Debug, Default)]
pub(super) struct Conflict {
    pub(super) earlier: Vec<usize>,
    pub(super) later: Vec<usize>,
    pub(super) error: Option<String>,
}

impl Conflict {
    pub(super) fn rank(&self) -> u8 {
        match (self.earlier.is_empty(), self.later.is_empty()) {
            (true, true) => 0,
            (false, true) => 1,
            (false, false) => 2,
            (true, false) => 3,
        }
    }
}

#[derive(Default, Debug)]
pub(super) struct Scan {
    key: Option<(u64, u64)>,
    viewer: Option<viewer::Viewer>,
    result: Arc<OnceLock<Result<Vec<Conflict>, String>>>,
}

impl Scan {
    pub(super) fn open(&mut self, index: usize, session: &Session, ctx: &egui::Context) {
        self.viewer = self.get(index).and_then(|c| viewer::Viewer::new(index, c, session, ctx));
    }

    pub(super) fn show(&mut self, session: &Session, ctx: &egui::Context) {
        if let Some(viewer) = &mut self.viewer
            && !viewer.show(ctx, session)
        {
            self.viewer = None;
        }
    }

    pub(super) fn active(&self) -> bool {
        self.key.is_some()
    }
    pub(super) fn get(&self, i: usize) -> Option<&Conflict> {
        self.result.get()?.as_ref().ok()?.get(i)
    }

    pub(super) fn update(&mut self, ui: &mut egui::Ui, session: &Session, key: (u64, u64)) {
        if self.key != Some(key) {
            let game = match session.instance.game.id.as_str() {
                "morrowind" => GameId::Morrowind,
                "oblivion" => GameId::Oblivion,
                "fallout3" => GameId::Fallout3,
                "falloutnv" => GameId::FalloutNV,
                "fallout4" | "fallout4vr" => GameId::Fallout4,
                "starfield" => GameId::Starfield,
                "skyrim" => GameId::Skyrim,
                _ => GameId::SkyrimSE,
            };
            let plugins = session.plugins().plugins();
            let count = plugins.len();
            let paths =
                plugins.iter().enumerate().filter(|(_, p)| p.enabled).map(|(i, p)| (i, p.path.clone())).collect();
            self.viewer = None;
            self.key = Some(key);
            self.result = Arc::default();
            let slot = Arc::downgrade(&self.result);
            let ctx = ui.ctx().clone();
            let worker = std::thread::Builder::new().name("plugin_records".into()).spawn(move || {
                let result = compare(game, count, paths, || slot.strong_count() == 0);
                if let Some(slot) = slot.upgrade() {
                    let _ = slot.set(result);
                    ctx.request_repaint();
                }
            });
            if let Err(e) = worker {
                let _ = self.result.set(Err(e.to_string()));
            }
        }
        match self.result.get() {
            None => {
                ui.add(egui::Spinner::new().size(12.0)).on_hover_text(t(k::plugins::SCANNING_RECORDS));
            }
            Some(Err(e)) => {
                ui.colored_label(egui_glass::Palette::get(ui.ctx()).warn, "⚠").on_hover_text(e);
            }
            Some(Ok(_)) => {}
        }
    }
}

fn compare(
    game: GameId,
    count: usize,
    paths: Vec<(usize, PathBuf)>,
    cancelled: impl Fn() -> bool,
) -> Result<Vec<Conflict>, String> {
    let mut rows: Vec<_> = (0..count).map(|_| Conflict::default()).collect();
    let mut parsed = Vec::new();
    for (i, path) in paths {
        if cancelled() {
            return Ok(vec![]);
        }
        let mut plugin = Plugin::new(game, &path);
        match plugin.parse_file(ParseOptions::whole_plugin()) {
            Ok(()) => parsed.push((i, plugin)),
            Err(e) => rows[i].error = Some(e.to_string()),
        }
    }
    // Resolve file-local master indices before comparing FormIDs. Starfield and
    // Morrowind also require metadata from the other files in the load order.
    let metadata =
        esplugin::plugins_metadata(&parsed.iter().map(|(_, p)| p).collect::<Vec<_>>()).map_err(|e| e.to_string())?;
    for (i, plugin) in &mut parsed {
        if cancelled() {
            return Ok(vec![]);
        }
        if let Err(e) = plugin.resolve_record_ids(&metadata) {
            rows[*i].error = Some(e.to_string());
        }
    }
    for (at, (i, plugin)) in parsed.iter().enumerate() {
        if rows[*i].error.is_some() {
            continue;
        }
        for (j, earlier) in &parsed[..at] {
            if cancelled() {
                return Ok(vec![]);
            }
            if rows[*j].error.is_none() && plugin.overlaps_with(earlier).map_err(|e| e.to_string())? {
                rows[*i].earlier.push(*j);
                rows[*j].later.push(*i);
            }
        }
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_master_and_keeps_load_order_with_disabled_gaps() {
        let dir = tempfile::tempdir().unwrap();
        let make = |name: &str, master: bool| {
            let mut data = b"HEDR\x0c\0".to_vec();
            data.extend([0; 12]);
            if master {
                data.extend(b"MAST\x09\0Base.esm\0DATA\x08\0");
                data.extend([0; 8]);
            }
            let mut bytes = b"TES4".to_vec();
            bytes.extend(u32::try_from(data.len()).unwrap().to_le_bytes());
            bytes.extend([0; 16]);
            bytes.extend(data);
            bytes.extend(b"GRUP");
            bytes.extend(48u32.to_le_bytes());
            bytes.extend(b"WEAP");
            bytes.extend([0; 12]);
            bytes.extend(b"WEAP");
            bytes.extend([0; 8]);
            bytes.extend(0x1234u32.to_le_bytes());
            bytes.extend([0; 8]);
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let paths = vec![
            (0, make("Base.esm", false)),
            (2, make("Other.esp", false)),
            (3, make("Patch.esp", true)),
            (4, dir.path().join("Missing.esp")),
            (5, make("Last.esp", true)),
        ];
        let rows = compare(GameId::SkyrimSE, 6, paths, || false).unwrap();
        assert_eq!(rows[0].later, [3, 5]);
        assert_eq!(rows[3].rank(), 2);
        assert_eq!(rows[5].earlier, [0, 3]);
        assert_eq!(rows[3].earlier, [0]);
        assert_eq!(rows[2].rank(), 0);
        assert_eq!(rows[1].rank(), 0);
        assert!(rows[4].error.is_some());
    }
}
