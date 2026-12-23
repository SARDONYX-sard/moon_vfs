//! Where the Steam client is installed.
//!
//! Windows: the registry is authoritative, because users install Steam anywhere. Elsewhere Steam
//! has no registry, so the well-known install locations are probed in the order Steam itself
//! prefers them.

use std::path::PathBuf;

/// Steam desktop account for the current Windows user, as a public individual SteamID64.
pub fn active_steam_id() -> Option<u64> {
    #[cfg(windows)]
    {
        registry::active_user().map(|id| 76_561_197_960_265_728 + u64::from(id))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Steam's per-app running flag covers handoffs between a launcher and the game.
#[cfg(windows)]
pub fn app_running(id: u32) -> Option<bool> {
    registry::dword(&format!(r"Software\Valve\Steam\Apps\{id}"), "Running").map(|v| v != 0)
}

/// Candidate Steam roots, most likely first. Only existing directories are returned.
pub fn steam_roots() -> Vec<PathBuf> {
    let mut roots = platform_roots();
    roots.retain(|root| root.join("steamapps").is_dir());
    roots.dedup();
    roots
}

#[cfg(windows)]
fn platform_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = registry::steam_path().into_iter().collect();
    // Fallback for a Steam that was copied without running its installer.
    roots.push(PathBuf::from(r"C:\Program Files (x86)\Steam"));
    roots
}

#[cfg(target_os = "macos")]
fn platform_roots() -> Vec<PathBuf> {
    home().map(|h| vec![h.join("Library/Application Support/Steam")]).unwrap_or_default()
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_roots() -> Vec<PathBuf> {
    let Some(home) = home() else { return Vec::new() };
    vec![
        home.join(".steam/steam"),       // symlink kept by every Steam package
        home.join(".local/share/Steam"), // native install
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"), // Flatpak
    ]
}

#[cfg(not(any(windows, unix)))]
fn platform_roots() -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(unix)]
fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

#[cfg(windows)]
mod registry {
    //! `HKCU\Software\Valve\Steam\SteamPath`, written by the Steam client on every start.

    use std::{os::windows::ffi::OsStringExt as _, path::PathBuf, ptr};

    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    pub(super) fn active_user() -> Option<u32> {
        dword(r"Software\Valve\Steam\ActiveProcess", "ActiveUser").filter(|id| *id != 0)
    }

    pub(super) fn dword(key: &str, value: &str) -> Option<u32> {
        use windows_sys::Win32::System::Registry::RRF_RT_REG_DWORD;
        let (key, value) = (wide(key), wide(value));
        let mut user = 0u32;
        let mut size = 4;
        // SAFETY: buffers live through the call and the output holds exactly one DWORD.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_DWORD,
                ptr::null_mut(),
                (&raw mut user).cast(),
                &raw mut size,
            )
        };
        (status == 0).then_some(user)
    }

    pub(super) fn steam_path() -> Option<PathBuf> {
        let (key, value) = (wide(r"Software\Valve\Steam"), wide("SteamPath"));
        let mut buf = vec![0u16; 1024];
        let mut bytes = size_of_val(&buf[..]) as u32;
        // SAFETY: `key` and `value` are NUL-terminated; `buf` is writable for `bytes` bytes and
        // RRF_RT_REG_SZ makes the API NUL-terminate the string it writes.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &raw mut bytes,
            )
        };
        if status != 0 {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        // Steam stores it with `/` separators; PathBuf accepts both on Windows.
        Some(PathBuf::from(std::ffi::OsString::from_wide(&buf[..len])))
    }
}
