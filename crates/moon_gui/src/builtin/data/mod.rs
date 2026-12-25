//! The Data tab: the game's data directory as the game will see it (MO2's data tab). Every
//! virtual file with the mod it comes from, as a folder tree. The real data view lays the
//! mods over the game's own data folder, as a mount shows it to the game: files only the
//! game has, and the game files the mods replace.
//!
//! Large instances have tens of thousands of files, so nothing is laid out per frame beyond
//! the visible rows: the tree is built (or patched) when the session changes, the visible
//! rows when a folder opens or the filter changes, and rows are painted directly instead of
//! through nested layouts.

mod build;
mod game;
mod packed;
pub(crate) use packed::decode as archive_name;
mod row;
mod rows;
mod tree;

use std::{path::PathBuf, sync::Arc};

use crate::plugin_api::{Panel, PanelCtx, Request};
use crate::ui::stripes;
use egui::{
    FontId, Galley, RichText, ScrollArea, Ui,
    text::{LayoutJob, TextWrapping},
};
use egui_glass::{Button, Palette, widgets::SortBy};
use moon_core::Session;
use moon_i18n::{k, t, tf};
use rustc_hash::FxHashSet;

use self::tree::{GAME, Row, Tree};
use super::list::{self, Col, Width};

const ROW: f32 = 22.0;
const INDENT: f32 = 16.0;
/// The origin column never takes more than this share of the row: long mod names are
/// elided instead of running over the file name.
const ORIGIN_SHARE: f32 = 0.4;
/// The header's columns: name, and the mod that provides the file.
const NAME: usize = 0;
const ORIGIN: usize = 1;

#[derive(Debug, Default)]
pub(super) struct DataPanel {
    picked: list::FileSelection,
    /// Generation the tree was built for.
    key: Option<u64>,
    tree: Tree,
    rows: Vec<Row>,
    /// Open folders, by folded path; kept across rebuilds.
    open: FxHashSet<Box<str>>,
    filter: String,
    only_conflicts: bool,
    /// The real data view: the game's data folder under the mods.
    real: bool,
    show_archives: bool,
    packed: packed::Index,
    game: game::GameData,
    sort: SortBy,
    /// The rows must be rebuilt (folder toggled, filter changed).
    dirty: bool,
}

/// What a row asked for, applied once the rows are drawn.
#[derive(Debug, Clone, Copy)]
enum Fold {
    Toggle(u32),
    Below(u32, bool),
    All(bool),
}

/// A context menu entry; closes the menu when clicked.
fn menu_item(ui: &mut Ui, label: &str) -> bool {
    let clicked = ui.add(egui_glass::MenuItem::new(label)).clicked();
    if clicked {
        ui.close();
    }
    clicked
}

/// `text` on one line, cut with an ellipsis to fit `width`.
fn elided(ui: &Ui, text: &str, font: FontId, color: egui::Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping::truncate_at_width(width.max(0.0));
    ui.painter().layout_job(job)
}

/// The real file behind a virtual path: in the mod of `layer`, the overwrite directory, or
/// the game's data folder.
fn source_of(session: &Session, layer: u32, rel: &str) -> PathBuf {
    let dir = if layer == GAME {
        session.instance.target_dir()
    } else {
        match session.mod_of_layer(layer).and_then(|id| session.mods().get(id)) {
            Some(entry) => session.mod_dir(&entry.dir_name()),
            None => session.instance.overwrite_dir(),
        }
    };
    moon_overlay::path::join(&dir, rel)
}

fn layer_name<'a>(session: &'a Session, sources: &'a [packed::Source], layer: u32) -> &'a str {
    if let Some(source) = packed::source(sources, layer) {
        return &source.label;
    }
    if layer == GAME {
        return t(k::tree::GAME_DATA);
    }
    session.mod_of_layer(layer).and_then(|m| session.mods().get(m)).map_or("Overwrite", |e| e.name.as_str())
}

impl DataPanel {
    fn export_menu(&self, ui: &mut Ui, ctx: &mut PanelCtx<'_>) {
        if ui
            .add_enabled(
                (!self.real || !self.game.scanning()) && !self.packed.scanning(),
                egui_glass::MenuItem::new(t(k::tree::EXPORT_TREE)),
            )
            .clicked()
        {
            ui.close();
            let dialog = rfd::FileDialog::new().add_filter("TXT", &["txt"]).set_file_name("data-tree.txt");
            if let Some(path) = dialog.save_file() {
                let text = self.tree.text(ctx.session, &moon_filter::Filter::new(&self.filter), self.only_conflicts);
                ctx.requests.push(Request::WriteFile(path, text.into_bytes()));
            }
        }
    }

