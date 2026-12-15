// SPDX-License-Identifier: GPL-3.0-or-later

//! Run a Reloaded-II game with mods through the VFS, without the GUI, and report what the
//! loader did: a check that the shipped loader (moon_vfs's bootstrapper) works on a real game.
//!
//! Everything machine-specific comes from the environment, so nothing about the game or this
//! machine is kept in the repository:
//!
//! ```sh
//! cargo xtask dev-files                     # usvfs/ and reloaded/ next to the examples
//! MOON_TEST_GAME=<game id>                  # a Reloaded-II game of the built-in list
//! MOON_TEST_GAME_DIR=<game folder>
//! MOON_TEST_MODS="<archive or folder>;..."  # mods to install, enabled, in this order
//! MOON_TEST_HOME=<folder>                   # the test's home (instance, mods); kept
//! MOON_TEST_SECONDS=90                      # how long the game runs before it is closed
//! cargo run -p moon_core --example reloaded_run
//! ```
//!
//! The program's `AppConfig.json` is put back after the run, as the GUI does.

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
    let mods: Vec<PathBuf> = var("MOON_TEST_MODS")?.split(';').filter(|s| !s.is_empty()).map(PathBuf::from).collect();
    let home_dir = PathBuf::from(var("MOON_TEST_HOME")?);
    let seconds: u64 = std::env::var("MOON_TEST_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(90);

    let home = AppHome::open(&home_dir).map_err(|e| e.to_string())?;
    let games = GameRegistry::default();
    let name = "reloaded-test";
    let instance = Instance::open(&home, &games, name)
        .or_else(|_| Instance::create(&home, &games, name, InstanceConfig::new(&game, &game_dir)))
        .map_err(|e| e.to_string())?;
    if !instance.game.reloaded {
        return Err(format!("{game} is not a Reloaded-II game"));
    }
    let profile = instance.config.selected_profile.clone();
    let mut session = Session::open(instance, &profile).map_err(|e| e.to_string())?;

    // Install the mods: extracted (or copied) into the mods folder, enabled.
    let mods_dir = session.instance.mods_dir();
    for path in &mods {
        let folder = path.file_stem().ok_or("a mod path has no name")?.to_string_lossy().into_owned();
        let dest = mods_dir.join(&folder);
        if !dest.exists() {
            if path.is_dir() {
                copy_tree(path, &dest).map_err(|e| format!("{}: {e}", path.display()))?;
            } else {
                moon_archive::extract(path, &dest).map_err(|e| e.to_string())?;
            }
        }
        let id = session.add_installed(&folder).map_err(|e| e.to_string())?;
        session.edit(|list| list.set_enabled(&[id], true));
        println!("mod: {folder}");
    }
    session.save().map_err(|e| e.to_string())?;
    session.rescan_all();

    if let Some(problem) = session.reloaded_problem() {
        return Err(problem);
    }
    for warning in session.reloaded_warnings() {
        println!("warning: {warning}");
    }
    let target = session.instance.target_dir();
    std::fs::create_dir_all(&target).map_err(|e| format!("{}: {e}", target.display()))?;

    // The program's config for the run, put back afterwards.
    let files = session.load_order_files();
    let saved: Vec<(PathBuf, Option<Vec<u8>>)> =
        files.iter().map(|(p, _)| (p.clone(), std::fs::read(p).ok())).collect();
    for (path, bytes) in &files {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let restore = || {
        for (path, bytes) in &saved {
            let _ = match bytes {
                Some(bytes) => std::fs::write(path, bytes),
                None => std::fs::remove_file(path),
            };
        }
    };

    let result = (|| -> Result<(), String> {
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
        backend.mount(&plan, session.overlay()).map_err(|e| e.to_string())?;
        for rule in session.force_load() {
            let libraries: Vec<PathBuf> = rule.libraries.iter().map(PathBuf::from).collect();
            println!("force load into {}: {libraries:?}", rule.process);
            backend.force_load(std::ffi::OsStr::new(&rule.process), &libraries);
        }
        let program = game_dir.join(&session.instance.game.executables.first().ok_or("no program")?.binary);
        let env = session
            .instance
            .game
            .steam_ids
            .first()
            .map(|id| vec![("SteamAppId".into(), id.to_string().into()), ("SteamGameId".into(), id.to_string().into())])
            .unwrap_or_default();
        let started = std::time::SystemTime::now();
        let running =
            backend.launch(&LaunchSpec { program, args: Vec::new(), cwd: None, env }).map_err(|e| e.to_string())?;
        println!("started pid {}; running {seconds} s", running.pid());
        // The started program (and what it starts, hooked too) for `seconds`, or until gone.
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
                // One exited: keep the ones still hooked.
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
        let _ = backend.unmount();
        report_log(started);
        let boot_log = std::env::temp_dir().join("moon_reloaded_boot.log");
        println!("bootstrapper log ({}):", boot_log.display());
        let text = std::fs::read_to_string(&boot_log).unwrap_or_default();
        for line in text.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev() {
            println!("  {line}");
        }
        Ok(())
    })();
    restore();
    result
}

/// The loader's log of the run: the lines that tell how it went.
#[cfg(windows)]
fn report_log(since: std::time::SystemTime) {
    let Some(logs) = dirs::config_dir().map(|d| d.join("Reloaded-Mod-Loader-II").join("Logs")) else { return };
    let newest = std::fs::read_dir(&logs)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .filter(|(at, _)| *at >= since)
        .max_by_key(|(at, _)| *at);
    let Some((_, log)) = newest else {
        println!("no loader log since the start: the loader did not run");
        return;
    };
    println!("loader log: {}", log.display());
    let text = String::from_utf8_lossy(&std::fs::read(&log).unwrap_or_default()).into_owned();
    let keys = ["Loaded via", "Loading:", "Error", "Failed", "Exception", "Total Loader", "Can't match"];
    for line in text.lines().filter(|l| keys.iter().any(|k| l.contains(k))).take(80) {
        println!("  {}", line.chars().take(220).collect::<String>());
    }
}

#[cfg(windows)]
fn copy_tree(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target).map(drop)?;
        }
    }
    Ok(())
}
