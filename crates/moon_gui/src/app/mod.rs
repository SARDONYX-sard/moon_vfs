//! Application state and the frame loop.
//!
//! The UI never mutates the session while it draws: widgets push [`Action`]s, and
//! [`App::apply`] runs them after the frame's drawing. This avoids borrowing the session
//! mutably while the grid (and plugin columns) read it, and gives one place where every edit is
//! saved and re-resolved.

mod actions;
mod collapsed;
mod display;
mod downloads;
pub(crate) mod follows;
pub(crate) mod gamebanana;
mod instances;
mod loot;
pub(crate) mod lua;
mod manage;
mod mod_scroll;
mod mod_tools;
pub(crate) mod mod_updates;
pub(crate) mod nexus;
pub(crate) mod nexus_info;
pub(crate) mod nxm_ipc;
mod plugin_games;
pub(crate) mod problems;
pub(crate) mod reveal;
mod run_window;
pub(crate) mod shortcut;
pub(crate) mod translate;
mod updates;

use std::time::{Duration, Instant};

use self::run_window::RunWindow;
use crate::plugin_api::Registry;
use egui_glass::{Palette, chrome};
use moon_core::{AppHome, GameRegistry, ModId, Session};
use moon_grid::{DropTarget, Selection};

pub(crate) use self::{
    actions::Action,
    display::LOCALES_DIR,
    instances::InstanceOp,
    manage::{Manage, SendTo},
    mod_tools::ModTool,
    nexus_info::NexusTarget,
};
use egui_glass::widgets::ToastLevel;

use crate::{jobs::Jobs, settings::GuiSettings, ui::new_game::NewGame};

/// A message in the status bar.
#[derive(Debug, Clone)]
pub(crate) struct Status {
    pub text: String,
    pub level: ToastLevel,
    pub at: Instant,
}

/// A drag of rows in progress.
#[derive(Debug, Clone, Default)]
pub(crate) struct Drag {
    /// Mods being moved, in list order.
    pub ids: Vec<ModId>,
    /// Where they would land if released now.
    pub target: Option<DropTarget>,
    /// The collapsed separator under the pointer and since when (`egui` input time): held
    /// there a moment, it opens so the drop can go inside its group.
    pub hover: Option<(ModId, f64)>,
}

pub(crate) struct App {
    pub ctx: egui::Context,
    pub home: AppHome,
    pub games: GameRegistry,
    pub settings: GuiSettings,
    pub registry: Registry,
    pub session: Option<Session>,
    pub instances: Vec<String>,
    /// Profiles of the open instance (read when it opens).
    pub profiles: Vec<String>,
    /// Who follows whose mod order (see `follows`): read when the instance opens and after
    /// a profile change, not every frame.
    pub follows: follows::Follows,
    /// The grid's row order, rebuilt only when the list or the view changes.
    pub rows: crate::ui::grid::RowsCache,
    /// The instance whose place in the mod list is shown (see `mod_scroll`); empty: none yet.
    scrolled_instance: String,
    pub selection: Selection,
    /// Lua plugins; `None` until started.
    pub lua: Option<lua::LuaPlugins>,
    /// The overwrite row is selected; dropped as soon as a mod is (see `overwrite_shown`).
    pub overwrite_selected: bool,
    pub overwrite_info: Option<Box<crate::builtin::mod_files::ModFilesPanel>>,
    pub drag: Option<Drag>,
    /// What is wrong with the open profile (status bar and problems panel).
    pub problems: problems::Problems,
    pub jobs: Jobs,
    pub status: Option<Status>,
    /// A LOOT sort is running: its button waits.
    pub sorting: bool,
    /// The Nexus Mods account.
    pub nexus: nexus::Nexus,
    /// `nxm://` downloads.
    pub downloads: downloads::Downloads,
    /// Mod updates from Nexus.
    pub updates: mod_updates::ModUpdates,
    /// Every status message of this run (View → Log).
    pub log: crate::ui::log_window::Log,
    /// The program started by Run, while it runs: its title and handle (for Stop).
    pub running: Option<(String, std::sync::Arc<crate::jobs::Launched>)>,
    run_window: RunWindow,
    close_after_run: bool,
    /// The FOMOD wizard of an archive being installed.
    pub fomod: Option<Box<crate::ui::fomod::FomodWindow>>,
    /// The open "where do these files go" question of an install.
    pub place_ask: Option<Box<crate::ui::place_ask::PlaceAskWindow>>,
    /// A home move waiting for the next start (`Some(None)`: none), read when Settings shows it.
    pub home_move: Option<Option<moon_core::home_mode::HomeMode>>,
    pub theme_editor: Option<Box<crate::ui::theme_editor::ThemeEditor>>,
    /// The background picture: its path and texture, loaded when the path changes.
    pub background:
        Option<(String, [u32; 3], egui::TextureHandle, egui::TextureHandle, egui::TextureHandle, egui::TextureHandle)>,
    /// Where the next installed or copied mod goes (the row menu's "Install mod above").
    pub install_near: Option<(ModId, moon_core::Side)>,
    /// Installs still to place after the last one (several archives dropped on a row).
    pub install_chain: usize,
    /// The open tool plugin window, by tool id.
    pub tool: Option<&'static str>,
    /// The GameBanana window of a Reloaded-II game, when open.
    pub gamebanana: Option<Box<gamebanana::Banana>>,
    /// Translations of installers, kept between them.
    pub translator: translate::Translator,
    pub new_game: Option<NewGame>,
    /// The instance manager window, when open.
    pub instance_manager: Option<crate::ui::instance_manager::InstanceManager>,
    pub show_settings: bool,
    pub reloaded_settings: Option<crate::ui::reloaded_settings::Editor>,
    /// The mod information window, when open.
    pub mod_info: Option<crate::ui::mod_info::ModInfo>,
    pub preview: Option<crate::ui::preview::Preview>,
    /// The executables window, when open.
    pub executables: Option<crate::ui::executables::ExecutablesWindow>,
    /// The settings window's tab.
    pub settings_tab: usize,
    /// The Paths tab's edits; `None` until the tab shows (read from the open instance then).
    pub paths_form: Option<crate::ui::paths_form::PathsForm>,
    /// The settings' Game tab while it is edited.
    pub game_form: Option<crate::ui::game_form::GameForm>,
    /// The Paths tab was opened because the instance has no data folders yet.
    pub paths_first_run: bool,
    pub exe_icons: crate::ui::exe_icons::ExeIcons,
    /// Requests of the side panel this frame (applied with the actions).
    pub pending_requests: Vec<crate::plugin_api::Request>,
    /// The open dialog, if any.
    pub dialog: Option<crate::ui::dialogs::Dialog>,
    /// Theme names for the settings window, read when it opens.
    pub theme_names: crate::ui::theme_list::Themes,
    /// Languages offered in Settings, read with the theme names.
    pub language_names: Vec<String>,
    /// The program picked in the run pane.
    pub run_index: usize,
    /// A program to start once the instance is open (`--run`, from a shortcut).
    pub pending_run: Option<String>,
    /// The instance being opened (its mods scanned on a job): placeholders show meanwhile.
    pub opening: Option<String>,
    pub actions: Vec<Action>,
    applied: display::Applied,
}

