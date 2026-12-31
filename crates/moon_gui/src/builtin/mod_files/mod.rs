//! The Files tab: every file of the selected mod (or of the overwrite directory) with its
//! conflict state, the mods on the other side, and the per-path menu of the mod information
//! window (open, reveal, hide, unhide, delete, open the winning copy, go to the winner). Replaces
//! separate "conflicts" and "files" tabs: both answered the same question, which file of
//! this mod is used. A file or folder dragged onto a folder moves there.
//!
//! Shown as a folder tree or as one flat list (a switch, kept with the list's layout). The
//! lines are computed when the selection or the session changes, the visible rows when a
//! folder opens or the filter changes; nothing per frame beyond the visible rows.

mod drag;
mod row;
mod tree;

use std::{path::PathBuf, sync::Arc};

use crate::plugin_api::{Panel, PanelCtx};
use crate::ui::Switch;
use crate::ui::stripes;
use egui::{RichText, ScrollArea, Ui};
use egui_glass::{Palette, widgets::SortBy};
use moon_core::{ModId, Session};
use moon_i18n::{k, t, tf};
use moon_overlay::LayerConflicts;
use rustc_hash::FxHashSet;

use self::tree::{Row, Tree};
use super::list::{self, Col, Width};

const ROW: f32 = 20.0;
const INDENT: f32 = 16.0;
const PATH: usize = 0;
const STATE: usize = 1;
const OTHERS: usize = 2;
/// Up to this many files every folder starts open; above it they start closed (a large mod
/// opened whole is a list again).
const OPEN_ALL: usize = 300;

/// A file's part in the overlay, in the order "most interesting first".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum State {
    Loses,
    Wins,
    Unique,
    /// Renamed to `.mohidden`: not in the game.
    Hidden,
    /// The mod is disabled: no part in the overlay.
    Inactive,
}

impl State {
    fn label(self) -> &'static str {
        match self {
            Self::Loses => t(k::mod_files::STATE_OVERWRITTEN),
            Self::Wins => t(k::mod_files::STATE_OVERWRITES),
            Self::Unique => "",
            Self::Hidden => t(k::mod_files::STATE_HIDDEN),
            Self::Inactive => t(k::mod_files::STATE_INACTIVE),
        }
    }
}

#[derive(Debug)]
struct Line {
    path: Arc<str>,
    state: State,
    /// The mods on the other side (the winner for a lost file); `None` is the overwrite dir.
    others: Vec<Option<ModId>>,
    /// Joined names of `others`, for painting and sorting.
    names: String,
}

/// What a row asked for, applied once the rows are drawn.
#[derive(Debug, Clone, Copy)]
enum Fold {
    Toggle(u32),
    All(bool),
}

/// The files listed: a mod's, or the overwrite directory's (`None`, as in `Line::others`).
type Target = Option<ModId>;

#[derive(Debug, Default)]
pub(crate) struct ModFilesPanel {
    /// The target and generation the lines are for.
    key: Option<(Target, u64)>,
    lines: Vec<Line>,
    tree: Tree,
    rows: Vec<Row>,
    /// Folders whose open state differs from the default, by lowercase path.
    flipped: FxHashSet<Box<str>>,
    filter: String,
    sort: SortBy,
    /// The rows must be rebuilt (lines, folders, filter or display changed).
    dirty: bool,
}

fn name_of(session: &Session, id: Option<ModId>) -> &str {
    id.and_then(|id| session.mods().get(id)).map_or("Overwrite", |e| e.name.as_str())
}

fn dir_of(session: &Session, id: Option<ModId>) -> PathBuf {
    match id.and_then(|id| session.mods().get(id)) {
        Some(entry) => session.mod_dir(&entry.dir_name()),
        None => session.instance.overwrite_dir(),
    }
}

struct FileCtx<'a> {
    session: &'a Session,
    requests: &'a mut Vec<crate::plugin_api::Request>,
}

