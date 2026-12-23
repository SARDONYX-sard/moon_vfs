//! Steam owns the launch (account, DLC, launch options and cloud sync). Its client
//! process may return immediately or outlive the game, so never wait on or stop it.
use crate::settings::BackendChoice;
use moon_deploy::{LaunchSpec, Running};
use moon_i18n::{k, t};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub(super) struct ClientLaunch {
    app_id: u32,
    client: PathBuf,
    install: PathBuf,
    program: PathBuf,
}

fn standard_launch(spec: &LaunchSpec, dir: &Path, app_id: u32) -> bool {
    let app = app_id.to_string();
    app_id != 0
        && spec.args.is_empty()
        && spec.cwd.as_deref().is_none_or(|cwd| cwd == dir || Some(cwd) == spec.program.parent())
        && spec.env.len() == 2
        && ["SteamAppId", "SteamGameId"]
            .into_iter()
            .all(|key| spec.env.iter().any(|(k, v)| k == key && v == app.as_str()))
}

impl ClientLaunch {
    pub(super) fn detect(
        id: Option<u32>,
        spec: &LaunchSpec,
        dir: &Path,
        choice: BackendChoice,
        can_link: bool,
    ) -> Result<Option<Self>, String> {
        if choice != BackendChoice::Steam {
            return Ok(None);
        }
        let app_id = id
            .filter(|&id| can_link && standard_launch(spec, dir, id))
            .ok_or_else(|| t(k::settings::STEAM_UNSUPPORTED))?;
        let missing = || t(k::settings::STEAM_MISSING);
        let steam = moon_steam::Steam::locate().ok_or_else(missing)?;
        let app = steam.find_app(app_id).ok_or_else(missing)?;
        let client = steam.root().join("steam.exe");
        if !client.is_file() || !inside(dir, &app.path) || !inside(&spec.program, &app.path) {
            return Err(missing().into());
        }
        if moon_steam::app_running(app_id) == Some(true) || Running::find_executable(&spec.program).is_some() {
            return Err(format!("{} is already running in Steam", app.name));
        }
        Ok(Some(Self { app_id, client, install: app.path, program: spec.program.clone() }))
    }

    pub(super) fn run(
        self,
        launched: &super::Launched,
        on_start: &mut dyn FnMut(u32),
    ) -> moon_deploy::Result<Option<i32>> {
        let error = |source| moon_deploy::Error::Io { path: self.client.clone(), source };
        let mut log = ProcessLog::new(self.client.with_file_name("logs").join("gameprocess_log.txt"));
        let mut launcher = std::process::Command::new(&self.client)
            .arg("-applaunch")
            .arg(self.app_id.to_string())
            .spawn()
            .map_err(error)?;
        let start = Instant::now();
        let mut last_active = None;
        let mut processes = BTreeMap::<u32, Running>::new();
        let mut exit = None;
        loop {
            let _ = launcher.try_wait();
            let mut ended = Vec::new();
            for (pid, process) in &mut processes {
                if let Some(code) = process.try_wait()? {
                    ended.push(*pid);
                    exit = Some(code);
                }
            }
            for pid in ended {
                processes.remove(&pid);
            }
            // Steam can start a different binary (a launcher, then a game) or
            // multiple binaries. Ignore PIDs outside this installation.
            let mut added = Vec::new();
            for pid in log.new_pids(self.app_id) {
                if let std::collections::btree_map::Entry::Vacant(entry) = processes.entry(pid)
                    && let Some(process) = Running::in_install(pid, &self.install)
                {
                    entry.insert(process);
                    added.push(pid);
                }
            }
            // The log is optional. The selected binary and Steam's per-app flag
            // still work if logging is unavailable or the log format changes.
            if processes.is_empty()
                && let Some(process) = Running::find_executable(&self.program)
            {
                added.push(process.pid());
                processes.insert(process.pid(), process);
            }
            launched.set(processes.keys().copied().collect());
            for pid in added {
                on_start(pid);
            }
            let now = start.elapsed();
            let active = !processes.is_empty() || moon_steam::app_running(self.app_id) == Some(true);
            if active {
                launched.started.store(true, std::sync::atomic::Ordering::Relaxed);
                last_active = Some(now);
            } else if let Some(last) = last_active {
                // Bridge short gaps between a launcher exiting and the game starting.
                if now.saturating_sub(last) >= Duration::from_secs(2) {
                    return Ok(exit);
                }
            } else if launched.stopped() || now >= Duration::from_secs(180) {
                return Err(error(std::io::Error::other(format!(
                    "Steam did not start App {}. Check Steam sign-in and cloud sync.",
                    self.app_id
                ))));
            }
            std::thread::sleep(Duration::from_millis(350));
        }
    }
}

fn inside(path: &Path, root: &Path) -> bool {
    let (Ok(path), Ok(root)) = (path.canonicalize(), root.canonicalize()) else { return false };
    path.ancestors().any(|p| p.as_os_str().eq_ignore_ascii_case(root.as_os_str()))
}

