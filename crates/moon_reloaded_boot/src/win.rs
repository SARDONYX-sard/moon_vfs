// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Reloaded-II (GPL-3.0, https://github.com/Reloaded-Project/Reloaded-II):
// - source/Reloaded.Mod.Loader.Bootstrapper/dllmain.cpp (`DllMain`, the "already loaded"
//   mappings, `InitializeASI`)
// - source/Reloaded.Mod.Loader.Bootstrapper/CoreCLR.cpp (hostfxr calls)
// - source/Reloaded.Mod.Loader.Bootstrapper/core-setup/hostfxr.h (signatures, delegate types)
// - source/Reloaded.Mod.Shared/EntryPointParameters.cs (the parameter block, version 8)

//! The Windows part: `DllMain`, starting .NET, and calling the loader.

mod gate;

use std::{
    cell::UnsafeCell,
    ffi::{OsStr, OsString, c_void},
    os::windows::ffi::{OsStrExt as _, OsStringExt as _},
    path::{Path, PathBuf},
    sync::atomic::{AtomicPtr, Ordering},
};

use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, HMODULE, INVALID_HANDLE_VALUE},
    System::{
        LibraryLoader::{GetModuleFileNameW, GetProcAddress, LoadLibraryW},
        Memory::{CreateFileMappingW, FILE_MAP_ALL_ACCESS, OpenFileMappingW, PAGE_READWRITE},
        Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
        SystemServices::DLL_PROCESS_ATTACH,
        Threading::{CreateEventW, GetCurrentProcessId, INFINITE, SetEvent, WaitForSingleObject},
    },
    UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
};

use crate::paths::{Loader, hostfxr_in};

/// `EntryPointParameters::CurrentVersion` of the loader.
const PARAMETERS_VERSION: i32 = 8;
/// `EntryPointFlags::LoadedExternally`.
const LOADED_EXTERNALLY: i32 = 1;
/// `hostfxr_delegate_type::hdt_load_assembly_and_get_function_pointer`.
const HDT_LOAD_ASSEMBLY_AND_GET_FUNCTION_POINTER: i32 = 5;

type InitForConfig = unsafe extern "system" fn(*const u16, *const c_void, *mut *mut c_void) -> i32;
type GetDelegate = unsafe extern "system" fn(*mut c_void, i32, *mut *mut c_void) -> i32;
type Close = unsafe extern "system" fn(*mut c_void) -> i32;
type LoadAssembly =
    unsafe extern "system" fn(*const u16, *const u16, *const u16, *const u16, *mut c_void, *mut *mut c_void) -> i32;
type EntryPoint = unsafe extern "system" fn(*mut c_void, i32) -> i32;

/// The loader's `EntryPointParameters`.
#[repr(C)]
struct Parameters {
    version: i32,
    flags: i32,
    dll_path: *mut u16,
}

/// A static the init thread and `InitializeASI` both write to; the loader copies it at once.
struct Shared(UnsafeCell<Parameters>);
// SAFETY: written before the loader reads it, or (the ASI flag) a single aligned `i32` store,
// as Reloaded-II's own bootstrapper does.
unsafe impl Sync for Shared {}

static PARAMETERS: Shared =
    Shared(UnsafeCell::new(Parameters { version: PARAMETERS_VERSION, flags: 0, dll_path: std::ptr::null_mut() }));
/// This DLL.
static MODULE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
/// Set when the loader returned (or failed): what the game's entry point waits for.
static READY: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// The DLL's entry point: under the loader lock, so it only prepares and starts a thread.
///
/// # Safety
/// Called by Windows.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "system" fn DllMain(module: HMODULE, reason: u32, _reserved: *mut c_void) -> i32 {
    if reason == DLL_PROCESS_ATTACH {
        let _ = std::panic::catch_unwind(|| attach(module));
    }
    1
}

/// For Ultimate ASI Loader: wait for the loader before the game goes on.
///
/// # Safety
/// Called by an ASI loader, after `DllMain`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn InitializeASI() {
    // SAFETY: one aligned `i32` field of the static block; see `Shared`.
    unsafe { (*PARAMETERS.0.get()).flags |= LOADED_EXTERNALLY };
    let _ = wait_ready(INFINITE);
}

