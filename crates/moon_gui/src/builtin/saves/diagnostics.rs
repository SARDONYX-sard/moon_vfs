//! Read each plugin list once per refresh, then recheck it against the current load order.

use std::sync::{
    Arc,
    mpsc::{Receiver, channel},
};

use rustc_hash::FxHashSet;

use super::Save;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Status {
    Missing,
    Ok,
    Pending,
    Unknown,
}

// Many saves share hundreds of plugin names.
type Requirements = Vec<Arc<str>>;

pub(super) struct Checks {
    results: Receiver<(usize, Option<Requirements>)>,
    rows: Vec<(Status, Option<Requirements>)>,
    order: Option<u64>,
    active: FxHashSet<String>,
}

impl Checks {
    pub(super) fn start(ctx: &egui::Context, game: &moon_core::GameDef, saves: &[Save]) -> Option<Self> {
        if game.plugins.is_none() || !saves.iter().any(|s| s.header.is_some()) {
            return None;
        }
        let ctx = ctx.clone();
        let mut rows = vec![(Status::Unknown, None); saves.len()];
        let mut paths = Vec::new();
        for (i, save) in saves.iter().enumerate() {
            if save.header.is_some() {
                rows[i].0 = Status::Pending;
                paths.push((i, save.path.clone()));
            }
        }
        let (tx, results) = channel();
        std::thread::spawn(move || {
            let mut names = FxHashSet::<Arc<str>>::default();
            for (i, path) in paths {
                let plugins = bethesda_save::read_file(&path, true).ok().and_then(|h| h.plugins);
                let required = plugins.map(|plugins| {
                    plugins
                        .all()
                        .map(|name| {
                            let key = name.to_lowercase();
                            if let Some(existing) = names.get(key.as_str()) {
                                return existing.clone();
                            }
                            let key = Arc::<str>::from(key);
                            names.insert(key.clone());
                            key
                        })
                        .collect()
                });
                // A refresh replaces the receiver, so stale results never reach the new list.
                if tx.send((i, required)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Some(Self { results, rows, order: None, active: FxHashSet::default() })
    }

    pub(super) fn update(&mut self, session: &moon_core::Session) {
        let order = crate::builtin::plugins::order_hash(session);
        if self.order != Some(order) {
            self.order = Some(order);
            self.active =
                session.plugins().plugins().iter().filter(|p| p.enabled).map(|p| p.name.to_lowercase()).collect();
            for (status, required) in &mut self.rows {
                if let Some(names) = required {
                    *status = diagnose(names, &self.active);
                }
            }
        }
        for (i, required) in self.results.try_iter() {
            let status = required.as_ref().map_or(Status::Unknown, |names| diagnose(names, &self.active));
            self.rows[i] = (status, required);
        }
    }

    pub(super) fn status(&self, i: usize) -> Status {
        self.rows[i].0
    }
}

fn diagnose(required: &[Arc<str>], active: &FxHashSet<String>) -> Status {
    if required.iter().all(|name| active.contains(name.as_ref())) { Status::Ok } else { Status::Missing }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::saves::read_saves;

    #[test]
    fn requires_plugin_support_and_a_recognized_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.ess");
        let mut game = moon_core::GameDef { plugins: Some(Default::default()), ..Default::default() };
        let ctx = egui::Context::default();
        std::fs::write(&path, b"unsupported save").unwrap();
        assert!(Checks::start(&ctx, &game, &read_saves(dir.path(), &game).unwrap()).is_none());

        // Minimal Skyrim header, empty strings and screenshot, followed by the plugin list.
        let mut data = b"TESV_SAVEGAME".to_vec();
        data.extend(0u32.to_le_bytes());
        data.extend(9u32.to_le_bytes());
        data.extend([0; 42]);
        data.extend(b"\x4e\0\0\0\0\x02\x05\0A.esm\x05\0B.esp\x01\0\x05\0C.esl");
        std::fs::write(&path, data).unwrap();
        let saves = read_saves(dir.path(), &game).unwrap();
        let checks = Checks::start(&ctx, &game, &saves).unwrap();
        let (_, required) = checks.results.recv().unwrap();
        let required = required.unwrap();
        let mut active = FxHashSet::default();
        for name in ["a.esm", "b.esp", "c.esl"] {
            assert_eq!(diagnose(&required, &active), Status::Missing);
            active.insert(name.to_owned());
        }
        assert_eq!(diagnose(&required, &active), Status::Ok);
        active.remove("b.esp");
        assert_eq!(diagnose(&required, &active), Status::Missing);
        game.plugins = None;
        assert!(Checks::start(&ctx, &game, &saves).is_none());
    }
}
