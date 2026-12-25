//! moon_vfs GUI.
//!
//! * [`app`]: state, frame loop and the actions the UI triggers.
//! * [`ui`]: drawing (title bar, toolbar, mod grid, side panel, dialogs).
//! * [`plugin_api`]: the traits of grid columns, side panels and tools.
//! * [`builtin`]: the built-in columns, panels and tools, written against [`plugin_api`].
//! * [`jobs`]: background work (scans, running games).

// No console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(test)]
mod alloc_profile;
mod app;
mod builtin;
mod jobs;
mod plugin_api;
mod settings;
mod ui;

use moon_core::AppHome;

// Tests count allocations with their own allocator (see `alloc_profile`).
#[cfg(all(feature = "mimalloc", not(test)))]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;
#[cfg(all(feature = "mimalloc", test))]
use mimalloc as _;

/// Run the tests of the plugin in `dir`; the exit code is 1 when one failed.
fn test_plugin(dir: &std::path::Path) -> i32 {
    // A release build has no console of its own: print to the one it was started from.
    #[cfg(windows)]
    // SAFETY: no arguments to uphold; failing (no parent console) only loses the output.
    unsafe {
        windows_sys::Win32::System::Console::AttachConsole(windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS);
    }
    let summary = moon_lua::testing::run(dir);
    print!("{}", summary.report);
    i32::from(summary.failed > 0 || summary.passed == 0)
}

/// The program's name wherever people read it: window titles, the title bar, texts that name
/// it (`{app}` in the locales). The executable and the data folder keep `moon_vfs`.
pub(crate) const APP_NAME: &str = "Moon VFS";

/// The window title: the name and the version.
pub(crate) fn app_title() -> String {
    format!("{APP_NAME} v{}", env!("CARGO_PKG_VERSION"))
}

fn main() -> eframe::Result {
    // `moon_vfs --test-plugin <dir>`: a plugin's tests, for its author's CI; no window.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, dir] = args.as_slice()
        && flag == "--test-plugin"
    {
        std::process::exit(test_plugin(std::path::Path::new(dir)));
    }
    // Next to the executable, or in the working directory when that is not writable
    // (installed under Program Files).
    let (home, move_error) = AppHome::locate()
        .or_else(|_| AppHome::open(moon_core::home::HOME_DIR_NAME).map(|h| (h, None)))
        .map_err(|e| eframe::Error::AppCreation(Box::new(e)))?;
    let (settings, load_error) = settings::GuiSettings::load(&home);
    // A failed home move is told first: the old home is in use.
    let load_error = move_error.map(|e| format!("Moving the data folder failed: {e}")).or(load_error);
    let startup = app::shortcut::Startup::parse(std::env::args().skip(1));
    // A link from the browser goes to the open window, if any: no second window.
    if let Some(link) = &startup.nxm
        && app::nxm_ipc::forward(home.root(), link)
    {
        return Ok(());
    }

    let geometry = settings.window.filter(|w| w.size[0] >= 720.0 && w.size[1] >= 440.0);
    let viewport = egui::ViewportBuilder::default()
        .with_title(app_title())
        .with_app_id("moon_vfs")
        .with_inner_size(geometry.map_or([1180.0, 760.0], |w| w.size))
        .with_min_inner_size([720.0, 440.0])
        .with_transparent(settings.transparent)
        .with_decorations(!settings.custom_title_bar)
        .with_resizable(true);
    // The last place of the window. A position on a monitor that is gone is moved back by
    // the OS (Windows and macOS both keep windows reachable).
    let viewport = match geometry {
        Some(w) => viewport.with_position(w.pos).with_maximized(w.maximized),
        None => viewport,
    };
    // The same artwork as the executable's icon (`build.rs`), for title bars and docks.
    let viewport = match eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/icon.png")) {
        Ok(icon) => viewport.with_icon(icon),
        Err(_) => viewport,
    };
    let options = eframe::NativeOptions { viewport, ..Default::default() };

    eframe::run_native(
        // eframe's id for the window (and its storage), not shown: kept as it was.
        "moon_vfs",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, home, settings, startup, load_error)))),
    )
}
