//! A started program, whichever backend started it.
//!
//! The link backend starts processes with `std::process`, the usvfs backend through
//! `usvfsCreateProcessHooked`, which returns a raw Windows process handle. One type hides the
//! difference so the UI can wait for "the game" without knowing the backend.

use std::process::Child;

use crate::error::{Error, Result};

#[derive(Debug)]
pub struct Running {
    inner: Inner,
}

#[derive(Debug)]
enum Inner {
    Child(Child),
    #[cfg(windows)]
    Handle {
        process: std::os::windows::io::OwnedHandle,
        pid: u32,
    },
}

impl Running {
    pub(crate) const fn child(child: Child) -> Self {
        Self { inner: Inner::Child(child) }
    }

    #[cfg(windows)]
    pub(crate) const fn handle(process: std::os::windows::io::OwnedHandle, pid: u32) -> Self {
        Self { inner: Inner::Handle { process, pid } }
    }

    /// Attach to a game launched by a client. Match the whole path before retaining
    /// the handle, so an unrelated executable with the same name cannot be stopped.
    #[cfg(windows)]
    pub fn find_executable(path: &std::path::Path) -> Option<Self> {
        win::find_executable(&path.canonicalize().ok()?)
    }

    /// A Steam PID is a hint only. Keep a handle only for an executable physically
    /// below the confirmed installation directory. Never attach to the client itself.
    #[cfg(windows)]
    pub fn in_install(pid: u32, install: &std::path::Path) -> Option<Self> {
        let (running, path) = win::image(pid)?;
        let root = install.canonicalize().ok()?;
        path.ancestors().skip(1).any(|p| p.as_os_str().eq_ignore_ascii_case(root.as_os_str())).then_some(running)
    }

    /// A non-blocking wait for clients that may have several live game processes.
    ///
    /// # Errors
    /// Fails if the operating system cannot provide the process exit status.
    #[cfg(windows)]
    pub fn try_wait(&mut self) -> Result<Option<i32>> {
        match &mut self.inner {
            Inner::Child(child) => child
                .try_wait()
                .map(|s| s.and_then(|x| x.code()))
                .map_err(|source| Error::Io { path: "<child>".into(), source }),
            Inner::Handle { process, .. } => win::try_wait(process),
        }
    }

    pub fn pid(&self) -> u32 {
        match &self.inner {
            Inner::Child(child) => child.id(),
            #[cfg(windows)]
            Inner::Handle { pid, .. } => *pid,
        }
    }

    /// Block until the program exits and return its exit code (`None` if killed by a signal).
    ///
    /// # Errors
    /// Fails when the process cannot be waited for.
    pub fn wait(&mut self) -> Result<Option<i32>> {
        match &mut self.inner {
            Inner::Child(child) => {
                let status = child.wait().map_err(|source| Error::Io { path: "<child>".into(), source })?;
                Ok(status.code())
            }
            #[cfg(windows)]
            Inner::Handle { process, .. } => win::wait(process).map(Some),
        }
    }
}

#[cfg(all(windows, test))]
#[test]
fn finds_the_running_image_by_full_path() {
    let path = std::env::current_exe().unwrap();
    // Parallel nextest workers share this image. Any matching worker may be
    // found first, and it can exit before the next assertion.
    assert!(Running::find_executable(&path).is_some());
    let other = tempfile::tempdir().unwrap();
    let same_name = other.path().join(path.file_name().unwrap());
    std::fs::File::create(&same_name).unwrap();
    assert!(Running::find_executable(&same_name).is_none());

    let pid = std::process::id();
    let mut found = Running::in_install(pid, path.parent().unwrap()).unwrap();
    assert_eq!(found.pid(), pid);
    assert_eq!(found.try_wait().unwrap(), None);
    assert!(Running::in_install(pid, other.path()).is_none());
}

/// The programs that a launcher leaves behind: the SKSE loader ends as soon as it has started
/// the game.
///
/// [`Backend::hooked_processes`](crate::Backend::hooked_processes) alone has a gap: usvfs lists a
/// process once that has run its hooks, and the loader is gone some milliseconds before. A run
/// that ends there takes the mods' files away from a game that is just starting. Windows knows
/// the parent of each process from the start, so the children are looked up there.
#[derive(Debug)]
pub struct Descendants {
    /// Its handle stays open, so that Windows gives its id to no other process.
    root: Running,
    game_dir: std::path::PathBuf,
    /// How long a child is waited for that is neither hooked nor in the game folder: it may yet
    /// be hooked, or it is a browser that must not hold the run.
    grace: std::time::Duration,
    /// Children, theirs, and the hooked processes, each with when it was first seen.
    seen: std::collections::BTreeMap<u32, std::time::Instant>,
}

