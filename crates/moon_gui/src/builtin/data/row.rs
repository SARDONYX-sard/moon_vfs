//! One row of the Data tree, painted directly: a folder (arrow, name, conflict count) or a
//! file (name, loser count, origin mod), each with MO2's context menu.

use crate::plugin_api::{PanelCtx, Request};
use egui::{Align2, Rangef, Rect, RichText, Sense, TextStyle, Ui, pos2, vec2};
use egui_glass::Palette;
use moon_i18n::{k, t, tf};

use super::super::list::copy_path_item;
use super::packed;
use super::{DataPanel, Fold, GAME, INDENT, NAME, ORIGIN, ROW, elided, layer_name, menu_item, source_of};

impl DataPanel {
    pub(super) fn dir_row(
        &self,
        ui: &mut Ui,
        ctx: &mut PanelCtx<'_>,
        node: u32,
        cols: &[Option<Rangef>],
        fold: &mut Option<Fold>,
    ) {
        let p = &Palette::get(ui.ctx());
        let n = &self.tree.nodes[node as usize];
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
        if response.hovered() {
            ui.painter().rect_filled(rect, 4.0, p.fill2);
        }
        // The name column is the list itself: never hidden. It may be moved after the others.
        let (left, mut right) = cols[NAME].map_or((rect.left(), rect.right()), |c| (c.min, c.max));
        let x = left + f32::from(n.depth.saturating_sub(1)) * INDENT + 4.0;
        let arrow = if n.open { "⏷" } else { "⏵" };
        let font = TextStyle::Body.resolve(ui.style());
        let clip = ui.painter().with_clip_rect(Rect::from_x_y_ranges(left..=right, rect.y_range()));
        clip.text(pos2(x, rect.center().y), Align2::LEFT_CENTER, arrow, font.clone(), p.text3);
        if n.conflicts > 0 {
            let small = TextStyle::Small.resolve(ui.style());
            let count = ui.painter().layout_no_wrap(n.conflicts.to_string(), small, p.warn);
            right -= count.size().x;
            ui.painter().galley(pos2(right, rect.center().y - count.size().y / 2.0), count, p.warn);
            right -= 8.0;
        }
        let name = elided(ui, &n.name, font, p.text, right - x - 16.0);
        clip.galley(pos2(x + 16.0, rect.center().y - name.size().y / 2.0), name, p.text);
        let archive = packed::source(&self.tree.sources, n.sample);
        if archive.is_none() && crate::ui::explorer_click(&response) {
            ctx.requests.push(Request::OpenPath(source_of(ctx.session, n.sample, &n.rel)));
        } else if response.clicked() {
            *fold = Some(Fold::Toggle(node));
        }
        response.context_menu(egui_glass::frost::menu_contents(|ui| {
            let label = if n.open { t(k::tree::COLLAPSE) } else { t(k::tree::EXPAND) };
            if menu_item(ui, label) {
                *fold = Some(Fold::Toggle(node));
            }
            if menu_item(ui, t(k::tree::EXPAND_BELOW)) {
                *fold = Some(Fold::Below(node, true));
            }
            if menu_item(ui, t(k::tree::COLLAPSE_BELOW)) {
                *fold = Some(Fold::Below(node, false));
            }
            ui.separator();
            self.export_menu(ui, ctx);
            ui.separator();
            if let Some(source) = archive {
                if menu_item(ui, t(k::tree::REVEAL_ARCHIVE)) {
                    ctx.requests.push(Request::Reveal(source.archive.path.clone()));
                }
                copy_path_item(ui, t(k::tree::COPY_PATH), &[&source.archive.path]);
                return;
            }
            // The folder as it is in the mod that wins one of its files.
            let path = source_of(ctx.session, n.sample, &n.rel);
            if menu_item(ui, t(k::tree::OPEN_FOLDER)) {
                ctx.requests.push(Request::OpenPath(path.clone()));
            }
            if menu_item(ui, t(k::tree::REVEAL)) {
                ctx.requests.push(Request::Reveal(path.clone()));
            }
            copy_path_item(ui, t(k::tree::COPY_PATH), &[path]);
            // The same folder in the game's data folder, when it is there too.
            if self.real {
                let real = source_of(ctx.session, GAME, &n.rel);
                if n.sample != GAME && real.is_dir() && menu_item(ui, t(k::tree::REVEAL_GAME)) {
                    ctx.requests.push(Request::Reveal(real));
                }
            }
        }));
    }