fn attach(module: HMODULE) {
    // SAFETY: no arguments.
    let pid = unsafe { GetCurrentProcessId() };
    let server = wide(OsStr::new(&format!("Reloaded-Mod-Loader-Server-PID-{pid}")));
    let ours = wide(OsStr::new(&format!("Reloaded-Mod-Loader-Bootstrapper-PID-{pid}")));
    // Another bootstrapper (Reloaded-II's own, deployed as an ASI plugin) got here first.
    if mapping_exists(&server) || mapping_exists(&ours) {
        return;
    }
    // SAFETY: a named page-file mapping; the handle is kept for the life of the process.
    unsafe { CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), PAGE_READWRITE, 0, 4, ours.as_ptr()) };
    MODULE.store(module, Ordering::Release);
    // SAFETY: a manual-reset event, unnamed, not set; kept for the life of the process.
    let ready = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    READY.store(ready, Ordering::Release);
    gate::install();
    // Starts once the loader lock is let go: .NET cannot start under it.
    let spawned = std::thread::Builder::new().name("moon-reloaded-boot".into()).spawn(|| {
        let result = std::panic::catch_unwind(run).unwrap_or_else(|_| Err("the bootstrapper panicked".into()));
        if let Some(ready) = ready_event() {
            // SAFETY: the event made in `attach`.
            unsafe { SetEvent(ready) };
        }
        match result {
            Ok(()) => note("the loader returned"),
            Err(message) => {
                note(&message);
                show_error(&message);
            }
        }
    });
    if spawned.is_err()
        && let Some(ready) = ready_event()
    {
        // SAFETY: as above; nothing will set it otherwise.
        unsafe { SetEvent(ready) };
    }
}

fn mapping_exists(name: &[u16]) -> bool {
    // SAFETY: `name` is NUL-terminated.
    let handle = unsafe { OpenFileMappingW(FILE_MAP_ALL_ACCESS, 0, name.as_ptr()) };
    if handle.is_null() {
        return false;
    }
    // SAFETY: the handle just opened.
    unsafe { CloseHandle(handle) };
    true
}

fn ready_event() -> Option<HANDLE> {
    Some(READY.load(Ordering::Acquire)).filter(|h| !h.is_null())
}

/// Wait at most `ms` for the loader; at once when it never started. Whether it was ready.
pub(crate) fn wait_ready(ms: u32) -> bool {
    ready_event().is_none_or(|ready| {
        // SAFETY: the event made in `attach`, never closed.
        unsafe { WaitForSingleObject(ready, ms) == 0 }
    })
}

/// A line in `%TEMP%/moon_reloaded_boot.log`: what the bootstrapper did, for a user (or a
/// test) to see why mods did or did not load.
pub(crate) fn note(line: &str) {
    use std::io::Write as _;
    let path = std::env::temp_dir().join("moon_reloaded_boot.log");
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        // SAFETY: no arguments.
        let pid = unsafe { GetCurrentProcessId() };
        // One write: the init thread and the game's main thread both note.
        let _ = file.write_all(format!("[{pid}] {line}\n").as_bytes());
    }
}

/// Start .NET and the loader.
fn run() -> Result<(), String> {
    let module = module_path().ok_or("cannot read the bootstrapper's own path")?;
    let loader = find_loader(&module)?;
    let fxr = find_hostfxr()
        .ok_or("the .NET runtime was not found (hostfxr.dll). Install the .NET Desktop Runtime the loader needs.")?;
    let fxr_wide = wide(fxr.as_os_str());
    // SAFETY: a NUL-terminated path; the library stays loaded for the life of the process.
    let lib = unsafe { LoadLibraryW(fxr_wide.as_ptr()) };
    if lib.is_null() {
        return Err(format!("cannot load {}", fxr.display()));
    }
    let export = |name: &[u8]| {
        // SAFETY: `lib` is loaded; `name` is NUL-terminated.
        unsafe { GetProcAddress(lib, name.as_ptr()) }.ok_or_else(|| format!("{} has no {name:?}", fxr.display()))
    };
    // SAFETY: the exports have these signatures (hostfxr.h).
    let (init, get_delegate, close) = unsafe {
        (
            std::mem::transmute::<unsafe extern "system" fn() -> isize, InitForConfig>(export(
                b"hostfxr_initialize_for_runtime_config\0",
            )?),
            std::mem::transmute::<unsafe extern "system" fn() -> isize, GetDelegate>(export(
                b"hostfxr_get_runtime_delegate\0",
            )?),
            std::mem::transmute::<unsafe extern "system" fn() -> isize, Close>(export(b"hostfxr_close\0")?),
        )
    };
    let config = wide(loader.runtime_config.as_os_str());
    let mut context = std::ptr::null_mut();
    // SAFETY: a NUL-terminated path, no parameters, and an out pointer.
    let rc = unsafe { init(config.as_ptr(), std::ptr::null(), &raw mut context) };
    if rc < 0 || context.is_null() {
        if !context.is_null() {
            // SAFETY: the context `init` gave.
            unsafe { close(context) };
        }
        return Err(format!(
            "failed to start the .NET runtime for {} (error {rc:#x}). Install the .NET Desktop Runtime it names.",
            loader.runtime_config.display()
        ));
    }
    let mut load: *mut c_void = std::ptr::null_mut();
    // SAFETY: the context is initialized; out pointer for the delegate; closed right after.
    let rc = unsafe {
        let rc = get_delegate(context, HDT_LOAD_ASSEMBLY_AND_GET_FUNCTION_POINTER, &raw mut load);
        close(context);
        rc
    };
    if rc < 0 || load.is_null() {
        return Err(format!("the .NET runtime gave no assembly loader (error {rc:#x})"));
    }
    // SAFETY: the delegate of that type has this signature (coreclr_delegates.h).
    let load = unsafe { std::mem::transmute::<*mut c_void, LoadAssembly>(load) };
    let (dll, type_name, method) = (
        wide(loader.dll.as_os_str()),
        wide(OsStr::new("Reloaded.Mod.Loader.EntryPoint, Reloaded.Mod.Loader")),
        wide(OsStr::new("Initialize")),
    );
    let mut entry: *mut c_void = std::ptr::null_mut();
    // SAFETY: NUL-terminated strings, the default delegate type, and an out pointer.
    let rc = unsafe {
        load(dll.as_ptr(), type_name.as_ptr(), method.as_ptr(), std::ptr::null(), std::ptr::null_mut(), &raw mut entry)
    };
    if rc != 0 || entry.is_null() {
        return Err(format!("cannot load {} (error {rc:#x})", loader.dll.display()));
    }
    // SAFETY: `Initialize(IntPtr, int)` as the default component entry point.
    let entry = unsafe { std::mem::transmute::<*mut c_void, EntryPoint>(entry) };
    let path: &'static mut [u16] = wide(module.as_os_str()).leak();
    let parameters = PARAMETERS.0.get();
    // SAFETY: the static block, read by the loader during the call and copied; the path is
    // leaked so it outlives the loader's use of it.
    unsafe {
        (*parameters).dll_path = path.as_mut_ptr();
        entry(parameters.cast(), size_of::<Parameters>() as i32);
    }
    Ok(())
}

