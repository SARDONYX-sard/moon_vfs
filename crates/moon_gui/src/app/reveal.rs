//! "Reveal": show a file selected in the system's file manager.

use std::{io, path::Path};

/// The running desktop shell may handle the request in place of the newly
/// started explorer.exe. Only delegate activation to that shell process.
#[cfg(windows)]
pub(super) fn allow_shell_foreground() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, GetShellWindow, GetWindowThreadProcessId,
    };

    // SAFETY: the shell handle is borrowed and the PID output points to a
    // live u32. If Windows denies activation, still open the requested path.
    unsafe {
        let shell = GetShellWindow();
        let mut pid = 0;
        if !shell.is_null() && GetWindowThreadProcessId(shell, &raw mut pid) != 0 && pid != 0 {
            AllowSetForegroundWindow(pid);
        }
    }
}

/// Open the file manager on `path`'s folder with `path` selected. Where the file manager has
/// no way to select (most Linux ones), the folder is opened.
///
/// # Errors
/// Fails when the file manager cannot be started.
pub(crate) fn reveal(path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // `explorer /select,<path>` takes the rest of the command line as is: a quoted path
        // with backslashes, passed raw (Rust's quoting of `arg` is not what explorer parses).
        let native = path.to_string_lossy().replace('/', "\\");
        std::process::Command::new("explorer").raw_arg(format!("/select,\"{native}\"")).spawn().map(drop)
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg("-R").arg(path).spawn().map(drop)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let dir = if path.is_dir() { path } else { path.parent().unwrap_or(path) };
        open::that_detached(dir)
    }
}