    pub(super) fn file_ids(&self) -> impl Iterator<Item = usize> + Clone + '_ {
        self.rows.iter().filter_map(|row| match *row {
            super::Row::File { item, .. } => Some(item as usize),
            super::Row::Dir(_) => None,
        })
    }

    fn targets(
        &self,
        session: &moon_core::Session,
        picked: &super::list::FileSelection,
        item: u32,
    ) -> (Vec<std::path::PathBuf>, bool) {
        let mut trash = true;
        let mut paths = Vec::new();
        for id in picked.targets(item as usize) {
            let it = &self.tree.items[id];
            let path = if let Some(source) = packed::source(&self.tree.sources, it.winner) {
                trash = false;
                source.archive.path.clone()
            } else {
                trash &= it.winner != GAME;
                source_of(session, it.winner, &it.rel)
            };
            paths.push(path);
        }
        paths.sort_unstable();
        paths.dedup();
        (paths, trash)
    }

    pub(super) fn file_row(
        &self,
        ui: &mut Ui,
        ctx: &mut PanelCtx<'_>,
        (item, depth): (u32, u16),
        cols: &[Option<Rangef>],
        picked: &mut super::list::FileSelection,
    ) {
        let p = &Palette::get(ui.ctx());
        let session = ctx.session;
        let it = &self.tree.items[item as usize];
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
        picked.row(ui, &response, item as usize, self.file_ids(), p);
        let (left, mut right) = cols[NAME].map_or((rect.left(), rect.right()), |c| (c.min, c.max));
        let x = left + f32::from(depth) * INDENT + 20.0;
        let small = TextStyle::Small.resolve(ui.style());
        let mid = rect.center().y;
        // The origin in its column; the name column ends with the loser count.
        if let Some(col) = cols[ORIGIN] {
            let origin =
                elided(ui, layer_name(session, &self.tree.sources, it.winner), small.clone(), p.text3, col.span());
            ui.painter().galley(pos2(col.min, mid - origin.size().y / 2.0), origin, p.text3);
        }
        if !it.hidden.is_empty() {
            let count = ui.painter().layout_no_wrap(format!("+{}", it.hidden.len()), small, p.warn);
            right -= count.size().x + 8.0;
            ui.painter().galley(pos2(right, mid - count.size().y / 2.0), count, p.warn);
        }
        let shown = if depth == 0 && !self.filter.trim().is_empty() { &*it.rel } else { it.name() };
        let color = if it.hidden.is_empty() { p.text2 } else { p.ok };
        let name = elided(ui, shown, TextStyle::Body.resolve(ui.style()), color, right - x - 12.0);
        let clip = Rect::from_x_y_ranges(x..=right - 8.0, rect.y_range());
        ui.painter().with_clip_rect(clip).galley(pos2(x, mid - name.size().y / 2.0), name, color);

        // Names and origins are cut to fit: the tooltip has them whole.
        let response = response.on_hover_ui(egui_glass::frost::tooltip_contents(|ui| {
            ui.label(&*it.rel);
            ui.label(RichText::new(layer_name(session, &self.tree.sources, it.winner)).color(p.text3));
            if !it.hidden.is_empty() {
                let losers: Vec<&str> = it.hidden.iter().map(|&l| layer_name(session, &self.tree.sources, l)).collect();
                ui.label(RichText::new(tf(k::tree::ALSO_IN, &[("mods", &losers.join(", "))])).color(p.warn));
            }
        }));
        let archive = packed::source(&self.tree.sources, it.winner);
        let origin = match archive {
            Some(source) => source.archive.origin,
            None => session.mod_of_layer(it.winner),
        };
        // Built when the menu is open or the row is opened, not for every row of every frame.
        let source_path = || match archive {
            Some(source) => source.archive.path.clone(),
            None => source_of(session, it.winner, &it.rel),
        };
        let preview_of = |path: &std::path::Path| match archive {
            Some(_) if crate::ui::preview::member_supported(path, &it.rel) => {
                Some(Request::PreviewMember(path.to_path_buf(), it.rel.to_string()))
            }
            None if crate::ui::preview::supported(path) => Some(Request::Preview(path.to_path_buf())),
            _ => None,
        };
        response.context_menu(egui_glass::frost::menu_contents(|ui| {
            let (paths, trash) = self.targets(session, picked, item);
            let multiple = picked.targets(item as usize).count() > 1;
            if super::list::file_menu(ui, ctx, paths, trash) {
                ctx.requests.push(Request::Rescan);
            }
            if multiple {
                return;
            }
            let path = source_path();
            if let Some(request) = preview_of(&path)
                && menu_item(ui, t(k::mod_info::PREVIEW))
            {
                ctx.requests.push(request);
            }
            if archive.is_none() && menu_item(ui, t(k::tree::OPEN)) {
                ctx.requests.push(Request::OpenPath(path.clone()));
            }
            if archive.is_none()
                && crate::ui::executables::can_register(&path)
                && menu_item(ui, t(k::tree::ADD_EXECUTABLE))
            {
                ctx.requests.push(Request::AddExecutable(path.clone()));
            }
            // A game file a mod replaces: the game's own copy.
            if it.in_game && it.winner != GAME && menu_item(ui, t(k::tree::REVEAL_GAME)) {
                ctx.requests.push(Request::Reveal(source_of(session, GAME, &it.rel)));
            }

            if let Some(origin) = origin {
                if menu_item(ui, t(k::tree::SELECT_ORIGIN)) {
                    ctx.requests.push(Request::Select(origin));
                }
                if menu_item(ui, t(k::mod_info::OPEN_ORIGIN_INFO)) {
                    ctx.requests.push(Request::ModInfo(origin));
                }
                if archive.is_none() && menu_item(ui, t(k::tree::HIDE)) {
                    ctx.requests.push(Request::HideFiles(origin, vec![it.rel.to_string()]));
                }
            }
            ui.separator();
            self.export_menu(ui, ctx);
        }));
        // A click picks the mod the file comes from in the list, as MO2's data tab does.
        if crate::ui::explorer_click(&response) {
            ctx.requests.push(Request::RevealMany(self.targets(session, picked, item).0));
        } else if response.clicked() && ui.input(|i| i.modifiers.is_none()) {
            if ctx.follow_origin
                && let Some(origin) = origin
            {
                ctx.requests.push(Request::Select(origin));
            }
            if response.double_clicked() {
                let path = source_path();
                if archive.is_none() {
                    ctx.requests.push(Request::OpenPath(path));
                } else if let Some(request) = preview_of(&path) {
                    ctx.requests.push(request);
                }
            }
        }
    }
}