impl App {
    pub(crate) fn new(
        cc: &eframe::CreationContext<'_>,
        home: AppHome,
        settings: GuiSettings,
        startup: shortcut::Startup,
        error: Option<String>,
    ) -> Self {
        let ctx = cc.egui_ctx.clone();
        egui_glass::fonts::install_system_fallbacks(&ctx);
        crate::ui::icons::init(&ctx, &home.icons_dir());
        let (games, games_error) = match GameRegistry::load(&home) {
            Ok(games) => (games, None),
            Err(e) => (GameRegistry::default(), Some(e.to_string())),
        };
        let mut registry = Registry::default();
        registry.register(&crate::builtin::Builtin);

        let log = crate::ui::log_window::Log::new(&home);
        let exe_icons = crate::ui::exe_icons::ExeIcons::open(&ctx, home.cache_dir().join("exe_icons.bin"));
        let mut app = Self {
            jobs: Jobs::new(ctx.clone()),
            ctx,
            instances: home.instance_names().unwrap_or_default(),
            profiles: Vec::new(),
            follows: follows::Follows::default(),
            rows: crate::ui::grid::RowsCache::default(),
            home,
            games,
            settings,
            registry,
            session: None,
            scrolled_instance: String::new(),
            selection: Selection::default(),
            overwrite_selected: false,
            overwrite_info: None,
            lua: None,
            drag: None,
            problems: problems::Problems::default(),
            status: None,
            sorting: false,
            nexus: nexus::Nexus::default(),
            downloads: downloads::Downloads::default(),
            updates: mod_updates::ModUpdates::default(),
            log,
            fomod: None,
            place_ask: None,
            home_move: None,
            theme_editor: None,
            background: None,
            install_near: None,
            install_chain: 0,
            tool: None,
            gamebanana: None,
            translator: translate::Translator::default(),
            running: None,
            run_window: RunWindow::Idle,
            close_after_run: false,
            new_game: None,
            instance_manager: None,
            show_settings: false,
            executables: None,
            reloaded_settings: None,
            mod_info: None,
            preview: None,
            settings_tab: 0,
            paths_form: None,
            game_form: None,
            paths_first_run: false,
            exe_icons,
            pending_requests: Vec::new(),
            dialog: None,
            theme_names: Vec::new(),
            language_names: Vec::new(),
            run_index: 0,
            pending_run: startup.run,
            opening: None,
            actions: Vec::new(),
            applied: display::Applied::default(),
        };
        if let Some(e) = error.or(games_error) {
            app.error(e);
        }
        app.start_lua();
        if let Some(name) = startup.instance.or_else(|| app.settings.last_instance.clone()) {
            app.actions.push(Action::OpenInstance(name));
        }
        app.nexus_resume();
        app.downloads.inbox = nxm_ipc::Inbox::listen(app.home.root(), app.ctx.clone());
        if let Some(link) = startup.nxm {
            app.nxm_link(link);
        }
        app
    }