impl ModFilesPanel {
    fn read(&mut self, session: &Session, target: Target) {
        let line = |path: Arc<str>, state, others: Vec<Option<ModId>>| {
            let names = others.iter().map(|o| name_of(session, *o)).collect::<Vec<_>>().join(", ");
            Line { path, state, others, names }
        };
        let active = target.is_none_or(|id| session.layer_of(id).is_some());
        let files = target.map_or(Some(session.overwrite_files()), |id| session.files(id));
        let mut lines: Vec<Line> = Vec::new();
        if active {
            let c = target.map_or_else(|| session.overwrite_conflicts(), |id| session.file_conflicts(id));
            lines.extend(c.winning.into_iter().map(|(p, losers)| line(p, State::Wins, losers)));
            lines.extend(c.losing.into_iter().map(|(p, winner)| line(p, State::Loses, vec![winner])));
            lines.extend(c.unique.into_iter().map(|p| line(p, State::Unique, Vec::new())));
        } else if let Some(files) = files {
            lines.extend(files.as_slice().iter().map(|f| line(Arc::clone(&f.rel), State::Inactive, Vec::new())));
        }
        if let Some(files) = files {
            lines.extend(files.hidden().iter().map(|h| line(Arc::clone(h), State::Hidden, Vec::new())));
        }
        self.lines = lines;
        self.sort_lines();
    }

    /// Sort the lines by the header's column; the tree follows (its files keep this order).
    fn sort_lines(&mut self) {
        match self.sort.column {
            STATE => self.lines.sort_by(|a, b| a.state.cmp(&b.state).then_with(|| a.path.cmp(&b.path))),
            OTHERS => self.lines.sort_by_cached_key(|l| (l.names.to_lowercase(), l.path.to_lowercase())),
            _ => self.lines.sort_by_cached_key(|l| l.path.to_lowercase()),
        }
        if self.sort.descending {
            self.lines.reverse();
        }
        self.tree = Tree::build(&self.lines);
        self.dirty = true;
    }

    fn open_default(&self) -> bool {
        self.lines.len() <= OPEN_ALL
    }

    fn apply(&mut self, fold: Fold) {
        match fold {
            Fold::Toggle(node) => {
                let key = &self.tree.dirs[node as usize].key;
                if !self.flipped.remove(key) {
                    self.flipped.insert(key.clone());
                }
            }
            Fold::All(open) => self.tree.set_all(open, self.open_default(), &mut self.flipped),
        }
        self.dirty = true;
    }

    /// The rows to show: the open folders, or the matching lines as a flat list when flat
    /// or filtering (the full path then tells where each file is).
    fn rebuild_rows(&mut self, flat: bool, filter: &moon_filter::Filter) {
        if flat || !filter.is_empty() {
            self.rows.clear();
            let matching = self.lines.iter().enumerate();
            let matching = matching.filter(|(_, l)| filter.matches(&l.path));
            self.rows.extend(matching.map(|(i, _)| Row::File { line: i as u32, depth: 0 }));
        } else {
            self.tree.rows(self.open_default(), &self.flipped, &mut self.rows);
        }
        self.dirty = false;
    }

    fn summary(ui: &mut Ui, session: &Session, c: Option<&LayerConflicts>, p: &Palette) {
        let Some(c) = c else { return };
        let name = |layer: &u32| name_of(session, session.mod_of_layer(*layer));
        let [files, wins, loses] = [c.files, c.overwrites, c.overwritten].map(|n| n.to_string());
        let counts = tf(k::mod_files::SUMMARY, &[("files", &files), ("wins", &wins), ("loses", &loses)]);
        ui.label(RichText::new(counts).small());
        for (title, layers, color) in
            [(t(k::mod_files::WINS_OVER), &c.wins_over, p.ok), (t(k::mod_files::LOSES_TO), &c.loses_to, p.danger)]
        {
            if layers.is_empty() {
                continue;
            }
            let names: Vec<&str> = layers.iter().map(name).collect();
            let text = format!("{title}: {}", names.join(", "));
            ui.add(egui::Label::new(RichText::new(text).small().color(color)).truncate());
        }
    }

    /// The tree switch (`flat` is its opposite), the fold buttons and the filter.
    fn toolbar(&mut self, ui: &mut Ui, flat: &mut bool, fold: &mut Option<Fold>) {
        ui.horizontal_wrapped(|ui| {
            let mut tree = !*flat;
            if ui.add(Switch::new(&mut tree, t(k::mod_files::TREE))).on_hover_text(t(k::mod_files::TREE_HINT)).changed()
            {
                *flat = !tree;
                self.dirty = true;
            }
            if tree && let Some(open) = crate::ui::icons::fold_buttons(ui) {
                *fold = Some(Fold::All(open));
            }
        });
        // The clear button empties the text without a `changed` response: compare lengths.
        let before = self.filter.len();
        let edited = crate::ui::search::field(ui, &mut self.filter, t(k::common::FILTER), ui.available_width());
        self.dirty |= edited.changed() || self.filter.len() != before;
    }
}

