//! The system's handler of `nxm://` links: the program the browser starts for the site's
//! "Mod Manager Download" button. Registered only when the user asks (it takes the links from
//! MO2 or Vortex), per user, so no administrator rights are needed.
//!
//! - Windows: `HKCU\Software\Classes\nxm`, opened as `"<exe>" "%1"`.
//! - Linux: a `.desktop` file for `x-scheme-handler/nxm`, made the default with `xdg-mime`.

use std::path::Path;

use crate::Result;

/// The command the system runs for a link, when one is registered.
///
/// # Errors
///
/// Reading the registry or `xdg-mime` failed; an unsupported system.
pub fn current() -> Result<Option<String>> {
    imp::current()
}

/// Whether links open `exe`.
pub fn is_registered(exe: &Path) -> bool {
    current().ok().flatten().is_some_and(|command| mentions(&command, exe))
}

/// Make `exe` the handler of `nxm://` links for the current user.
///
/// # Errors
///
/// Writing the registry or the `.desktop` file failed; an unsupported system.
pub fn register(exe: &Path) -> Result<()> {
    imp::register(exe)
}

/// Whether `command` runs `exe` (paths compared without case on Windows).
fn mentions(command: &str, exe: &Path) -> bool {
    let exe = exe.display().to_string();
    if cfg!(windows) { command.to_lowercase().contains(&exe.to_lowercase()) } else { command.contains(&exe) }
}

#[cfg(windows)]
mod imp {
    use std::{os::windows::ffi::OsStrExt as _, path::Path};

    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ, RegCloseKey,
        RegCreateKeyExW, RegGetValueW, RegSetValueExW,
    };

    use crate::{Error, Result};

    const KEY: &str = r"Software\Classes\nxm";

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    pub(super) fn current() -> Result<Option<String>> {
        let key = wide(&format!(r"{KEY}\shell\open\command"));
        let mut buffer = vec![0u16; 1024];
        let mut size = u32::try_from(size_of_val(&buffer[..])).unwrap_or(u32::MAX);
        // SAFETY: the key name is NUL-terminated, and `size` is the buffer's length in bytes.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                std::ptr::null(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                &raw mut size,
            )
        };
        if status != 0 {
            return Ok(None); // not registered (or unreadable, which is the same to the user)
        }
        let len = (size as usize).div_euclid(2).min(buffer.len());
        let text = String::from_utf16_lossy(&buffer[..len]);
        Ok(Some(text.trim_end_matches('\0').to_owned()))
    }

    pub(super) fn register(exe: &Path) -> Result<()> {
        let exe: String = exe.as_os_str().encode_wide().map(|c| char::from_u32(c.into()).unwrap_or('?')).collect();
        set(KEY, None, "URL:NXM Protocol")?;
        set(KEY, Some("URL Protocol"), "")?;
        set(&format!(r"{KEY}\DefaultIcon"), None, &format!("\"{exe}\",0"))?;
        set(&format!(r"{KEY}\shell\open\command"), None, &format!("\"{exe}\" \"%1\""))
    }

    /// Write the string value `name` (`None`: the default value) of `key`, creating the key.
    fn set(key: &str, name: Option<&str>, value: &str) -> Result<()> {
        let key_w = wide(key);
        let mut handle: HKEY = std::ptr::null_mut();
        // SAFETY: valid NUL-terminated name; `handle` receives the opened key.
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                key_w.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                std::ptr::null(),
                &raw mut handle,
                std::ptr::null_mut(),
            )
        };
        if status != 0 {
            return Err(Error::Handler(format!("{key}: error {status}")));
        }
        let name_w = name.map(wide);
        let data = wide(value);
        let bytes = u32::try_from(size_of_val(&data[..])).unwrap_or(u32::MAX);
        // SAFETY: `handle` is open; the data is a NUL-terminated UTF-16 string of `bytes` bytes.
        let status = unsafe {
            RegSetValueExW(
                handle,
                name_w.as_ref().map_or(std::ptr::null(), |n| n.as_ptr()),
                0,
                REG_SZ,
                data.as_ptr().cast(),
                bytes,
            )
        };
        // SAFETY: opened above, closed once.
        unsafe { RegCloseKey(handle) };
        if status == 0 { Ok(()) } else { Err(Error::Handler(format!("{key}: error {status}"))) }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::{path::Path, process::Command};

    use crate::{Error, Result};

    const DESKTOP: &str = "moon_vfs-nxm.desktop";
    const MIME: &str = "x-scheme-handler/nxm";

    fn applications() -> Result<std::path::PathBuf> {
        let data = std::env::var_os("XDG_DATA_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/share")))
            .ok_or_else(|| Error::Handler("no home directory".into()))?;
        Ok(data.join("applications"))
    }

    pub(super) fn current() -> Result<Option<String>> {
        let out = Command::new("xdg-mime")
            .args(["query", "default", MIME])
            .output()
            .map_err(|e| Error::Handler(e.to_string()))?;
        let name = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        if name.is_empty() {
            return Ok(None);
        }
        // The command is in the desktop file; ours is the one that matters for "is it us".
        let file = applications()?.join(&name);
        let text = std::fs::read_to_string(file).unwrap_or_default();
        Ok(Some(text.lines().find_map(|l| l.strip_prefix("Exec=")).unwrap_or(&name).to_owned()))
    }

    pub(super) fn register(exe: &Path) -> Result<()> {
        let dir = applications()?;
        std::fs::create_dir_all(&dir).map_err(|e| Error::Handler(e.to_string()))?;
        let text = format!(
            "[Desktop Entry]\nType=Application\nName=moon_vfs (nxm links)\nExec=\"{}\" %u\nMimeType={MIME};\nNoDisplay=true\n",
            exe.display()
        );
        std::fs::write(dir.join(DESKTOP), text).map_err(|e| Error::Handler(e.to_string()))?;
        let status = Command::new("xdg-mime")
            .args(["default", DESKTOP, MIME])
            .status()
            .map_err(|e| Error::Handler(e.to_string()))?;
        if status.success() { Ok(()) } else { Err(Error::Handler(format!("xdg-mime failed ({status})"))) }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    use std::path::Path;

    use crate::{Error, Result};

    pub(super) fn current() -> Result<Option<String>> {
        Err(Error::Handler("not supported on this system".into()))
    }

    pub(super) fn register(_: &Path) -> Result<()> {
        Err(Error::Handler("not supported on this system".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_mentions_its_program() {
        let exe = Path::new(if cfg!(windows) { r"C:\Tools\moon_vfs.exe" } else { "/opt/moon_vfs" });
        let command = if cfg!(windows) { r#""c:\tools\MOON_VFS.exe" "%1""# } else { r#""/opt/moon_vfs" %u"# };
        assert!(mentions(command, exe));
        assert!(!mentions(r#""C:\MO2\nxmhandler.exe" "%1""#, exe));
    }
}
