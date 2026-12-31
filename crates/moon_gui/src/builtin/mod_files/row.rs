//! One row of the Files tab, painted directly: a folder (arrow, name, conflict counts) or a
//! file (name or full path, state, the mods on the other side), each with its menu.

use crate::plugin_api::Request;
use egui::{Align2, Rect, Sense, TextStyle, Ui, pos2, vec2};
use egui_glass::{MenuItem, Palette};
use moon_i18n::{k, t, tf};

use super::{FileCtx, Fold, INDENT, Line, ModFilesPanel, OTHERS, PATH, ROW, STATE, State, Target, dir_of, name_of};
use crate::builtin::list::{Cells, Header, copy_path_item};

/// `cell` with its left edge moved right by `by`.
fn indented(cell: Option<Rect>, by: f32) -> Option<Rect> {
    cell.map(|c| Rect::from_min_max(pos2((c.left() + by).min(c.right()), c.top()), c.max))
}

/// A menu entry that queues `request`.
fn item(ui: &mut Ui, ctx: &mut FileCtx<'_>, label: &str, request: Request) {
    if ui.add(MenuItem::new(label)).clicked() {
        ctx.requests.push(request);
        ui.close();
    }
}

/// The last entry of a row's menu: asks first, and whether to the recycle bin or for good.
fn delete_item(ui: &mut Ui, ctx: &mut FileCtx<'_>, target: Target, rel: &str) {
    ui.separator();
    if ui.add(MenuItem::new(t(k::mod_files::DELETE)).danger()).clicked() {
        ctx.requests.push(Request::DeleteFile(target, rel.to_owned()));
        ui.close();
    }
}

/// Files a tool wrote (a cache, often) go to the mod that keeps them; only the overwrite has it.
fn send_item(ui: &mut Ui, ctx: &mut FileCtx<'_>, target: Target, rel: &str) {
    if target.is_none() {
        ui.separator();
        item(ui, ctx, t(k::mod_files::SEND_TO_MOD), Request::SendOverwrite(rel.to_owned()));
    }
}

fn fold_item(ui: &mut Ui, label: &str, fold: &mut Option<Fold>, value: Fold) {
    if ui.add(MenuItem::new(label)).clicked() {
        *fold = Some(value);
        ui.close();
    }
}

/// The whole-tree entries every row's menu has in the tree.
fn tree_menu(ui: &mut Ui, fold: &mut Option<Fold>) {
    fold_item(ui, t(k::tree::EXPAND_ALL), fold, Fold::All(true));
    fold_item(ui, t(k::tree::COLLAPSE_ALL), fold, Fold::All(false));
}

impl ModFilesPanel {
    pub(super) fn dir_row(
        &self,
        ui: &mut Ui,
        ctx: &mut FileCtx<'_>,
        target: Target,
        node: u32,
        head: &Header,
        fold: &mut Option<Fold>,
    ) {
        let p = Palette::get(ui.ctx());
        let d = &self.tree.dirs[node as usize];
        let open = self.tree.is_open(node, self.open_default(), &self.flipped);
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click_and_drag());
        super::drag::start(&response, target, &d.rel);
        if response.hovered() {
            ui.painter().rect_filled(rect, 4.0, p.fill2);
        }
        let mut cells = Cells::new();
        let cell = indented(head.cell(PATH, rect), f32::from(d.depth.saturating_sub(1)) * INDENT);
        if let Some(c) = cell {
            let arrow = if open { "⏷" } else { "⏵" };
            let font = TextStyle::Body.resolve(ui.style());
            let clip = ui.painter().with_clip_rect(c);
            clip.text(pos2(c.left() + 4.0, c.center().y), Align2::LEFT_CENTER, arrow, font, p.text3);
        }
        cells.body(ui, indented(cell, 20.0), &d.name, p.text);
        // Wins and losses below, colored as the files' states.
        if let Some(c) = head.cell(STATE, rect) {
            let small = TextStyle::Small.resolve(ui.style());
            let mut x = c.left();
            for (n, sign, color) in [(d.wins, "+", p.ok), (d.loses, "−", p.danger)] {
                if n > 0 {
                    let g = ui.painter().layout_no_wrap(format!("{sign}{n}"), small.clone(), color);
                    let w = g.size().x;
                    ui.painter().galley(pos2(x, c.center().y - g.size().y / 2.0), g, color);
                    x += w + 6.0;
                }
            }
        }
        let has_counts = d.wins.saturating_add(d.loses) > 0;
        let response = cells.tooltip(response, has_counts, |ui| {
            let (wins, loses) = (d.wins.to_string(), d.loses.to_string());
            ui.label(tf(k::mod_files::FOLDER_COUNTS, &[("wins", &wins), ("loses", &loses)]));
        });
        if crate::ui::explorer_click(&response) {
            let path = moon_overlay::path::join(&dir_of(ctx.session, target), &d.rel);
            ctx.requests.push(Request::OpenPath(path));
        } else if response.clicked() {
            *fold = Some(Fold::Toggle(node));
        }
        response.context_menu(egui_glass::frost::menu_contents(|ui| {
            let label = if open { t(k::tree::COLLAPSE) } else { t(k::tree::EXPAND) };
            fold_item(ui, label, fold, Fold::Toggle(node));
            tree_menu(ui, fold);
            ui.separator();
            let path = moon_overlay::path::join(&dir_of(ctx.session, target), &d.rel);
            item(ui, ctx, t(k::tree::OPEN_FOLDER), Request::OpenPath(path.clone()));
            item(ui, ctx, t(k::tree::REVEAL), Request::Reveal(path.clone()));
            copy_path_item(ui, t(k::tree::COPY_PATH), &[path]);
            send_item(ui, ctx, target, &d.rel);
            delete_item(ui, ctx, target, &d.rel);
        }));
    }
}