/// Only consume complete new lines for the requested AppID. The log supplies
/// candidate PIDs, never executable paths or command lines.
struct ProcessLog {
    path: PathBuf,
    offset: u64,
}
impl ProcessLog {
    fn new(path: PathBuf) -> Self {
        Self { offset: path.metadata().map_or(0, |m| m.len()), path }
    }
    fn new_pids(&mut self, id: u32) -> Vec<u32> {
        let Ok(mut file) = File::open(&self.path) else { return Vec::new() };
        let Ok(len) = file.metadata().map(|m| m.len()) else { return Vec::new() };
        if len < self.offset {
            // A rotated log could begin with stale records. Rebase at its end.
            self.offset = len;
        }
        if len == self.offset {
            return Vec::new();
        }
        let mut bytes = Vec::new();
        if file.seek(SeekFrom::Start(self.offset)).is_err() || file.take(65536).read_to_end(&mut bytes).is_err() {
            return Vec::new();
        }
        let Some(end) = bytes.iter().rposition(|&b| b == b'\n') else {
            if bytes.len() == 65536 {
                self.offset = self.offset.saturating_add(65536);
            }
            return Vec::new();
        };
        self.offset = self.offset.saturating_add(end as u64).saturating_add(1);
        let prefix = format!("AppID {id} adding PID ");
        String::from_utf8_lossy(&bytes[..end])
            .lines()
            .filter_map(|line| line.split_once("] ")?.1.strip_prefix(&prefix)?.split_whitespace().next()?.parse().ok())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn spec(dir: &Path, id: u32) -> LaunchSpec {
        LaunchSpec {
            program: dir.join("bin/game.exe"),
            env: ["SteamAppId", "SteamGameId"].map(|k| (k.into(), id.to_string().into())).into(),
            ..Default::default()
        }
    }

    #[test]
    fn checks_installation_boundaries() {
        let tmp = tempfile::tempdir().unwrap();
        let install = tmp.path().join("game");
        let other = tmp.path().join("game-tools");
        std::fs::create_dir_all(install.join("bin")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(install.join("bin/game.exe"), []).unwrap();
        std::fs::write(other.join("game.exe"), []).unwrap();
        assert!(inside(&install.join("bin/game.exe"), &install));
        assert!(!inside(&other.join("game.exe"), &install));
        assert!(!inside(&install.join("missing.exe"), &install));
    }

    #[test]
    fn only_explicit_steam_routes_to_the_client() {
        let dir = Path::new("game");
        let s = spec(dir, 42);
        for choice in [BackendChoice::Auto, BackendChoice::Link, BackendChoice::Usvfs] {
            assert!(ClientLaunch::detect(Some(42), &s, dir, choice, true).unwrap().is_none());
        }
        assert!(ClientLaunch::detect(None, &s, dir, BackendChoice::Steam, true).is_err());
        assert!(ClientLaunch::detect(Some(42), &s, dir, BackendChoice::Steam, false).is_err());
    }

    #[test]
    fn preserves_custom_launches() {
        let dir = Path::new("game");
        for id in [42, 1001] {
            let mut s = spec(dir, id);
            assert!(standard_launch(&s, dir, id));
            assert!(!standard_launch(&s, dir, id + 1));
            s.args.push("-test".into());
            assert!(!standard_launch(&s, dir, id));
            s.args.clear();
            s.env.push(("custom".into(), "value".into()));
            assert!(!standard_launch(&s, dir, id));
        }
    }

    #[test]
    fn log_ignores_history_other_games_and_partial_lines() {
        use std::io::Write as _;
        let mut file = tempfile::NamedTempFile::new().unwrap();
        writeln!(file, "[time] AppID 42 adding PID 10").unwrap();
        let mut log = ProcessLog::new(file.path().to_owned());
        writeln!(file, "[time] AppID 421 adding PID 11").unwrap();
        write!(file, "[time] AppID 42 adding PID 12 as a tracked process\n[time] AppID 42 adding PID 1").unwrap();
        assert_eq!(log.new_pids(42), [12]);
        writeln!(file, "3 as a tracked process").unwrap();
        assert_eq!(log.new_pids(42), [13]);
        assert!(log.new_pids(42).is_empty());
    }

    #[test]
    #[ignore = "requires Steam and three installed games"]
    fn installed_games_select_client_without_launching() {
        let steam = moon_steam::Steam::locate().unwrap();
        let mut matches = 0;
        for app in steam.installed_apps() {
            let mut s = spec(&app.path, app.app_id);
            let Some(exe) = std::fs::read_dir(&app.path)
                .unwrap()
                .flatten()
                .map(|e| e.path())
                .find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
            else {
                continue;
            };
            s.program = exe;
            if moon_steam::app_running(app.app_id) == Some(true) {
                continue;
            }
            let detect = |id, mode, links| ClientLaunch::detect(id, &s, &app.path, mode, links).unwrap();
            assert!(detect(None, BackendChoice::Auto, true).is_none());
            assert!(detect(Some(app.app_id), BackendChoice::Usvfs, true).is_none());
            assert!(detect(Some(app.app_id), BackendChoice::Auto, false).is_none());
            assert!(detect(Some(app.app_id), BackendChoice::Steam, true).is_some());
            matches += 1;
            if matches == 3 {
                break;
            }
        }
        assert!(matches >= 3, "checked {matches} installed games");
    }
}
