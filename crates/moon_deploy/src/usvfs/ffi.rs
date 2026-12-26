// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to usvfs (https://github.com/ModOrganizer2/usvfs):
// - include/usvfs/usvfs.h
// - include/usvfs/usvfsparameters.h

//! The usvfs C ABI, resolved from a DLL at run time.
//!
//! Only the calls a mod manager needs are bound. The parameter block is treated as opaque and
//! filled through its setter functions, so this code does not depend on the struct layout, which
//! differs between usvfs versions.

use std::{
    ffi::{CStr, c_char, c_void},
    path::{Path, PathBuf},
};

use libloading::Library;
use windows_sys::{
    Win32::System::Threading::{PROCESS_INFORMATION, STARTUPINFOW},
    core::BOOL,
};

use crate::error::{Error, Result};

/// `LINKFLAG_*` of `usvfs.h`.
pub(super) const LINKFLAG_CREATETARGET: u32 = 0x4;
pub(super) const LINKFLAG_RECURSIVE: u32 = 0x8;
/// Only SARDONYX-sard/vfs (after 0.1.1) has it: with `CREATETARGET`, files of the other links
/// are copied there before they are changed. A DLL without it ignores the flag silently, so ask
/// [`Api::supports_link_flag`] first.
pub(super) const LINKFLAG_COPYONWRITE: u32 = 0x1000_0000;

/// `LogLevel::Warning`: enough to diagnose failures without slowing every hooked call.
pub(super) const LOG_LEVEL_WARNING: u8 = 2;

type Params = c_void;
pub(super) type ReadLog = unsafe extern "system" fn(*mut c_char, usize, bool) -> bool;

/// Function pointers of a loaded usvfs DLL.
///
/// The pointers are plain copies; they stay valid because the DLL is never unloaded: usvfs
/// keeps threads and hooks of its own, and unloading it under them crashes the manager (MO2
/// links it for good, too).
pub(super) struct Api {
    pub create_parameters: unsafe extern "C" fn() -> *mut Params,
    pub free_parameters: unsafe extern "C" fn(*mut Params),
    pub set_instance_name: unsafe extern "C" fn(*mut Params, *const c_char),
    pub set_log_level: unsafe extern "C" fn(*mut Params, u8),
    pub init_logging: Option<unsafe extern "system" fn(bool)>,
    pub read_log: Option<ReadLog>,
    pub create_vfs: unsafe extern "system" fn(*const Params) -> BOOL,
    pub disconnect_vfs: unsafe extern "system" fn(),
    pub clear_virtual_mappings: unsafe extern "system" fn(),
    pub virtual_link_directory_static: unsafe extern "system" fn(*const u16, *const u16, u32) -> BOOL,
    /// `usvfsVirtualLinkFile`; optional, as compatible DLLs may not export it.
    pub virtual_link_file: Option<unsafe extern "system" fn(*const u16, *const u16, u32) -> BOOL>,
    /// `usvfsForceLoadLibrary(process name, library)`; optional.
    pub force_load_library: Option<unsafe extern "system" fn(*const u16, *const u16)>,
    /// `usvfsClearLibraryForceLoads`; optional, with the call above.
    pub clear_library_force_loads: Option<unsafe extern "system" fn()>,
    /// `usvfsClearExecutableBlacklist`; optional, with the call below.
    pub clear_executable_blacklist: Option<unsafe extern "system" fn()>,
    /// `usvfsBlacklistExecutable(name)`: a program of that name is started without hooks.
    pub blacklist_executable: Option<unsafe extern "system" fn(*const u16)>,
    /// `usvfsGetVFSProcessList(count in/out, ids)`; optional.
    pub get_vfs_process_list: Option<unsafe extern "system" fn(*mut usize, *mut u32) -> BOOL>,
    /// `vfsSupportedLinkFlags`; optional, not in usvfs.
    supported_link_flags: Option<unsafe extern "system" fn() -> u32>,
    #[allow(clippy::type_complexity)]
    pub create_process_hooked: unsafe extern "system" fn(
        *const u16,
        *mut u16,
        *const c_void,
        *const c_void,
        BOOL,
        u32,
        *const c_void,
        *const u16,
        *const STARTUPINFOW,
        *mut PROCESS_INFORMATION,
    ) -> BOOL,
    pub path: PathBuf,
    _lib: std::mem::ManuallyDrop<Library>,
}