impl Descendants {
    /// `root`: the started program, running or not. `game_dir`: what runs from there is the game.
    pub fn new(root: Running, game_dir: &std::path::Path) -> Self {
        let game_dir = game_dir.canonicalize().unwrap_or_else(|_| game_dir.to_path_buf());
        Self { root, game_dir, grace: std::time::Duration::from_secs(10), seen: std::collections::BTreeMap::new() }
    }

    /// The processes the run has to wait for, `hooked` among them. Not the root itself.
    pub fn running(&mut self, hooked: &[u32]) -> Vec<u32> {
        let (now, root) = (std::time::Instant::now(), self.root.pid());
        let processes = processes();
        for &pid in hooked {
            self.seen.entry(pid).or_insert(now);
        }
        // Parents that ended since the last time still lead to their children.
        loop {
            let before = self.seen.len();
            for &(pid, parent) in &processes {
                if pid != root && (parent == root || self.seen.contains_key(&parent)) {
                    self.seen.entry(pid).or_insert(now);
                }
            }
            if self.seen.len() == before {
                break;
            }
        }
        // The id of one that ended may soon be that of a stranger.
        self.seen.retain(|pid, _| hooked.contains(pid) || processes.iter().any(|(alive, _)| alive == pid));
        self.seen
            .iter()
            .filter(|&(&pid, &since)| {
                hooked.contains(&pid) || now.duration_since(since) < self.grace || self.is_game(pid)
            })
            .map(|(&pid, _)| pid)
            .collect()
    }

    fn is_game(&self, pid: u32) -> bool {
        #[cfg(windows)]
        return Running::in_install(pid, &self.game_dir).is_some();
        #[cfg(not(windows))]
        {
            let _ = (pid, &self.game_dir);
            false
        }
    }
}

/// (process, parent) for every running process. Empty where nobody looks for them.
fn processes() -> Vec<(u32, u32)> {
    #[cfg(windows)]
    return win::process_list(None);
    #[cfg(not(windows))]
    Vec::new()
}

#[cfg(windows)]
#[cfg(test)]
mod descendants_tests {
    use std::{path::Path, process::Command, time::Duration};

    use super::*;

    /// Ends at once, and leaves a program of `System32` that runs for some seconds.
    fn launcher(game_dir: &Path, grace: Duration) -> Descendants {
        let mut command = Command::new("cmd");
        command.args(["/c", "start", "/b", "ping", "-n", "4", "127.0.0.1"]);
        command.stdout(std::process::Stdio::null());
        let mut root = Running::child(command.spawn().unwrap());
        root.wait().unwrap();
        Descendants { grace, ..Descendants::new(root, game_dir) }
    }

    fn system32() -> std::path::PathBuf {
        Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32")
    }

    #[test]
    fn a_game_is_waited_for_until_it_ends_though_nobody_hooked_it() {
        let mut run = launcher(&system32(), Duration::ZERO);
        let game = run.running(&[]);
        assert!(!game.is_empty(), "the launcher has ended, its game has not");
        let start = std::time::Instant::now();
        while !run.running(&[]).is_empty() {
            assert!(start.elapsed() < Duration::from_secs(30), "waits for a game that has ended");
            wait_any(&game, Duration::from_millis(500));
        }
        assert!(start.elapsed() > Duration::from_secs(1), "the game ran for about 3 seconds");
    }

    #[test]
    fn another_program_is_waited_for_only_until_it_could_be_hooked() {
        let elsewhere = tempfile::tempdir().unwrap();
        let mut run = launcher(elsewhere.path(), Duration::from_secs(60));
        let children = run.running(&[]);
        assert!(!children.is_empty(), "it may yet be hooked");
        run.grace = Duration::ZERO;
        assert!(run.running(&[]).is_empty(), "a browser does not hold the run");
        assert_eq!(run.running(&children[..1]), children[..1], "a hooked one does");
        children.into_iter().for_each(terminate_tree);
    }
}

/// Wait up to `timeout` for any of `pids` to exit, or for all to be gone already. Returns
/// early when one exits, so a caller polling a changing set does not wait for the slowest.
pub fn wait_any(pids: &[u32], timeout: std::time::Duration) {
    #[cfg(windows)]
    win::wait_any(pids, timeout);
    #[cfg(not(windows))]
    {
        let _ = pids;
        std::thread::sleep(timeout);
    }
}

/// End a process and every process it started (a launcher's game), as MO2's "kill" does.
pub fn terminate_tree(pid: u32) {
    #[cfg(windows)]
    win::terminate_tree(pid);
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("kill").args(["-9", &pid.to_string()]).status();
    }
}

