// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Mod Organizer 2 (https://github.com/ModOrganizer2/modorganizer):
// - src/usvfsconnector.cpp (link order: mods by priority, then overwrite as create target)

//! The hooking backend (Windows): a usvfs-compatible DLL shows the overlay to the game.
//!
//! Mods are linked as whole directories, lowest priority first; the DLL resolves files itself
//! when the game opens them (a later link wins). The overwrite directory is linked last with
//! `CREATETARGET`, so files the game creates land there instead of in the game directory. With
//! [`MountPlan::keep_mods`] the files of mods that it changes land there too, as copies.
//!
//! Recommended DLL: <https://github.com/SARDONYX-sard/vfs> (`usvfs_x64.dll`, a fast drop-in
//! usvfs replacement); MO2's own `usvfs_x64.dll` works too.

mod ffi;
mod logging;
mod process;

use std::{
    ffi::{CString, OsStr},
    os::windows::ffi::OsStrExt as _,
    path::{Path, PathBuf},
};

use moon_overlay::{ExtraKind, MountPlan, Overlay};

use self::ffi::{Api, LINKFLAG_COPYONWRITE, LINKFLAG_CREATETARGET, LINKFLAG_RECURSIVE};
use crate::{
    Backend, LaunchSpec, Running,
    error::{Error, Result},
};

/// Default DLL name in the manager's usvfs directory.
pub const DLL_NAME: &str = "usvfs_x64.dll";

fn default_dll_in(dir: &Path) -> PathBuf {
    let packaged = dir.join("usvfs").join(DLL_NAME);
    let legacy = dir.join(DLL_NAME);
    if packaged.is_file() || !legacy.is_file() { packaged } else { legacy }
}

/// Programs never hooked: MO2's default `executable_blacklist`.
const EXECUTABLE_BLACKLIST: &[&str] = &[
    "Chrome.exe",
    "Firefox.exe",
    "TSVNCache.exe",
    "TGitCache.exe",
    "Steam.exe",
    "GameOverlayUI.exe",
    "Discord.exe",
    "GalaxyClient.exe",
    "Spotify.exe",
    "Brave.exe",
];

#[derive(Debug)]
pub struct UsvfsBackend {
    api: Api,
    instance: CString,
    connected: bool,
    log_level: u8,
    reader: Option<logging::Reader>,
}

impl UsvfsBackend {
    /// Load the DLL. `instance` names the shared memory of this VFS; use one name per manager
    /// instance so two running managers do not see each other's mods.
    ///
    /// # Errors
    /// Fails when the DLL cannot be loaded or lacks a required export.
    pub fn load(dll: &Path, instance: &str) -> Result<Self> {
        let api = Api::load(dll)?;
        let instance = CString::new(instance.replace('\0', "")).unwrap_or_default();
        Ok(Self { api, instance, connected: false, log_level: ffi::LOG_LEVEL_WARNING, reader: None })
    }

    /// Forward shared log records until the backend is dropped. Levels follow
    /// usvfs (debug 0, info 1, warning 2, error 3). Older DLLs may omit logging.
    pub fn capture_logs(&mut self, level: u8, sink: impl Fn(&str) + Send + 'static) {
        self.log_level = level.min(3);
        if self.reader.is_none() {
            self.reader = logging::Reader::start(&self.api, sink);
        }
    }

    /// Prefer the packaged DLL and support older portable installations.
    pub fn default_dll() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        Some(default_dll_in(exe.parent()?))
    }

    fn link(&self, source_path: &Path, target: &Path, flags: u32) -> Result<()> {
        let (source, target) = (wide(source_path.as_os_str()), wide(target.as_os_str()));
        // SAFETY: both strings are NUL-terminated and live for the call.
        let ok = unsafe { (self.api.virtual_link_directory_static)(source.as_ptr(), target.as_ptr(), flags) };
        if ok == 0 {
            // The folder is what the user can act on ("Win32 error 3" alone names none).
            let code = std::io::Error::last_os_error();
            Err(Error::Io { path: source_path.to_path_buf(), source: code })
        } else {
            Ok(())
        }
    }
}

impl UsvfsBackend {
    /// A 32-bit program is hooked through `usvfs_proxy_x86.exe`, which loads `usvfs_x86.dll`;
    /// both must sit next to the 64-bit DLL, or the program starts without mods. Say so first.
    fn check_32_bit(&self, program: &Path) -> Result<()> {
        if !is_32_bit(program) {
            return Ok(());
        }
        let dir = self.api.path.parent().unwrap_or(Path::new(""));
        let missing: Vec<&str> =
            ["usvfs_x86.dll", "usvfs_proxy_x86.exe"].into_iter().filter(|f| !dir.join(f).is_file()).collect();
        if missing.is_empty() {
            return Ok(());
        }
        Err(Error::Library {
            path: self.api.path.clone(),
            message: format!(
                "{} is a 32-bit program: put {} in {}",
                program.display(),
                missing.join(" and "),
                dir.display()
            ),
        })
    }

