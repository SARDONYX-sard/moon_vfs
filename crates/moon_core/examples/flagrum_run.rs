// SPDX-License-Identifier: GPL-3.0-or-later

//! Run a Flagrum game with Flagrum's mods through the VFS, without the GUI: a check that the
//! mods are built and shown the way Flagrum would apply them, on a real game.
//!
//! Everything machine-specific comes from the environment, so nothing about the game or this
//! machine is kept in the repository:
//!
//! ```sh
//! cargo xtask dev-files                     # usvfs/ next to the examples
//! MOON_TEST_GAME=<game id>                  # a Flagrum game of the built-in list
//! MOON_TEST_GAME_DIR=<game folder>
//! MOON_TEST_FLAGRUM=<Flagrum data folder>   # optional: else Flagrum's own on this machine
//! MOON_TEST_HOME=<folder>                   # the test's home (instance, mods); kept
//! MOON_TEST_SECONDS=90                      # how long the game runs before it is closed
//! cargo run -p moon_core --example flagrum_run
//! ```
//!
//! The mods of Flagrum's current profile are imported, enabled as in Flagrum.

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("this example needs Windows (usvfs)");
}

#[cfg(windows)]
fn run() -> Result<(), String> {
    use std::{path::PathBuf, time::Duration};

    use moon_core::{AppHome, GameRegistry, Instance, InstanceConfig, Session};
    use moon_deploy::{Backend as _, LaunchSpec, usvfs::UsvfsBackend};

    let var = |name: &str| std::env::var(name).map_err(|_| format!("set {name}"));
    let game = var("MOON_TEST_GAME")?;
    let game_dir = PathBuf::from(var("MOON_TEST_GAME_DIR")?);
    let home_dir = PathBuf::from(var("MOON_TEST_HOME")?);
    let seconds: u64 = std::env::var("MOON_TEST_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(90);

    let home = AppHome::open(&home_dir).map_err(|e| e.to_string())?;
    let games = GameRegistry::default();
    let name = "flagrum-test";
    let instance = Instance::open(&home, &games, name)
        .or_else(|_| {
            let mut config = InstanceConfig::new(&game, &game_dir);
            config.loader_dir = std::env::var_os("MOON_TEST_FLAGRUM").map(PathBuf::from);
            Instance::create(&home, &games, name, config)
        })
        .map_err(|e| e.to_string())?;
    if !instance.game.flagrum {
        return Err(format!("{game} is not a Flagrum game"));
    }
    let profile = instance.config.selected_profile.clone();
    let mut session = Session::open(instance, &profile).map_err(|e| e.to_string())?;
    let added = session.import_flagrum().map_err(|e| e.to_string())?;
    let enabled = session.profile.mods.active_layers().count();
    println!("imported {added} mods from Flagrum; {enabled} enabled");

    let run = session.flagrum_run().ok_or("not a Flagrum game")?;
    let started = std::time::Instant::now();
    let (overlay, skipped) = run.build()?;
    println!("built in {} ms", started.elapsed().as_millis());
    for s in &skipped {
        println!("skipped: {s}");
    }
    let target = session.instance.target_dir();

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dll = exe
        .ancestors()
        .skip(1)
        .take(2)
        .map(|d| d.join("usvfs").join("usvfs_x64.dll"))
        .find(|d| d.is_file())
        .ok_or("usvfs_x64.dll not found: run `cargo xtask dev-files`")?;
    let mut backend = UsvfsBackend::load(&dll, "moon_vfs_test").map_err(|e| e.to_string())?;
    let plan = session.plan_to(None);
    println!("mount over {}: {} layers", target.display(), plan.layers.len());
    backend.mount(&plan, &overlay).map_err(|e| e.to_string())?;
    let program = game_dir.join(&session.instance.game.executables.first().ok_or("no program")?.binary);
    let env = session
        .instance
        .game
        .steam_ids
        .first()
        .map(|id| vec![("SteamAppId".into(), id.to_string().into()), ("SteamGameId".into(), id.to_string().into())])
        .unwrap_or_default();
    let running = backend
        .launch(&LaunchSpec { program, args: Vec::new(), cwd: Some(game_dir.clone()), env })
        .map_err(|e| e.to_string())?;
    println!("started pid {}; running {seconds} s", running.pid());
    let launched_at = std::time::Instant::now();
    let deadline = launched_at + Duration::from_secs(seconds);
    let mut pids = vec![running.pid()];
    while std::time::Instant::now() < deadline {
        pids.extend(backend.hooked_processes());
        pids.sort_unstable();
        pids.dedup();
        let before = std::time::Instant::now();
        moon_deploy::wait_any(&pids, Duration::from_secs(2));
        if before.elapsed() < Duration::from_millis(1500) {
            let alive = backend.hooked_processes();
            pids.retain(|p| alive.contains(p));
            if pids.is_empty() {
                println!("the game exited by itself after {} s", launched_at.elapsed().as_secs());
                break;
            }
        }
    }
    for pid in backend.hooked_processes().into_iter().chain([running.pid()]) {
        moon_deploy::terminate_tree(pid);
    }
    std::thread::sleep(Duration::from_secs(2));
    backend.unmount().map_err(|e| e.to_string())
}