#[cfg(windows)]
mod win {
    use std::os::windows::io::{AsRawHandle as _, OwnedHandle};

    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
            },
            Threading::{
                GetExitCodeProcess, INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess,
                WaitForMultipleObjects, WaitForSingleObject,
            },
        },
    };

    pub(super) fn wait_any(pids: &[u32], timeout: std::time::Duration) {
        // SAFETY: OpenProcess has no preconditions; failures give null and are skipped.
        let handles: Vec<HANDLE> = pids
            .iter()
            .map(|&pid| unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) })
            .filter(|h| !h.is_null())
            .take(64) // WaitForMultipleObjects' limit
            .collect();
        if handles.is_empty() {
            // Gone, or not ours to open: a caller that asks again must not do so without a pause.
            std::thread::sleep(timeout.min(std::time::Duration::from_millis(50)));
            return;
        }
        let ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: every handle is open until closed below; the count matches the slice.
        unsafe {
            WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, ms);
            handles.iter().for_each(|&h| {
                CloseHandle(h);
            });
        }
    }

    pub(super) fn terminate_tree(root: u32) {
        let mut doomed = vec![root];
        // The whole tree is gathered first: once its parent is gone, a child's parent id
        // no longer leads back to the root.
        let parents = process_list(None);
        let mut i = 0;
        while let Some(&pid) = doomed.get(i) {
            doomed.extend(parents.iter().filter(|(_, parent)| *parent == pid).map(|(child, _)| *child));
            i = i.saturating_add(1);
        }
        for pid in doomed {
            // SAFETY: the handle is checked and closed; a gone process just fails to open.
            unsafe {
                let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
                if !h.is_null() {
                    TerminateProcess(h, 1);
                    CloseHandle(h);
                }
            }
        }
    }

    /// (process, parent) for every running process.
    pub(super) fn process_list(name: Option<&std::ffi::OsStr>) -> Vec<(u32, u32)> {
        let mut out = Vec::new();
        // SAFETY: the snapshot handle is checked and closed; the entry's size is set as the
        // API requires before the first call.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE {
                return out;
            }
            let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut ok = Process32FirstW(snap, &raw mut entry);
            while ok != 0 {
                if entry.th32ProcessID != 0
                    && name.is_none_or(|name| {
                        let n = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                        name.eq_ignore_ascii_case(std::ffi::OsStr::new(&String::from_utf16_lossy(
                            &entry.szExeFile[..n],
                        )))
                    })
                {
                    out.push((entry.th32ProcessID, entry.th32ParentProcessID));
                }
                ok = Process32NextW(snap, &raw mut entry);
            }
            CloseHandle(snap);
        }
        out
    }

    use crate::error::{Error, Result};

    pub(super) fn find_executable(path: &std::path::Path) -> Option<super::Running> {
        process_list(Some(path.file_name()?)).into_iter().find_map(|(pid, _)| {
            let (running, image) = image(pid)?;
            image.as_os_str().eq_ignore_ascii_case(path.as_os_str()).then_some(running)
        })
    }

    pub(super) fn image(pid: u32) -> Option<(super::Running, std::path::PathBuf)> {
        use std::os::windows::{ffi::OsStringExt as _, io::FromRawHandle as _};
        use windows_sys::Win32::System::Threading::{PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
        // SAFETY: take ownership of a successful OpenProcess result exactly once.
        let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if raw.is_null() {
            return None;
        }
        // SAFETY: raw is non-null and has no other owner.
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut size = 32768u32;
        let mut buf = vec![0u16; size as usize];
        // SAFETY: size is in UTF-16 units and handle remains live throughout.
        if unsafe { QueryFullProcessImageNameW(raw, 0, buf.as_mut_ptr(), &raw mut size) } != 0 {
            let image = std::ffi::OsString::from_wide(&buf[..size as usize]);
            return Some((super::Running::handle(handle, pid), std::path::Path::new(&image).canonicalize().ok()?));
        }
        None
    }

    pub(super) fn try_wait(process: &OwnedHandle) -> Result<Option<i32>> {
        use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
        // SAFETY: the handle is owned for the duration of the zero-timeout wait.
        match unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } {
            WAIT_TIMEOUT => Ok(None),
            WAIT_OBJECT_0 => wait(process).map(Some),
            _ => Err(Error::Io { path: "<game>".into(), source: std::io::Error::last_os_error() }),
        }
    }

    pub(super) fn wait(process: &OwnedHandle) -> Result<i32> {
        let handle = process.as_raw_handle();
        let mut code = 0u32;
        // SAFETY: `handle` is a live process handle owned by `process` for this whole call.
        let ok = unsafe {
            WaitForSingleObject(handle, INFINITE);
            GetExitCodeProcess(handle, &raw mut code)
        };
        if ok == 0 {
            return Err(Error::Usvfs {
                call: "GetExitCodeProcess",
                code: std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32,
            });
        }
        // Exit codes are u32 on Windows; NTSTATUS crash codes become negative, as in `std`.
        Ok(code as i32)
    }
}