    /// The link flags of the directory that takes the program's files.
    fn overwrite_flags(&self, plan: &MountPlan) -> Result<u32> {
        let flags = LINKFLAG_RECURSIVE | LINKFLAG_CREATETARGET;
        if !plan.keep_mods {
            return Ok(flags);
        }
        if !self.api.supports_link_flag(LINKFLAG_COPYONWRITE) {
            // Running anyway would change the mods the user wants kept.
            return Err(Error::Library {
                path: self.api.path.clone(),
                message: "this DLL cannot keep the mods' files unchanged: update it, or turn that option of the \
                          program off"
                    .into(),
            });
        }
        Ok(flags | LINKFLAG_COPYONWRITE)
    }

    fn link_file(&self, source: &Path, target: &Path) -> Result<()> {
        let Some(link_file) = self.api.virtual_link_file else {
            return Err(Error::Library {
                path: self.api.path.clone(),
                message: "usvfsVirtualLinkFile is not exported: profile-local INIs need it".into(),
            });
        };
        let (source, target) = (wide(source.as_os_str()), wide(target.as_os_str()));
        // SAFETY: both strings are NUL-terminated and live for the call.
        let ok = unsafe { link_file(source.as_ptr(), target.as_ptr(), 0) };
        if ok == 0 { Err(last_error("usvfsVirtualLinkFile")) } else { Ok(()) }
    }
}

impl Backend for UsvfsBackend {
    fn name(&self) -> &'static str {
        "usvfs"
    }

    fn mount(&mut self, plan: &MountPlan, _overlay: &Overlay) -> Result<()> {
        let overwrite_flags = self.overwrite_flags(plan)?;
        if !self.connected {
            if !self.api.create(&self.instance, self.log_level) {
                return Err(last_error("usvfsCreateVFS"));
            }
            self.connected = true;
        }
        // SAFETY: no arguments; valid after usvfsCreateVFS.
        unsafe { (self.api.clear_virtual_mappings)() };
        if let Some(clear) = self.api.clear_library_force_loads {
            // SAFETY: as above.
            unsafe { clear() };
        }
        // MO2's default blacklist: programs a game starts or that inject into it (Steam's
        // overlay is started by the game with its process id) must not be hooked; hooking
        // them is what MO2 avoids, and games crash at start when they are.
        if let (Some(clear), Some(add)) = (self.api.clear_executable_blacklist, self.api.blacklist_executable) {
            // SAFETY: no arguments; valid after usvfsCreateVFS.
            unsafe { clear() };
            for name in EXECUTABLE_BLACKLIST {
                let name = wide(std::ffi::OsStr::new(name));
                // SAFETY: NUL-terminated and live for the call; usvfs copies it.
                unsafe { add(name.as_ptr()) };
            }
        }
        // usvfs lists the source to link it and fails on a missing one (error 3): a mod in the
        // list whose folder is gone gives nothing, as in MO2, and does not stop the launch.
        for layer in plan.layers.iter().filter(|l| l.is_dir()) {
            match (plan.nested, layer.file_name()) {
                // Reloaded-II: each mod in a folder of its own below the target.
                (true, Some(name)) => self.link(layer, &plan.target.join(name), LINKFLAG_RECURSIVE)?,
                _ => self.link(layer, &plan.target, LINKFLAG_RECURSIVE)?,
            }
        }
        if let Some(overwrite) = &plan.overwrite {
            // Created on first launch, not with the instance: the user picks where data goes.
            std::fs::create_dir_all(overwrite)
                .map_err(|source| crate::error::Error::Io { path: overwrite.clone(), source })?;
            if plan.nested {
                // Reloaded-II: what the VFS shows is only the profile's mod folders; the other
                // folders of the mods folder are Reloaded-II's own mods, which write caches and
                // staging folders there and must find them on the next run as they left them.
                // So only the shown folders' writes go to the overwrite folder, by name (the
                // same place as when it covers the whole target).
                for name in plan.layers.iter().filter(|l| l.is_dir()).filter_map(|l| l.file_name()) {
                    let source = overwrite.join(name);
                    std::fs::create_dir_all(&source)
                        .map_err(|e| crate::error::Error::Io { path: source.clone(), source: e })?;
                    self.link(&source, &plan.target.join(name), overwrite_flags)?;
                }
                // What a previous run left at the top of the overwrite folder still shows.
                self.link(overwrite, &plan.target, LINKFLAG_RECURSIVE)?;
            } else {
                self.link(overwrite, &plan.target, overwrite_flags)?;
            }
        }
        for extra in &plan.extra {
            match extra.kind {
                ExtraKind::File => self.link_file(&extra.source, &extra.target)?,
                ExtraKind::Folder => {
                    std::fs::create_dir_all(&extra.source)
                        .map_err(|source| crate::error::Error::Io { path: extra.source.clone(), source })?;
                    self.link(&extra.source, &extra.target, LINKFLAG_RECURSIVE | LINKFLAG_CREATETARGET)?;
                }
            }
        }
        Ok(())
    }

    fn launch(&mut self, spec: &LaunchSpec) -> Result<Running> {
        self.check_32_bit(&spec.program)?;
        process::create_hooked(&self.api, spec)
    }

    fn hooked_processes(&self) -> Vec<u32> {
        let Some(list) = self.api.get_vfs_process_list else { return Vec::new() };
        if !self.connected {
            return Vec::new();
        }
        let mut ids = vec![0u32; 256];
        let mut count = ids.len();
        // SAFETY: `ids` holds `count` slots; the DLL writes at most that many and the count.
        let ok = unsafe { list(&raw mut count, ids.as_mut_ptr()) };
        if ok == 0 {
            return Vec::new();
        }
        ids.truncate(count.min(256));
        let ours = std::process::id();
        ids.retain(|&id| id != 0 && id != ours);
        ids
    }

    fn force_load(&mut self, process: &OsStr, libraries: &[PathBuf]) -> bool {
        let Some(force) = self.api.force_load_library.filter(|_| self.connected) else { return false };
        let process = wide(process);
        for library in libraries {
            let library = wide(library.as_os_str());
            // SAFETY: both strings are NUL-terminated and live for the call; usvfs copies them.
            unsafe { force(process.as_ptr(), library.as_ptr()) };
        }
        true
    }

    fn unmount(&mut self) -> Result<()> {
        if std::mem::take(&mut self.connected) {
            // SAFETY: no arguments; balanced with the usvfsCreateVFS in `mount`.
            unsafe { (self.api.disconnect_vfs)() };
        }
        Ok(())
    }
}