    /// Returns whether Refresh was pressed.
    fn toolbar(&mut self, ui: &mut Ui, ctx: &mut PanelCtx<'_>, fold: &mut Option<Fold>) -> bool {
        let mut refresh = false;
        // Wraps in a narrow pane instead of pushing it wider.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            ui.spacing_mut().icon_spacing = 2.0;
            refresh = ui
                .add(crate::ui::icons::small(crate::ui::icons::Icon::Refresh))
                .on_hover_text(tf(k::tree::REFRESH_HINT, &[("app", crate::APP_NAME)]))
                .clicked();
            if let Some(open) = crate::ui::icons::fold_buttons(ui) {
                *fold = Some(Fold::All(open));
            }
            if ui
                .checkbox(&mut self.real, egui::RichText::new(t(k::tree::REAL_DATA)).small())
                .on_hover_text(t(k::tree::REAL_DATA_HINT))
                .changed()
            {
                // The other view: built again, not patched.
                self.key = None;
            }
            self.dirty |= ui
                .checkbox(&mut self.only_conflicts, egui::RichText::new(t(k::tree::ONLY_CONFLICTS)).small())
                .changed();
            if ctx.session.instance.game.plugins.is_some() {
                if ui
                    .checkbox(&mut self.show_archives, egui::RichText::new(t(k::tree::SHOW_ARCHIVES)).small())
                    .on_hover_text(t(k::tree::ARCHIVE_HINT))
                    .changed()
                {
                    self.key = None;
                    ui.ctx().request_repaint();
                }
                if self.packed.scanning() {
                    ui.add(egui::Spinner::new().size(12.0));
                }
                if !self.packed.errors.is_empty() {
                    ui.label("⚠").on_hover_text(self.packed.errors.join("\n"));
                }
            }
            if self.real {
                let dir = ctx.session.instance.target_dir();
                let open = ui.add(Button::new(t(k::tree::OPEN_GAME_DATA)).small().ghost());
                if open.on_hover_text(dir.display().to_string()).clicked() {
                    ctx.requests.push(Request::OpenPath(dir));
                }
                if self.game.scanning() {
                    ui.add(egui::Spinner::new().size(12.0));
                }
            }
        });
        // The clear button empties the text without a `changed` response: compare lengths.
        let n = self.tree.items.len().to_string();
        let hint = format!("{} ({})", t(k::tree::FILTER), tf(k::tree::FILES, &[("n", &n)]));
        let before = self.filter.len();
        let edited =
            // The file count lives in the hint: the tool bar has no room left in a narrow pane.
            crate::ui::search::field(ui, &mut self.filter, &hint, ui.available_width()).changed();
        self.dirty |= edited || self.filter.len() != before;
        refresh
    }

    /// Re-sort the tree by the header's column.
    fn order(&mut self, session: &Session) {
        let by_mod = self.sort.column == ORIGIN;
        let sources = self.tree.sources.clone();
        self.tree.order(self.sort.descending, |item| {
            if by_mod { layer_name(session, &sources, item.winner).to_lowercase() } else { String::new() }
        });
        self.dirty = true;
    }

    fn apply(&mut self, fold: Fold) {
        let (node, value, below) = match fold {
            Fold::Toggle(node) => (node, !self.tree.nodes[node as usize].open, false),
            Fold::Below(node, value) => (node, value, true),
            Fold::All(value) => (0, value, true),
        };
        self.tree.set_open(node, value, below, &mut self.open);
        self.dirty = true;
    }
}

impl Panel for DataPanel {
    fn id(&self) -> &'static str {
        "data"
    }

    fn title(&self) -> &str {
        t(k::tree::TAB_DATA)
    }

    fn ui(&mut self, ui: &mut Ui, ctx: &mut PanelCtx<'_>) {
        let p = Palette::get(ui.ctx());
        if self.real {
            if self.game.scanning() {
                ui.spinner();
            }
            if self.game.poll(&ctx.session.instance.target_dir()) {
                self.key = None;
            } else if self.game.scanning() {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        if self.key != Some(ctx.generation) {
            if self.show_archives && ctx.session.instance.game.plugins.is_some() {
                self.packed.update(ctx.session, self.real);
            } else {
                self.packed = packed::Index::default();
            }
        }
        if self.packed.poll() {
            self.key = None;
        } else if self.packed.scanning() {
            ui.spinner();
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        if self.key != Some(ctx.generation) {
            // A toggle or a move keeps the file set: patch the winners instead of rebuilding.
            if self.key.is_none() || !self.tree.patch(ctx.session) {
                let game = if self.real { self.game.files() } else { None };
                self.tree = Tree::build(ctx.session, &self.open, game, &self.packed);
            }
            self.key = Some(ctx.generation);
            if self.sort != SortBy::default() {
                self.order(ctx.session);
            }
            self.dirty = true;
        }
        let mut fold = None;
        if self.toolbar(ui, ctx, &mut fold) {
            // Files changed on disk outside the app: every mod is scanned again, and the game's
            // data folder.
            ctx.requests.push(Request::Rescan);
            self.game.forget();
            self.packed = packed::Index::default();
            self.key = None;
        }
        let columns = [
            Col::new("name", t(k::common::COL_NAME), Width::Fill),
            Col::new("mod", t(k::common::COL_MOD), Width::Share(ORIGIN_SHARE)),
        ];
        let view = ctx.lists.entry("data".to_owned()).or_default();
        let head = list::header(ui, &columns, view, SortBy::default());
        if head.sort != self.sort {
            self.sort = head.sort;
            self.order(ctx.session);
        }
        let cols = head.cols;
        if let Some(fold) = fold.take() {
            self.apply(fold);
        }
        if self.dirty {
            let filter = crate::ui::search::filter(ui.ctx(), &self.filter);
            self.picked = Default::default();
            self.tree.rows(&filter, self.only_conflicts, &mut self.rows);
            self.dirty = false;
        }
        if self.rows.is_empty() {
            ui.label(RichText::new(t(k::tree::NO_FILES_FROM_MODS)).color(p.text3));
            return;
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut picked = std::mem::take(&mut self.picked);
        ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW, self.rows.len(), |ui, range| {
            stripes::paint(ui, &p, stripes::List::Data, range.clone(), ROW);
            picked.keys(ui, self.file_ids(), |id| self.tree.items[id].rel.to_string());
            for &row in &self.rows[range] {
                match row {
                    Row::Dir(node) => self.dir_row(ui, ctx, node, &cols, &mut fold),
                    Row::File { item, depth } => self.file_row(ui, ctx, (item, depth), &cols, &mut picked),
                }
            }
        });
        self.picked = picked;
        if let Some(fold) = fold {
            self.apply(fold);
        }
    }
}