impl Panel for ModFilesPanel {
    fn id(&self) -> &'static str {
        "files"
    }

    fn title(&self) -> &str {
        t(k::common::COL_FILES)
    }

    fn ui(&mut self, ui: &mut Ui, ctx: &mut PanelCtx<'_>) {
        let p = Palette::get(ui.ctx());
        let target = match ctx.selection.first() {
            Some(&id) => Some(id),
            None if ctx.overwrite => None,
            None => {
                ui.label(RichText::new(t(k::mod_files::SELECT_A_MOD)).color(p.text3));
                return;
            }
        };
        let session = ctx.session;
        match target {
            Some(id) => Self::summary(ui, session, session.conflicts(id), &p),
            None => {
                ui.label(RichText::new(t(k::mods::OVERWRITE)).strong());
                Self::summary(ui, session, session.overwrite_summary(), &p);
            }
        }
        let view = ctx.lists.entry("files".to_owned()).or_default();
        self.show_files(ui, session, target, ctx.generation, view, ctx.requests);
    }
}

impl ModFilesPanel {
    /// Shared by the side panel and Mod Info, each with its own view and selection.
    pub(crate) fn show_files(
        &mut self,
        ui: &mut Ui,
        session: &Session,
        target: Target,
        generation: u64,
        view: &mut moon_grid::ListView,
        requests: &mut Vec<crate::plugin_api::Request>,
    ) {
        let p = Palette::get(ui.ctx());
        let ctx = &mut FileCtx { session, requests };
        if self.key.is_none_or(|(at, _)| at != target) {
            // Another mod: its folders start as the default again.
            self.flipped.clear();
        }
        if self.key != Some((target, generation)) {
            self.read(session, target);
            self.key = Some((target, generation));
        }
        let mut fold = None;
        let mut flat = view.flat;
        self.toolbar(ui, &mut flat, &mut fold);
        view.flat = flat;
        let columns = [
            Col::new("path", t(k::mod_files::COL_PATH), Width::Fill),
            Col::new("state", t(k::mod_files::COL_STATE), Width::Fixed(76.0)),
            Col::new("others", t(k::mod_files::COL_OTHER_MODS), Width::Share(0.3)),
        ];
        let mut header = ui.available_rect_before_wrap();
        let head = list::header(ui, &columns, view, SortBy::new(PATH, false));
        header.set_bottom(ui.cursor().top());
        if head.sort != self.sort {
            self.sort = head.sort;
            self.sort_lines();
        }
        if let Some(fold) = fold.take() {
            self.apply(fold);
        }
        let filter = crate::ui::search::filter(ui.ctx(), &self.filter);
        if self.dirty {
            self.rebuild_rows(flat, &filter);
        }
        if self.rows.is_empty() {
            ui.label(RichText::new(t(k::mod_files::NO_FILES)).color(p.text3));
            return;
        }
        let tree = !flat && filter.is_empty();
        ui.spacing_mut().item_spacing.y = 0.0;
        let scroll = ScrollArea::vertical().auto_shrink(false);
        let drop = scroll.show_rows(ui, ROW, self.rows.len(), |ui, range| {
            stripes::paint(ui, &p, stripes::List::Files, range.clone(), ROW);
            list::copy_selection(ui, || {
                self.rows.iter().map(|&row| self.path_of(row)).collect::<Vec<&str>>().join("\n")
            });
            let drop = self.drop_at(ui, target, range.start);
            for &row in &self.rows[range] {
                if let Some(drop) = &drop {
                    drop.tint(ui, self.path_of(row));
                }
                match row {
                    Row::Dir(node) => self.dir_row(ui, ctx, target, node, &head, &mut fold),
                    Row::File { line, depth } => {
                        let line = &self.lines[line as usize];
                        row::file_row(ui, ctx, target, line, (tree, depth), &head, &mut fold);
                    }
                }
            }
            drop
        });
        if let Some(drop) = drop.inner {
            drop.finish(ui, header, ctx.requests);
        }
        if let Some(fold) = fold {
            self.apply(fold);
        }
    }
}
