//! Build the GUI and update a portable installation.

use std::{fs, io, path::Path};

use crate::Result;

const USAGE: &str = "Usage: cargo install-bin [-f | --force] <dir>";

pub(crate) fn run(args: &[&str]) -> Result<()> {
    let (dir, force) = match args {
        ["--help" | "-h"] => {
            println!("{USAGE}");
            return Ok(());
        }
        [dir] => (*dir, false),
        ["--force" | "-f", dir] | [dir, "--force" | "-f"] => (*dir, true),
        _ => return Err(USAGE.into()),
    };
    if dir.is_empty() || dir.starts_with('-') {
        return Err(USAGE.into());
    }
    let dir = std::path::absolute(dir).map_err(|e| e.to_string())?;
    if dir.exists() && !dir.is_dir() {
        return Err(format!("expected an installation directory: {}", dir.display()));
    }
    let dest = dir.join(crate::dist::EXE);
    if dest.is_dir() || dest.is_symlink() {
        return Err(format!("expected an executable file path: {}", dest.display()));
    }
    let source = crate::dist::build_exe("release-no-lto", false)?;
    if cfg!(windows) {
        crate::usvfs::install_missing(&dir, || crate::usvfs::files(None, &crate::target_dir().join("xtask")))?;
        crate::reloaded::install_missing(&dir, "release-no-lto")?;
    }
    install(&source, &dest, force).map_err(|e| format!("install {}: {e}", dest.display()))?;
    println!("installed {}", dest.display());
    Ok(())
}

fn install(source: &Path, dest: &Path, force: bool) -> io::Result<()> {
    let dir = dest.parent().ok_or_else(|| io::Error::other("missing destination directory"))?;
    fs::create_dir_all(dir)?;
    if dest.exists() && source.canonicalize()? == dest.canonicalize()? {
        return Ok(());
    }

    // Stage beside the destination so a failed copy leaves the running app intact.
    let staged = tempfile::NamedTempFile::new_in(dir)?.into_temp_path();
    fs::copy(source, &staged)?;
    if force && dest.is_file() {
        stop_running(dest)?;
    }
    staged.persist(dest).map_err(|e| e.error)
}

fn stop_running(dest: &Path) -> io::Result<()> {
    use std::time::{Duration, Instant};
    use sysinfo::{ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System, UpdateKind};

    let dest = dest.canonicalize()?;
    let mut system = System::new().map_err(io::Error::other)?;
    let refresh = ProcessRefreshKind::nothing().without_tasks().with_exe(UpdateKind::Always);
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh);

    let mut pending = Vec::new();
    for process in system.processes().values() {
        let Some(exe) = process.exe() else { continue };
        if !exe.canonicalize().is_ok_and(|path| path == dest) {
            continue;
        }
        let pid = process.pid();
        if !process.kill() {
            return Err(io::Error::other(format!("failed to stop PID {pid}")));
        }
        pending.push(pid);
    }

    // A Unix child can stay in the process table until its parent reaps it.
    let start = Instant::now();
    while !pending.is_empty() {
        system.refresh_processes_specifics(ProcessesToUpdate::Some(&pending), true, refresh);
        pending.retain(|&pid| system.process(pid).is_some_and(|p| p.status() != ProcessStatus::Zombie));
        if pending.is_empty() {
            break;
        }
        if start.elapsed() >= Duration::from_secs(10) {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "waiting for the installed executable to exit"));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use super::*;

    #[test]
    fn force_only_stops_the_installed_copy() {
        let dir = tempfile::tempdir().unwrap();

        #[cfg(windows)]
        let (source, name) = (std::path::PathBuf::from(std::env::var_os("ComSpec").unwrap()), "test app.exe");
        #[cfg(unix)]
        let (source, name) = (std::path::PathBuf::from("/bin/cat"), "cat");

        let dest = dir.path().join("test app").join(name);
        let other = dir.path().join("other/test app").join(name);

        let start = |path: &Path| {
            install(&source, path, false).unwrap();
            let mut command = Command::new(path);
            #[cfg(windows)]
            command.args(["/d", "/q", "/k"]);
            command.stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap()
        };

        let mut first = start(&dest);
        let mut second = start(&other);

        let update = dir.path().join("update");
        fs::write(&update, b"replacement").unwrap();

        #[cfg(windows)]
        assert!(install(&update, &dest, false).is_err());

        assert!(first.try_wait().unwrap().is_none());
        install(&update, &dest, true).unwrap();
        assert!(first.try_wait().unwrap().is_some());
        assert!(second.try_wait().unwrap().is_none());

        second.kill().unwrap();
        second.wait().unwrap();
        assert_eq!(fs::read(dest).unwrap(), b"replacement");
    }
}