    pub(crate) fn info(&mut self, text: impl Into<String>) {
        self.notify(ToastLevel::Info, text.into());
    }

    pub(crate) fn error(&mut self, text: impl Into<String>) {
        self.notify(ToastLevel::Error, text.into());
    }

    /// Show a message in the status bar. Not a toast: scans and installs report often, and
    /// cards popping over the list for each would get in the way.
    pub(crate) fn notify(&mut self, level: ToastLevel, text: String) {
        self.log.push(level.into(), &text, self.settings.log_level);
        self.status = Some(Status { text, level, at: Instant::now() });
    }

    fn poll_jobs(&mut self) {
        for done in self.jobs.poll() {
            self.on_done(done);
        }
    }
}

impl App {
    /// Remember the window's place for the next start (saved with the settings on exit).
    /// While maximized, the normal geometry is kept so un-maximizing next time goes back to it.
    fn track_window(&mut self) {
        let (outer, inner, maximized, minimized, zoom) = self.ctx.input(|i| {
            let v = i.viewport();
            // Points per logical pixel, from the same frame as the rects (the zoom setting
            // may change between frames).
            let zoom = v.native_pixels_per_point.map_or(1.0, |native| i.pixels_per_point / native);
            (v.outer_rect, v.inner_rect, v.maximized.unwrap_or(false), v.minimized.unwrap_or(false), zoom)
        });
        if minimized {
            return;
        }
        let previous = self.settings.window;
        let geometry = match (outer, inner) {
            (Some(outer), Some(inner)) if !maximized => {
                // The viewport reports egui points, which the zoom (UI size setting) divides;
                // the window is restored in the OS's logical pixels. Without this the window
                // shrank by the zoom on every start.
                crate::settings::WindowGeometry {
                    pos: (outer.min.to_vec2() * zoom).into(),
                    size: (inner.size() * zoom).into(),
                    maximized,
                }
            }
            _ => match previous {
                Some(w) => crate::settings::WindowGeometry { maximized, ..w },
                None => return,
            },
        };
        self.settings.window = Some(geometry);
    }
}

impl eframe::App for App {
    // A minimized window receives logic calls on job completion even when no UI is drawn.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.running.is_some() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.close_after_run = true;
            self.info(moon_i18n::t(moon_i18n::k::settings::CLOSE_AFTER_RUN));
        }
        self.poll_jobs();
        if self.run_window != RunWindow::Idle {
            let running = self.running.as_ref().map(|(_, launch)| launch.started());
            let minimized = ctx.input(|i| i.viewport().minimized);
            if let Some(value) = self.run_window.update(running, minimized) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(value));
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.apply_display(frame);
        self.log.poll_usvfs();
        self.poll_links();

        let background = self.background_texture();
        egui_glass::frost::set_menu_picture(
            &self.ctx,
            background.as_ref().and_then(|_| self.background.as_ref().map(|(_, _, _, _, _, menu)| menu.clone())),
        );
        egui_glass::frost::set_picture(
            &self.ctx,
            background.as_ref().and_then(|_| {
                self.background.as_ref().map(|(_, _, _, window, panel, _)| {
                    (window.clone(), panel.clone(), self.settings.background_opacity)
                })
            }),
        );
        let image = background.as_ref().map(|t| (t, self.settings.background_opacity));
        let rect = chrome::paint_window(
            &self.ctx,
            &chrome::Surface {
                backdrop: self.settings.backdrop,
                transparent: self.settings.transparent,
                custom_frame: self.settings.custom_title_bar,
                image,
            },
        );
        self.draw(ui, image);
        if self.settings.custom_title_bar {
            chrome::resize_edges(ui, rect);
        }

        self.take_dropped_files();
        // Before the next update installs: that would hold the edits back until the last one.
        self.poll_lua_edits();
        self.poll_updates();
        for request in std::mem::take(&mut self.pending_requests) {
            self.request(request);
        }
        for action in std::mem::take(&mut self.actions) {
            self.apply(action);
        }
        // Keep the spinner and the status fade moving while something runs.
        if self.jobs.is_busy()
            || self.jobs.tasks.current().is_some()
            || self.status.as_ref().is_some_and(|s| s.at.elapsed() < Duration::from_secs(6))
        {
            self.ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        chrome::clear_color(&Palette::get(&self.ctx), self.settings.transparent)
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_open_executables();
        self.track_window();
        let _ = self.settings.save(&self.home);
    }
}
