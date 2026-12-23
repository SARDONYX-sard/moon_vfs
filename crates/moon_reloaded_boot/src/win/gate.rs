// SPDX-License-Identifier: GPL-3.0-or-later

//! Holding the game's entry point until the loader is set up.
//!
//! Reloaded-II's launcher starts a game suspended and resumes it only once the loader has
//! initialized its mods. Loaded by the VFS instead, this DLL comes in while the process starts
//! (before the game's own code), but `DllMain` cannot wait for .NET: it runs under the loader
//! lock .NET needs. So the first bytes of the game's entry point become a jump to [`gate`],
//! which waits for the loader, puts the bytes back and calls the entry point as Windows would
//! have. Mods that patch the game's code at start (signature scans, hooks) then find it
//! untouched and not running, as under the launcher.

use std::{
    cell::UnsafeCell,
    ffi::c_void,
    sync::atomic::{AtomicUsize, Ordering},
};

use windows_sys::Win32::System::{
    Diagnostics::Debug::FlushInstructionCache,
    LibraryLoader::GetModuleHandleW,
    Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect},
    Threading::GetCurrentProcess,
};

use crate::paths::entry_rva;

/// How long the game waits for the loader at least. Reloaded-II's launcher waits
/// `LoaderSetupTimeout` (30 s by default) and then lets the game run, loader ready or not.
/// Measured under the VFS: a game whose mods merge thousands of files took 54 s to have its
/// loader ready, and crashed when let go at 30 s; held until ready, it ran. So the hold is the
/// longer of the two (it ends as soon as the loader returns).
const MIN_TIMEOUT_MS: u32 = 180_000;

#[cfg(target_arch = "x86_64")]
const PATCH_LEN: usize = 12;
#[cfg(target_arch = "x86")]
const PATCH_LEN: usize = 7;

/// The patched entry point; 0 when not patched (or put back).
static ENTRY: AtomicUsize = AtomicUsize::new(0);

/// The entry point's original bytes.
struct Saved(UnsafeCell<[u8; PATCH_LEN]>);
// SAFETY: written once in `install` (under the loader lock) before the jump that leads to its
// only reader, `gate`, is written.
unsafe impl Sync for Saved {}
static SAVED: Saved = Saved(UnsafeCell::new([0; PATCH_LEN]));

/// The jump to `target` at the entry point: `mov rax, target; jmp rax` (`mov eax` on x86).
fn jump(target: usize) -> [u8; PATCH_LEN] {
    let mut code = [0u8; PATCH_LEN];
    #[cfg(target_arch = "x86_64")]
    {
        code[..2].copy_from_slice(&[0x48, 0xB8]);
        code[2..10].copy_from_slice(&(target as u64).to_le_bytes());
        code[10..].copy_from_slice(&[0xFF, 0xE0]);
    }
    #[cfg(target_arch = "x86")]
    {
        code[0] = 0xB8;
        code[1..5].copy_from_slice(&(target as u32).to_le_bytes());
        code[5..].copy_from_slice(&[0xFF, 0xE0]);
    }
    code
}

/// Write `bytes` over the code at `at`.
///
/// # Safety
/// `at` is `bytes.len()` bytes of mapped code no thread is running.
unsafe fn write_code(at: usize, bytes: &[u8]) -> bool {
    let mut old = 0;
    let ptr = at as *mut c_void;
    // SAFETY: the caller's contract; protections are put back after the write.
    unsafe {
        if VirtualProtect(ptr, bytes.len(), PAGE_EXECUTE_READWRITE, &raw mut old) == 0 {
            return false;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast::<u8>(), bytes.len());
        VirtualProtect(ptr, bytes.len(), old, &raw mut old);
        FlushInstructionCache(GetCurrentProcess(), ptr, bytes.len());
    }
    true
}

/// Point the game's entry point at [`gate`].
pub(super) fn install() {
    // `MOON_RELOADED_GATE=0`: let the game run at once (to compare, or for a game the hold
    // does not suit).
    if std::env::var_os("MOON_RELOADED_GATE").is_some_and(|v| v == "0") {
        super::note("gate: off");
        return;
    }
    // SAFETY: the program's own module, mapped for the life of the process.
    let base = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    if base == 0 {
        return;
    }
    // SAFETY: a mapped image starts with its headers, at least one readable page.
    let headers = unsafe { std::slice::from_raw_parts(base as *const u8, 0x1000) };
    let Some(rva) = entry_rva(headers) else { return };
    let entry = base.saturating_add(rva as usize);
    // SAFETY: `SAVED` is only read by `gate`, which cannot run before the jump below exists.
    unsafe { std::ptr::copy_nonoverlapping(entry as *const u8, SAVED.0.get().cast::<u8>(), PATCH_LEN) };
    ENTRY.store(entry, Ordering::Release);
    // SAFETY: the entry point is mapped code; the main thread is not in it yet (this runs
    // while the process loads its libraries), and if it already ran it is not run again.
    if unsafe { write_code(entry, &jump(gate as *const () as usize)) } {
        super::note(&format!("gate: holding the entry point {entry:#x}"));
    } else {
        ENTRY.store(0, Ordering::Release);
        super::note("gate: the entry point could not be patched");
    }
}

/// Where the game's entry point leads now: wait, put the entry point back, run it.
unsafe extern "system" fn gate(argument: *mut c_void) -> u32 {
    let start = std::time::Instant::now();
    let configured = super::user_config().and_then(|c| crate::paths::setup_timeout(&c)).unwrap_or(0);
    // `MOON_RELOADED_GATE_MS`: another hold, for a test.
    let timeout = std::env::var("MOON_RELOADED_GATE_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| configured.max(MIN_TIMEOUT_MS));
    let ready = super::wait_ready(timeout);
    super::note(&format!(
        "gate: {} after {} ms",
        if ready { "the loader is ready" } else { "timed out, the game goes on" },
        start.elapsed().as_millis()
    ));
    let entry = ENTRY.swap(0, Ordering::AcqRel);
    // SAFETY: `SAVED` holds the original bytes of `entry`; this thread is the only one in it.
    unsafe {
        let saved = *SAVED.0.get();
        write_code(entry, &saved);
        let original = std::mem::transmute::<usize, unsafe extern "system" fn(*mut c_void) -> u32>(entry);
        original(argument)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_jump_names_its_target() {
        let code = jump(0x1122_3344);
        assert_eq!(code[PATCH_LEN - 2..], [0xFF, 0xE0]);
        assert!(code.windows(4).any(|w| w == 0x1122_3344u32.to_le_bytes()));
    }
}
