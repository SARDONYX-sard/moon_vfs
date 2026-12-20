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

/// Ask the shell once per parent folder, even for a large range selection.
pub(super) fn reveal_many(paths: &[std::path::PathBuf]) -> io::Result<()> {
    let mut folders = std::collections::BTreeMap::new();
    for path in paths {
        if let Some(parent) = path.parent() {
            folders.entry(parent).or_insert_with(Vec::new).push(path.as_path());
        }
    }
    for (_parent, files) in folders {
        #[cfg(windows)]
        if files.len() > 1 {
            select_in_folder(_parent, &files)?;
            continue;
        }
        #[cfg(target_os = "macos")]
        if files.len() > 1 {
            std::process::Command::new("open").arg("-R").args(files).spawn()?;
            continue;
        }
        reveal(files[0])?;
    }
    Ok(())
}

#[cfg(windows)]
fn select_in_folder(dir: &Path, files: &[&Path]) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows_sys::Win32::{
        System::Com::{CoInitialize, CoUninitialize},
        UI::Shell::{Common::ITEMIDLIST, ILCreateFromPathW, ILFindLastID, ILFree, SHOpenFolderAndSelectItems},
    };
    struct Pidl(*mut ITEMIDLIST);
    impl Drop for Pidl {
        fn drop(&mut self) {
            // SAFETY: each PIDL returned by ILCreateFromPathW has one owner.
            unsafe { ILFree(self.0) }
        }
    }
    fn parse(path: &Path) -> io::Result<Pidl> {
        let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: wide is terminated and valid for the call.
        let id = unsafe { ILCreateFromPathW(wide.as_ptr()) };
        if id.is_null() {
            return Err(io::Error::other(path.display().to_string()));
        }
        Ok(Pidl(id))
    }
    // SAFETY: balance successful initialization on this thread after freeing the PIDLs.
    let hr = unsafe { CoInitialize(std::ptr::null()) };
    if hr < 0 {
        return Err(io::Error::from_raw_os_error(hr));
    }
    let result = (|| {
        let folder = parse(dir)?;
        let items = files.iter().map(|p| parse(p)).collect::<io::Result<Vec<_>>>()?;
        // SAFETY: children borrow their last component from items through the shell call.
        let hr = unsafe {
            let children: Vec<_> = items.iter().map(|id| ILFindLastID(id.0).cast_const()).collect();
            SHOpenFolderAndSelectItems(folder.0, children.len() as u32, children.as_ptr(), 0)
        };
        if hr < 0 {
            return Err(io::Error::from_raw_os_error(hr));
        }
        Ok(())
    })();
    // SAFETY: this thread successfully called CoInitialize above.
    unsafe { CoUninitialize() };
    result
}
