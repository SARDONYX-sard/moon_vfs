//! Heap allocations of the real app, drawn without a window: how many blocks one frame of
//! each side tab and each edit of a big list costs. Run it before and after an optimization:
//!
//! ```sh
//! cargo test -p moon_gui --profile release-no-lto alloc_profile -- --ignored --nocapture
//! ```
//!
//! `MOON_DHAT=<dir>` also writes one `<step>.json` per step with the call sites, for the
//! [DHAT viewer](https://nnethercote.github.io/dh_view/dh_view.html).

use std::{path::Path, time::Duration};

use eframe::App as _;
use egui::{Event, RawInput, Rect, vec2};
use moon_core::{AppHome, GameRegistry, Instance, InstanceConfig};

use crate::{app::App, settings::GuiSettings};

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

const MODS: usize = 600;
const FRAMES: u32 = 20;

/// Mods with a plugin each, private files, and a few files shared with their neighbours.
fn create_instance(home: &AppHome, root: &Path) {
    let data = root.join("game/Data");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("Skyrim.esm"), "").unwrap();
    let mut config = InstanceConfig::new("skyrimse", root.join("game"));
    config.base_dir = Some(root.join("base"));
    let instance = Instance::create(home, &GameRegistry::default(), "Bench", config).unwrap();
    // Saves of the profile, not the saves of whoever runs this.
    let local = moon_core::instance::ProfileSettings { local_saves: true, ..Default::default() };
    instance.save_profile_settings("Default", &local).unwrap();
    for i in 0..MODS {
        let dir = instance.mods_dir().join(format!("Some Mod {i:03}"));
        for sub in ["textures", "meshes"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        std::fs::write(dir.join(format!("Plugin {i:03}.esp")), "").unwrap();
        for f in 0..6 {
            std::fs::write(dir.join(format!("meshes/Own_{i}_{f}.nif")), "").unwrap();
            std::fs::write(dir.join(format!("textures/Shared_{}_{f}.dds", i.div_euclid(3))), "").unwrap();
        }
    }
}

struct Bench {
    app: App,
    frame: eframe::Frame,
    time: f64,
}

impl Bench {
    fn frame(&mut self, events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1600.0, 900.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let ctx = self.app.ctx.clone();
        ctx.run_ui(input, |ui| {
            let ctx = ui.ctx().clone();
            self.app.logic(&ctx, &mut self.frame);
            self.app.ui(ui, &mut self.frame);
        })
        .drop_without_applying_deltas();
    }

    /// Draw until the jobs are done and the animations and caches have settled.
    fn settle(&mut self) {
        for _ in 0..500 {
            self.frame(vec![]);
            if self.app.session.is_some() && !self.app.jobs.is_busy() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(self.app.session.is_some(), "the instance opens");
        for _ in 0..60 {
            self.frame(vec![]);
        }
    }

    /// Blocks and bytes per call of `run`, over `times` calls.
    fn measure(&mut self, step: &str, times: u32, mut run: impl FnMut(&mut Self, u32)) {
        let dir = std::env::var_os("MOON_DHAT");
        let profiler = match &dir {
            Some(dir) => dhat::Profiler::builder().file_name(Path::new(dir).join(format!("{step}.json"))).build(),
            None => dhat::Profiler::builder().testing().build(),
        };
        for i in 0..times {
            run(self, i);
        }
        let stats = dhat::HeapStats::get();
        drop(profiler);
        let per_call = |total: u64| total.div_euclid(u64::from(times));
        println!("{step:<18} {:>8} blocks {:>10} bytes", per_call(stats.total_blocks), per_call(stats.total_bytes));
    }
}

#[test]
#[ignore = "a measurement, not a check: run it alone, optimized"]
fn alloc_profile() {
    let tmp = tempfile::tempdir().unwrap();
    let home = AppHome::open(tmp.path().join("home")).unwrap();
    create_instance(&home, tmp.path());
    let settings = GuiSettings { last_instance: Some("Bench".into()), ..Default::default() };
    let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
    let app = App::new(&cc, home, settings, Default::default(), None);
    let mut bench = Bench { app, frame: eframe::Frame::_new_kittest(), time: 0.0 };
    bench.settle();

    let session = bench.app.session.as_mut().unwrap();
    let ids: Vec<_> = session.mods().entries().iter().map(|e| e.id).collect();
    session.edit(|m| m.set_enabled(&ids, true));
    bench.app.rows.invalidate();
    for tab in ["plugins", "data", "saves", "downloads", "archives"] {
        tab.clone_into(&mut bench.app.settings.side_tab);
        bench.settle();
        bench.measure(&format!("frame_{tab}"), FRAMES, |b, _| b.frame(vec![]));
    }

    let edit = |b: &mut Bench, f: &dyn Fn(&mut moon_core::Session)| f(b.app.session.as_mut().unwrap());
    bench.measure("toggle_mod", FRAMES, |b, i| {
        edit(b, &|s| s.edit(|m| m.set_enabled(&ids[300..301], !i.is_multiple_of(2))));
    });
    bench.measure("move_plugin", FRAMES, |b, i| {
        edit(b, &|s| s.edit_plugins(|p| p.move_to(&["Plugin 300.esp".into()], 100 + i as usize)).unwrap());
    });
    bench.measure("save", FRAMES, |b, _| edit(b, &|s| s.save().unwrap()));
    bench.measure("rescan_all", 3, |b, _| edit(b, &|s| s.rescan_all()));
}