/// A file row; `(tree, depth)`: shown in the tree at `depth` (its name only), else flat
/// (its full path).
pub(super) fn file_row(
    ui: &mut Ui,
    ctx: &mut FileCtx<'_>,
    target: Target,
    line: &Line,
    (tree, depth): (bool, u16),
    head: &Header,
    fold: &mut Option<Fold>,
) {
    let p = Palette::get(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click_and_drag());
    super::drag::start(&response, target, &line.path);
    if response.hovered() {
        ui.painter().rect_filled(rect, 4.0, p.fill2);
    }
    let (color, state_color) = match line.state {
        State::Loses => (p.text3, p.danger),
        State::Wins => (p.text, p.ok),
        State::Hidden | State::Inactive => (p.text3, p.text3),
        State::Unique => (p.text, p.text3),
    };
    let mut cells = Cells::new();
    let (shown, indent) = if tree {
        (line.path.rsplit('/').next().unwrap_or_default(), f32::from(depth) * INDENT + 20.0)
    } else {
        (&*line.path, 0.0)
    };
    cells.body(ui, indented(head.cell(PATH, rect), indent), shown, color);
    cells.small(ui, head.cell(STATE, rect), line.state.label(), state_color, false);
    cells.small(ui, head.cell(OTHERS, rect), &line.names, p.text3, false);
    // In the tree the row has the name only: the tooltip tells the whole path.
    let response = cells.tooltip(response, tree, |ui| {
        ui.label(&*line.path);
    });
    if crate::ui::explorer_click(&response) {
        let path = moon_overlay::path::join(&dir_of(ctx.session, target), &line.path);
        ctx.requests.push(Request::Reveal(path));
    } else if response.double_clicked() {
        let path = moon_overlay::path::join(&dir_of(ctx.session, target), &line.path);
        ctx.requests.push(Request::OpenPath(path));
    }
    response.context_menu(egui_glass::frost::menu_contents(|ui| {
        path_menu(ui, ctx, target, line);
        send_item(ui, ctx, target, &line.path);
        delete_item(ui, ctx, target, &line.path);
        if tree {
            ui.separator();
            tree_menu(ui, fold);
        }
    }));
}

/// The per-path menu, as in the mod information window.
fn path_menu(ui: &mut Ui, ctx: &mut FileCtx<'_>, target: Target, line: &Line) {
    let session = ctx.session;
    let mine = moon_overlay::path::join(&dir_of(session, target), &line.path);
    if crate::ui::preview::supported(&mine) {
        item(ui, ctx, t(k::mod_info::PREVIEW), Request::Preview(mine.clone()));
    }
    item(ui, ctx, t(k::tree::OPEN), Request::OpenPath(mine.clone()));
    item(ui, ctx, t(k::tree::REVEAL), Request::Reveal(mine.clone()));
    copy_path_item(ui, t(k::tree::COPY_PATH), &[mine]);
    // Hiding renames a mod's file; the overwrite directory has no such list.
    if let Some(id) = target {
        let files = vec![line.path.to_string()];
        if line.state == State::Hidden {
            item(ui, ctx, t(k::tree::UNHIDE), Request::UnhideFiles(id, files));
        } else {
            item(ui, ctx, t(k::tree::HIDE), Request::HideFiles(id, files));
        }
    }
    if line.state == State::Loses
        && let Some(&winner) = line.others.first()
    {
        ui.separator();
        let theirs = moon_overlay::path::join(&dir_of(session, winner), &line.path);
        let name = name_of(session, winner);
        item(ui, ctx, &tf(k::common::OPEN_WINNING_FILE, &[("name", name)]), Request::OpenPath(theirs.clone()));
        item(ui, ctx, t(k::common::REVEAL_THE_WINNING_FILE), Request::Reveal(theirs));
        if let Some(winner) = winner {
            item(ui, ctx, &tf(k::common::GO_TO, &[("name", name)]), Request::Select(winner));
        }
    }
}
