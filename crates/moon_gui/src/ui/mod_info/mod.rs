//! The mod information window (MO2's "Information…", also opened by a double click): the
//! mod's file conflicts path by path, and its meta data (version, notes).
//!
//! The conflicts are computed when the window opens or moves to another mod, not per frame.

mod conflicts;
mod nexus;

use std::path::PathBuf;

use egui::Ui;
use egui_glass::{Button, Palette, widgets};
use moon_core::{ModId, ModMeta, Session, session::FileConflicts};
use moon_i18n::{k, t};

use self::conflicts::{Clicked, conflicts_tab};
use crate::{
    app::{Action, App, Manage},
    builtin::mod_files::ModFilesPanel,
    plugin_api::Request,
    ui::icons::{self, Icon},
};

const FILES_TAB: usize = 4;

#[derive(Debug)]
pub(crate) struct ModInfo {
    id: ModId,
    tab: usize,
    pub(crate) nexus: nexus::Page,
    conflicts: FileConflicts,
    files: ModFilesPanel,
    /// Edited meta data; saved with the Save button.
    meta: ModMeta,
    filter: String,
    /// Which sections of the conflicts list are unfolded.
    open: [bool; 4],
    /// Grid generation the conflicts were computed for: hiding a file or reordering mods
    /// changes them while the window is open.
    generation: u64,
}

impl ModInfo {
    fn tabs(&mut self, ui: &mut Ui, hidden: &str, show_files: &mut bool) -> bool {
        let before = *show_files;
        let file_tree = t(k::mod_info::FILE_TREE);
        let menu = |ui: &mut Ui, visible: &mut bool| {
            if ui.checkbox(visible, file_tree).changed() {
                ui.close();
            }
        };
        ui.horizontal(|ui| {
            icons::menu(ui, Icon::Menu, t(k::mod_info::VISIBLE_TABS), |ui| menu(ui, show_files));
            let labels =
                [t(k::common::COL_CONFLICTS), hidden, t(k::common::GENERAL), t(k::settings::NEXUS_TAB), file_tree];
            let len = FILES_TAB.saturating_add(usize::from(before));
            egui::ScrollArea::horizontal()
                .id_salt("mod_info_tabs")
                .show(ui, |ui| widgets::segmented(ui, "mod_info_tab", &mut self.tab, &labels[..len], true))
                .inner
                .context_menu(egui_glass::frost::menu_contents(|ui| menu(ui, show_files)));
        });
        if before != *show_files {
            if *show_files {
                self.tab = FILES_TAB;
            } else if self.tab == FILES_TAB {
                self.tab = 0;
            }
        }
        before != *show_files
    }

    pub(crate) fn show_hidden(&mut self) {
        self.tab = 1;
    }

    pub(crate) fn new(session: &Session, id: ModId, generation: u64) -> Self {
        Self {
            id,
            tab: 0,
            nexus: nexus::Page::default(),
            conflicts: session.file_conflicts(id),
            files: ModFilesPanel::default(),
            meta: session.meta(id).cloned().unwrap_or_default(),
            filter: String::new(),
            open: [true, true, false, true],
            generation,
        }
    }
}

/// The name of the other side of a conflict.
fn name_of(session: &Session, other: Option<ModId>) -> &str {
    other.and_then(|id| session.mods().get(id)).map_or("Overwrite", |e| e.name.as_str())
}

/// The directory of a mod, or the overwrite directory for `None`.
fn dir_of(session: &Session, id: Option<ModId>) -> PathBuf {
    match id.and_then(|id| session.mods().get(id)) {
        Some(entry) => session.mod_dir(&entry.dir_name()),
        None => session.instance.overwrite_dir(),
    }
}