impl std::fmt::Debug for Api {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Api").field("path", &self.path).finish_non_exhaustive()
    }
}

impl Api {
    /// Load `usvfs_x64.dll` (or a compatible DLL) and resolve every export.
    pub(super) fn load(path: &Path) -> Result<Self> {
        let err = |message: String| Error::Library { path: path.to_path_buf(), message };
        // SAFETY: loading runs the DLL's initialisation; we trust the DLL the user configured,
        // as MO2 does with its own usvfs.
        let lib = unsafe { Library::new(path) }.map_err(|e| err(e.to_string()))?;

        macro_rules! sym {
            ($name:literal) => {
                // SAFETY: the type at each use matches the declaration in `usvfs.h`.
                *unsafe { lib.get($name) }.map_err(|e| err(format!("{}: {e}", $name)))?
            };
        }
        Ok(Self {
            create_parameters: sym!("usvfsCreateParameters"),
            free_parameters: sym!("usvfsFreeParameters"),
            set_instance_name: sym!("usvfsSetInstanceName"),
            set_log_level: sym!("usvfsSetLogLevel"),
            // SAFETY: optional exports with the signatures from usvfs.h.
            init_logging: unsafe { lib.get(b"usvfsInitLogging") }.ok().map(|s| *s),
            // SAFETY: as above.
            read_log: unsafe { lib.get(b"usvfsGetLogMessages") }.ok().map(|s| *s),
            create_vfs: sym!("usvfsCreateVFS"),
            disconnect_vfs: sym!("usvfsDisconnectVFS"),
            clear_virtual_mappings: sym!("usvfsClearVirtualMappings"),
            virtual_link_directory_static: sym!("usvfsVirtualLinkDirectoryStatic"),
            // SAFETY: the type matches the declaration in `usvfs.h`.
            virtual_link_file: unsafe { lib.get(b"usvfsVirtualLinkFile") }.ok().map(|s| *s),
            create_process_hooked: sym!("usvfsCreateProcessHooked"),
            // SAFETY: the type matches the declaration in `usvfs.h`.
            get_vfs_process_list: unsafe { lib.get(b"usvfsGetVFSProcessList") }.ok().map(|s| *s),
            // SAFETY: the types match the declarations in `usvfs.h`.
            force_load_library: unsafe { lib.get(b"usvfsForceLoadLibrary") }.ok().map(|s| *s),
            // SAFETY: as above.
            clear_library_force_loads: unsafe { lib.get(b"usvfsClearLibraryForceLoads") }.ok().map(|s| *s),
            // SAFETY: the types match the declarations in `usvfs.h`.
            clear_executable_blacklist: unsafe { lib.get(b"usvfsClearExecutableBlacklist") }.ok().map(|s| *s),
            // SAFETY: as above.
            blacklist_executable: unsafe { lib.get(b"usvfsBlacklistExecutable") }.ok().map(|s| *s),
            // SAFETY: the type matches the declaration in SARDONYX-sard/vfs.
            supported_link_flags: unsafe { lib.get(b"vfsSupportedLinkFlags") }.ok().map(|s| *s),
            path: path.to_path_buf(),
            _lib: std::mem::ManuallyDrop::new(lib),
        })
    }

    /// Whether the DLL says that it understands `flag`. usvfs says nothing of its flags.
    pub(super) fn supports_link_flag(&self, flag: u32) -> bool {
        // SAFETY: no arguments, and the DLL stays loaded.
        self.supported_link_flags.is_some_and(|flags| unsafe { flags() } & flag != 0)
    }

    /// `usvfsCreateVFS` with a fresh parameter block for `instance`.
    pub(super) fn create(&self, instance: &CStr, level: u8) -> bool {
        // SAFETY: the parameter block is created, used and freed within this call, and
        // `instance` is NUL-terminated.
        unsafe {
            let params = (self.create_parameters)();
            if params.is_null() {
                return false;
            }
            (self.set_instance_name)(params, instance.as_ptr());
            (self.set_log_level)(params, level);
            let ok = (self.create_vfs)(params) != 0;
            (self.free_parameters)(params);
            ok
        }
    }
}