/// The loader next to this DLL, else the one Reloaded-II's configuration names.
fn find_loader(module: &Path) -> Result<Loader, String> {
    if let Some(loader) = module.parent().and_then(Loader::in_dir) {
        return Ok(loader);
    }
    user_config().and_then(|c| Loader::from_config(&c, cfg!(target_pointer_width = "64"))).ok_or_else(|| {
        format!("Reloaded.Mod.Loader.dll was not found next to {} nor in Reloaded-II's configuration", module.display())
    })
}

/// Reloaded-II's `ReloadedII.json`, when there is one.
pub(crate) fn user_config() -> Option<Vec<u8>> {
    let path = PathBuf::from(std::env::var_os("APPDATA")?).join("Reloaded-Mod-Loader-II").join("ReloadedII.json");
    std::fs::read(path).ok()
}

/// `hostfxr.dll` for this process's bitness: `DOTNET_ROOT`, the installer's registry key,
/// then the default folder.
fn find_hostfxr() -> Option<PathBuf> {
    let x64 = cfg!(target_pointer_width = "64");
    let env_root = std::env::var_os(if x64 { "DOTNET_ROOT" } else { "DOTNET_ROOT(x86)" })
        .or_else(|| std::env::var_os("DOTNET_ROOT"))
        .map(PathBuf::from);
    let arch = if x64 { "x64" } else { "x86" };
    let registry = registry_string(&format!(r"SOFTWARE\dotnet\Setup\InstalledVersions\{arch}"), "InstallLocation");
    // A 32-bit process sees the 32-bit Program Files here.
    let default = std::env::var_os("ProgramFiles").map(|p| PathBuf::from(p).join("dotnet"));
    [env_root, registry.map(PathBuf::from), default].into_iter().flatten().find_map(|root| hostfxr_in(&root))
}

fn registry_string(key: &str, value: &str) -> Option<OsString> {
    let (key, value) = (wide(OsStr::new(key)), wide(OsStr::new(value)));
    let mut buffer = vec![0u16; 1024];
    let mut size = size_of_val(&buffer[..]) as u32;
    // SAFETY: NUL-terminated names; `buffer` holds `size` bytes.
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &raw mut size,
        )
    };
    if rc != 0 {
        return None;
    }
    let len = (size as usize).div_euclid(2).saturating_sub(1).min(buffer.len());
    Some(OsString::from_wide(&buffer[..len]))
}

fn module_path() -> Option<PathBuf> {
    let mut buffer = vec![0u16; 32_768];
    // SAFETY: `buffer` holds its length in characters.
    let len = unsafe { GetModuleFileNameW(MODULE.load(Ordering::Acquire), buffer.as_mut_ptr(), buffer.len() as u32) };
    (len != 0).then(|| PathBuf::from(OsString::from_wide(&buffer[..len as usize])))
}

fn show_error(message: &str) {
    let text = wide(OsStr::new(message));
    let title = wide(OsStr::new("[moon_vfs] Reloaded-II could not be loaded"));
    // SAFETY: NUL-terminated strings, no owner window.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR) };
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}