impl App {
    pub(super) fn mod_info_window(&mut self) {
        let Some(mut info) = self.mod_info.take() else { return };
        let Some(session) = &self.session else { return };
        let Some(entry) = session.mods().get(info.id) else { return };
        let p = Palette::get(&self.ctx);
        if info.generation != self.rows.generation() {
            info.conflicts = session.file_conflicts(info.id);
            info.generation = self.rows.generation();
        }
        let mut open = true;
        let mut go: Option<ModId> = None;
        let mut save = false;
        egui_glass::GlassWindow::new("mod_info", entry.name.as_str())
            .subtitle(t(k::mod_info::MOD_INFORMATION))
            .size(660.0, 0.0)
            .tall()
            .show(&self.ctx, &mut open, |ui| {
                let count = session.files(info.id).map_or(0, |files| files.hidden().len());
                let hidden = format!("{} ({count})", t(k::mod_info::HIDDEN_FILES));
                if info.tabs(ui, &hidden, &mut self.settings.mod_info_files) {
                    self.actions.push(Action::SaveSettings);
                }
                ui.add_space(6.0);
                if info.tab == FILES_TAB {
                    let view = self.settings.lists.entry("mod_info_files".into()).or_default();
                    let before = view.clone();
                    let mut requests = Vec::new();
                    // Reserve space for the previous/next buttons below the scrolling list.
                    let size = egui::vec2(ui.available_width(), (ui.available_height() - 60.0).max(100.0));
                    ui.allocate_ui(size, |ui| {
                        ui.push_id(("mod_info_files", info.id), |ui| {
                            info.files.show_files(ui, session, Some(info.id), info.generation, view, &mut requests);
                        });
                    });
                    if *view != before {
                        self.actions.push(Action::SaveSettings);
                    }
                    for request in requests {
                        match request {
                            Request::Select(id) => go = Some(id),
                            other => self.pending_requests.push(other),
                        }
                    }
                } else if info.tab == 3 {
                    info.nexus.show(
                        ui,
                        &session.instance.game.nexus_domain,
                        &info.meta,
                        self.nexus.client.as_ref(),
                        &self.jobs,
                    );
                } else if info.tab != 2 {
                    for request in conflicts_tab(ui, session, &mut info, &p) {
                        match request {
                            Clicked::Manage(m) => self.actions.push(Action::Manage(m)),
                            Clicked::Preview(path) => self.pending_requests.push(Request::Preview(path)),
                            Clicked::Select(id) => go = Some(id),
                        }
                    }
                } else {
                    save = general_tab(ui, &mut info.meta);
                }
                ui.add_space(8.0);
                ui.separator();
                // Previous / next in the grid's order, as in MO2.
                ui.horizontal(|ui| {
                    let ids = self.rows.visible_ids();
                    let at = ids.iter().position(|i| *i == info.id);
                    let prev = at.and_then(|a| a.checked_sub(1)).and_then(|a| ids.get(a));
                    let next = at.and_then(|a| ids.get(a.saturating_add(1)));
                    if ui.add_enabled(prev.is_some(), Button::new(t(k::mod_info::PREVIOUS)).ghost()).clicked() {
                        go = prev.copied();
                    }
                    if ui.add_enabled(next.is_some(), Button::new(t(k::common::NEXT_2)).ghost()).clicked() {
                        go = next.copied();
                    }
                });
            });
        if save {
            self.actions.push(Action::Manage(Manage::SetMeta(info.id, Box::new(info.meta.clone()))));
        }
        if let Some(id) = go {
            info = ModInfo { tab: info.tab, open: info.open, ..ModInfo::new(session, id, self.rows.generation()) };
            self.selection.click(id, false, false, &[]);
        }
        if open {
            self.mod_info = Some(info);
        }
    }
}

/// Returns whether Save was pressed.
fn general_tab(ui: &mut Ui, meta: &mut ModMeta) -> bool {
    egui::Grid::new("mod_info_general").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
        ui.label(t(k::common::VERSION));
        ui.add(egui::TextEdit::singleline(&mut meta.version).desired_width(200.0));
        ui.end_row();
        ui.label(t(k::mod_info::NEXUS_ID));
        let mut id = meta.nexus_id.map(|n| n.to_string()).unwrap_or_default();
        if ui.add(egui::TextEdit::singleline(&mut id).desired_width(120.0)).changed() {
            meta.nexus_id = id.trim().parse().ok();
        }
        ui.end_row();
        ui.label(t(k::mod_info::CUSTOM_URL));
        ui.add(egui::TextEdit::singleline(&mut meta.custom_url).desired_width(380.0).hint_text("https://"))
            .on_hover_text(t(k::mod_info::CUSTOM_URL_HINT));
        ui.end_row();
        ui.label(t(k::mod_info::COMMENTS));
        ui.add(egui::TextEdit::singleline(&mut meta.comments).desired_width(380.0));
        ui.end_row();
    });
    ui.label(t(k::mod_info::NOTES));
    ui.add(egui::TextEdit::multiline(&mut meta.notes).desired_width(f32::INFINITY).desired_rows(8));
    ui.add_space(4.0);
    ui.add(Button::new(t(k::common::SAVE)).primary()).clicked()
}