impl Drop for UsvfsBackend {
    fn drop(&mut self) {
        let _ = self.unmount();
    }
}

/// Whether `program` is a 32-bit x86 Windows executable (PE machine `IMAGE_FILE_MACHINE_I386`).
fn is_32_bit(program: &Path) -> bool {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let read = || -> std::io::Result<bool> {
        let mut file = std::fs::File::open(program)?;
        let mut dos = [0u8; 0x40];
        file.read_exact(&mut dos)?;
        let pe = u32::from_le_bytes([dos[0x3C], dos[0x3D], dos[0x3E], dos[0x3F]]);
        file.seek(SeekFrom::Start(u64::from(pe)))?;
        let mut head = [0u8; 6];
        file.read_exact(&mut head)?;
        Ok(&head[..4] == b"PE\0\0" && u16::from_le_bytes([head[4], head[5]]) == 0x14C)
    };
    read().unwrap_or(false)
}

/// A NUL-terminated UTF-16 copy of an OS string.
pub(crate) fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(Some(0)).collect()
}

pub(crate) fn last_error(call: &'static str) -> Error {
    let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
    Error::Usvfs { call, code }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packaged_dll_takes_precedence_over_legacy_layout() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let legacy = root.join(DLL_NAME);
        let packaged = root.join("usvfs/usvfs_x64.dll");
        assert_eq!(default_dll_in(root), packaged);

        std::fs::write(&legacy, []).unwrap();
        assert_eq!(default_dll_in(root), legacy);

        std::fs::create_dir(root.join("usvfs")).unwrap();
        std::fs::write(&packaged, []).unwrap();
        assert_eq!(default_dll_in(root), packaged);
    }

    /// A program appends to a file of a mod, below the target.
    #[test]
    #[ignore = "set MOON_TEST_USVFS_DLL to a usvfs DLL"]
    fn writes_go_to_copies_or_the_mount_is_refused() {
        let dll = PathBuf::from(std::env::var_os("MOON_TEST_USVFS_DLL").unwrap());
        let tmp = tempfile::tempdir().unwrap();
        let dir = |name: &str| {
            let dir = tmp.path().join(name);
            std::fs::create_dir(&dir).unwrap();
            dir
        };
        let (target, layer, output) = (dir("data"), dir("mod"), dir("output"));
        std::fs::write(layer.join("a.txt"), "mod\n").unwrap();

        let mut backend = UsvfsBackend::load(&dll, &format!("moon_keep_test_{}", std::process::id())).unwrap();
        let plan = MountPlan {
            target: target.clone(),
            layers: vec![layer.clone()],
            overwrite: Some(output.clone()),
            keep_mods: true,
            ..MountPlan::default()
        };
        let mounted = backend.mount(&plan, &Overlay::default());
        if !backend.api.supports_link_flag(LINKFLAG_COPYONWRITE) {
            assert!(matches!(mounted, Err(Error::Library { .. })), "{mounted:?}");
            return;
        }
        mounted.unwrap();

        let spec = LaunchSpec {
            program: std::env::var_os("ComSpec").unwrap().into(),
            args: ["/c", "echo", "more>>a.txt"].map(Into::into).into(),
            cwd: Some(target),
            env: Vec::new(),
        };
        backend.launch(&spec).unwrap().wait().unwrap();
        let read = |dir: &Path| std::fs::read_to_string(dir.join("a.txt")).unwrap().replace('\r', "");
        assert_eq!((read(&layer).as_str(), read(&output).as_str()), ("mod\n", "mod\nmore\n"));
    }
}
