//! The backend a run mounts with.

use std::path::PathBuf;

use moon_deploy::Backend;
use moon_deploy::link::LinkBackend;

use crate::settings::BackendChoice;

/// The backend `choice` names; Automatic falls back to links without the usvfs DLL.
#[allow(clippy::needless_pass_by_value)]
pub(super) fn make(
    choice: BackendChoice,
    link_mode: moon_deploy::link::LinkMode,
    dll: Option<PathBuf>,
    state_dir: &std::path::Path,
    level: crate::settings::LogLevel,
    sink: crate::ui::log_window::LogSink,
) -> Result<Box<dyn Backend>, String> {
    let link = || Ok(Box::new(LinkBackend::new(state_dir, link_mode)) as Box<dyn Backend>);
    match choice {
        BackendChoice::Link => link(),
        #[cfg(windows)]
        BackendChoice::Steam => link(),
        #[cfg(not(windows))]
        BackendChoice::Steam => Err("Steam launch requires Windows".into()),
        #[cfg(windows)]
        BackendChoice::Usvfs | BackendChoice::Auto => {
            use moon_deploy::usvfs::UsvfsBackend;
            let dll = dll.or_else(UsvfsBackend::default_dll);
            match dll {
                Some(dll) if dll.is_file() => UsvfsBackend::load(&dll, "moon_vfs")
                    .map(|mut b| {
                        b.capture_logs(level as u8, sink);
                        Box::new(b) as Box<dyn Backend>
                    })
                    .map_err(|e| e.to_string()),
                _ if choice == BackendChoice::Auto => link(),
                Some(dll) => Err(format!("DLL not found: {}", dll.display())),
                None => Err("Cannot locate the executable directory for usvfs".into()),
            }
        }
        #[cfg(not(windows))]
        BackendChoice::Usvfs | BackendChoice::Auto => {
            let _ = (dll, level, sink);
            link()
        }
    }
}
