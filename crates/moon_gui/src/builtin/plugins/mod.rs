//! The Plugins tab: the load order of a Bethesda game's `.esp`/`.esm`/`.esl` files, as in
//! MO2. Check a plugin to enable it, drag rows (or use the move buttons) to reorder.
//!
//! Load order indexes and missing masters depend on the whole list, so they are computed
//! when the list changes (session generation or an edit from this tab), not every frame.

mod records;
mod row;
mod tooltip;

use crate::plugin_api::{Panel, PanelCtx, Request};
use crate::ui::stripes;
use egui::{Align, Layout, RichText, ScrollArea, Ui};
use egui_glass::{Button, Palette, widgets::SortBy};
use moon_core::Session;
use moon_i18n::{k, t};
use rustc_hash::FxHashSet;

use super::list::{self, Col, Width};
use crate::ui::icons::Icon;

const ROW: f32 = 22.0;

/// What is shown per plugin besides the list itself.
#[derive(Debug, Default)]
struct Derived {
    /// `0A`, `FE:001`, or empty for disabled plugins.
    index: Vec<String>,
    /// Missing masters, joined for the tooltip; empty when none.
    missing: Vec<String>,
    /// The providing mod's name, or `<data>` for the game's own files.
    origin: Vec<String>,
    flags: Vec<String>,
    flag_width: f32,
}

fn flag_label(kind: &str, files: &[String]) -> String {
    let mut label = kind.to_owned();
    for ext in ["INI", "BSA", "BA2"] {
        if files.iter().any(|name| name.rsplit_once('.').is_some_and(|(_, e)| e.eq_ignore_ascii_case(ext))) {
            if !label.is_empty() {
                label.push(' ');
            }
            label.push_str(ext);
        }
    }
    label
}

impl Derived {
    fn new(session: &Session) -> Self {
        let list = session.plugins();
        let light = session.instance.game.plugins.as_ref().is_some_and(|r| r.light);
        let mods = session.mods();
        let flags: Vec<_> = list
            .plugins()
            .iter()
            .map(|p| {
                let kind = if p.header.light {
                    "ESL"
                } else if p.header.master {
                    "ESM"
                } else {
                    ""
                };
                flag_label(kind, session.plugin_companions(&p.name))
            })
            .collect();
        // Leave the name column its space when there are no companion flags.
        let flag_width = match flags.iter().map(String::len).max().unwrap_or_default() {
            0..=3 => 34.0,
            4..=7 => 58.0,
            8..=11 => 82.0,
            _ => 110.0,
        };
        Self {
            flags,
            flag_width,
            index: list.indexes(light).into_iter().map(Option::unwrap_or_default).collect(),
            missing: list.missing_masters().into_iter().map(|m| m.join(", ")).collect(),
            origin: list
                .plugins()
                .iter()
                .map(|p| {
                    p.origin.and_then(|id| mods.get(id)).map_or_else(|| "<data>".to_owned(), |e| e.name.to_string())
                })
                .collect(),
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct PluginsPanel {
    /// The generation `derived` was computed for; `None` after an edit from this tab.
    key: Option<u64>,
    derived: Derived,
    records: records::Scan,
    /// Selected plugins, by lowercase name (names survive reordering, indexes do not).
    selected: FxHashSet<String>,
    anchor: Option<String>,
    filter: String,
    /// [`order_hash`] of the list `derived` was computed for.
    order: u64,
    /// The plugin (lowercase) to scroll to in the next frame.
    show: Option<String>,
}

/// A fingerprint of the load order: names, enabled states and origins in order.
pub(crate) fn order_hash(session: &Session) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = rustc_hash::FxHasher::default();
    for p in session.plugins().plugins() {
        (&p.name, p.enabled, p.origin).hash(&mut h);
    }
    h.finish()
}

impl PluginsPanel {
    fn select_row(&mut self, key: &str, shown: impl Iterator<Item = String>, additive: bool, shift: bool) {
        if shift && let Some(anchor) = &self.anchor {
            let names: Vec<_> = shown.collect();
            if let Some(start) = names.iter().position(|n| n == anchor)
                && let Some(end) = names.iter().position(|n| n == key)
            {
                if !additive {
                    self.selected.clear();
                }
                self.selected.extend(names[start.min(end)..=start.max(end)].iter().cloned());
                return;
            }
        }
        self.anchor = Some(key.to_owned());
        if !additive {
            self.selected.clear();
        }
        if !self.selected.remove(key) {
            self.selected.insert(key.to_owned());
        }
    }

    fn movable_names(&self, session: &Session) -> Vec<String> {
        session
            .plugins()
            .plugins()
            .iter()
            .filter(|p| self.selected.contains(&p.key) && !session.plugins().is_locked(p))
            .map(|p| p.name.clone())
            .collect()
    }

    /// Queue a request that changes the list; the derived columns follow next frame.
    fn push(&mut self, ctx: &mut PanelCtx<'_>, request: Request) {
        ctx.requests.push(request);
        self.key = None;
    }

    fn toolbar(&mut self, ui: &mut Ui, ctx: &mut PanelCtx<'_>) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.spacing_mut().icon_spacing = 2.0;
            let compact = ui.available_width() < 420.0;
            let plugins = ctx.session.plugins();
            let list = plugins.plugins();
            let first = list.iter().position(|p| self.selected.contains(&p.key) && !plugins.is_locked(p));
            // MO2's "Sort": LOOT's order, for the games LOOT knows.
            let loot = moon_loot::LootGame::for_id(&ctx.session.instance.game.id).is_some();
            if ctx.sorting_plugins {
                ui.add(egui::Spinner::new().size(14.0));
                ui.label(RichText::new(t(k::plugins::SORTING)).size(12.0));
            } else {
                let sort = if compact {
                    crate::ui::icons::small(Icon::Sort)
                } else {
                    Button::new(t(k::plugins::SORT)).icon(Icon::Sort.image(), egui::vec2(14.0, 14.0)).small()
                };
                if ui.add_enabled(loot, sort).on_hover_text(t(k::plugins::SORT_HINT)).clicked() {
                    ctx.requests.push(Request::SortPlugins);
                }
            }
            ui.checkbox(&mut ctx.plugin_records, RichText::new(t(k::common::COL_CONFLICTS)).small())
                .on_hover_text(format!("{}\n{}", t(k::plugins::RECORDS), t(k::plugins::RECORDS_HINT)));
            if ctx.plugin_records {
                self.records.update(ui, ctx.session, (ctx.generation, self.order));
            } else if self.records.active() {
                self.records = records::Scan::default();
            }
            ui.checkbox(&mut ctx.follow_origin, RichText::new(t(k::plugins::FOLLOW)).small())
                .on_hover_text(t(k::settings::FOLLOW_ORIGIN));
            if let Some(first) = first {
                let names = self.movable_names(ctx.session);
                if ui
                    .add(crate::ui::icons::small(crate::ui::icons::Icon::Up))
                    .on_hover_text(t(k::plugins::MOVE_UP))
                    .clicked()
                {
                    let previous = list[..first].iter().rposition(|p| !plugins.is_locked(p)).unwrap_or(first);
                    self.push(ctx, Request::MovePlugins(names.clone(), previous));
                }
                if ui
                    .add(crate::ui::icons::small(crate::ui::icons::Icon::Down))
                    .on_hover_text(t(k::plugins::MOVE_DOWN))
                    .clicked()
                {
                    let next = list[first.saturating_add(1)..]
                        .iter()
                        .position(|p| !plugins.is_locked(p))
                        .map_or(first, |n| first.saturating_add(n).saturating_add(1));
                    self.push(ctx, Request::MovePlugins(names, next));
                }
            }
            let active = list.iter().filter(|p| p.enabled).count();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let count = if compact {
                    format!("{active}/{}", list.len())
                } else {
                    format!("{} {active} / {}", t(k::mods::ACTIVE), list.len())
                };
                ui.label(RichText::new(count).small());
                // MO2's save / restore buttons of the plugins tab.
                if ui
                    .add(crate::ui::icons::small(crate::ui::icons::Icon::Save))
                    .on_hover_text(t(k::plugins::BACK_UP_THE_LOAD_ORDER))
                    .clicked()
                {
                    ctx.requests.push(Request::BackupPlugins);
                }
                if ui
                    .add(crate::ui::icons::small(crate::ui::icons::Icon::Restore))
                    .on_hover_text(t(k::plugins::RESTORE_A_LOAD_ORDER_BACKUP))
                    .clicked()
                {
                    ctx.requests.push(Request::RestorePlugins);
                }
            });
        });
        crate::ui::search::field(ui, &mut self.filter, t(k::common::FILTER), ui.available_width());
    }
}

/// The scroll offset with row `row` of `rows` in the middle of a list `height` high. Kept in the
/// scrollable range: past it, the list would jump back in the next frame.
fn offset_of(row: usize, rows: usize, height: f32) -> f32 {
    let middle = (row as f32 + 0.5).mul_add(ROW, -height / 2.0);
    middle.min((rows as f32).mul_add(ROW, -height)).max(0.0)
}

impl PluginsPanel {
    /// Order the shown plugin indexes by the header's column.
    fn sort_rows(&self, session: &Session, shown: &mut [usize], sort: SortBy) {
        let list = session.plugins().plugins();
        let flag = |i: usize| (list[i].header.master, list[i].header.light);
        match sort.column {
            row::NAME => shown.sort_by(|&a, &b| list[a].key.cmp(&list[b].key)),
            row::ORIGIN => shown.sort_by_cached_key(|&i| self.derived.origin[i].to_lowercase()),
            row::CONFLICTS => shown.sort_by_key(|&i| self.records.get(i).map_or(0, records::Conflict::rank)),
            row::FLAGS => shown.sort_by_key(|&i| std::cmp::Reverse((flag(i), &self.derived.flags[i]))),
            // Disabled plugins have no index: after the enabled ones, in load order.
            row::INDEX => shown.sort_by_key(|&i| (self.derived.index[i].is_empty(), i)),
            _ => {}
        }
        if sort.descending {
            shown.reverse();
        }
    }
}

impl Panel for PluginsPanel {
    fn applies(&self, session: &Session) -> bool {
        session.instance.game.plugins.is_some()
    }

    fn id(&self) -> &'static str {
        "plugins"
    }

    fn title(&self) -> &str {
        t(k::plugins::TAB_PLUGINS)
    }

    fn show_item(&mut self, name: &str) {
        let key = name.to_lowercase();
        // A filter that hides the plugin would leave the user with nothing to see.
        self.filter.clear();
        self.anchor = Some(key.clone());
        self.selected.clear();
        self.selected.insert(key.clone());
        self.show = Some(key);
    }

    fn ui(&mut self, ui: &mut Ui, ctx: &mut PanelCtx<'_>) {
        let p = Palette::get(ui.ctx());
        if ctx.session.instance.game.plugins.is_none() {
            ui.label(RichText::new(t(k::plugins::THIS_GAME_HAS_NO_PLUGIN_LOAD_ORDER)).color(p.text3));
            return;
        }
        // The columns are by position: any change of the list (a restored backup, a LOOT sort,
        // an edit elsewhere) must recompute them. Hashing ~100-2000 names per frame is cheap.
        let order = order_hash(ctx.session);
        if self.key != Some(ctx.generation) || self.order != order {
            self.derived = Derived::new(ctx.session);
            self.key = Some(ctx.generation);
            self.order = order;
        }
        self.toolbar(ui, ctx);
        self.records.show(ctx.session, ui.ctx());
        let filter = crate::ui::search::filter(ui.ctx(), &self.filter);
        let shown: Vec<usize> = ctx
            .session
            .plugins()
            .plugins()
            .iter()
            .enumerate()
            .filter(|(_, pl)| filter.matches(&pl.name))
            .map(|(i, _)| i)
            .collect();
        if shown.is_empty() {
            ui.label(RichText::new(t(k::plugins::NO_PLUGINS)).color(p.text3));
            return;
        }
        let mut shown = shown;
        let mut columns = vec![
            Col::new("name", t(k::common::COL_NAME), Width::Fill),
            Col::new("mod", t(k::common::COL_MOD), Width::Share(0.22)),
            Col::new("flags", t(k::plugins::COL_FLAGS), Width::Fixed(self.derived.flag_width)),
            Col::new("priority", t(k::common::COL_PRIORITY), Width::Fixed(46.0)),
            Col::new("index", t(k::plugins::COL_INDEX), Width::Fixed(48.0)),
        ];
        if ctx.plugin_records {
            columns.push(Col::new("records", t(k::common::COL_CONFLICTS), Width::Fixed(77.0)));
        }
        let view = ctx.lists.entry("plugins".to_owned()).or_default();
        let head = list::header(ui, &columns, view, SortBy::new(row::PRIORITY, false));
        let sort = head.sort;
        self.sort_rows(ctx.session, &mut shown, sort);
        let can_drag = sort == SortBy::new(row::PRIORITY, false);
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut area = ScrollArea::vertical().auto_shrink(false);
        if let Some(key) = self.show.take() {
            let plugins = ctx.session.plugins().plugins();
            if let Some(row) = shown.iter().position(|&i| plugins[i].key == key) {
                area = area.vertical_scroll_offset(offset_of(row, shown.len(), ui.available_height()));
            }
        }
        area.show_rows(ui, ROW, shown.len(), |ui, range| {
            stripes::paint(ui, &p, stripes::List::Plugins, range.clone(), ROW);
            if list::select_all(ui) {
                let plugins = ctx.session.plugins().plugins();
                self.anchor = None;
                self.selected = shown.iter().map(|&i| plugins[i].key.clone()).collect();
            }
            let allow_hover = ui.ctx().dragged_id().is_none()
                && !egui::DragAndDrop::has_any_payload(ui.ctx())
                && ui.ctx().pointer_hover_pos().is_some_and(|pos| {
                    head.cols
                        .iter()
                        .enumerate()
                        .any(|(i, col)| i != row::NAME && col.is_some_and(|x| x.contains(pos.x)))
                });
            let picked = if ctx.plugin_records && self.selected.len() == 1 {
                ctx.session.plugins().plugins().iter().position(|p| self.selected.contains(&p.key))
            } else {
                None
            };
            let rows = &shown[range];
            for &i in rows {
                self.row(ui, ctx, (&shown, i, picked), &head, can_drag, allow_hover);
            }
            if can_drag {
                self.drop_rows(ui, ctx, rows);
                crate::ui::drag_scroll::for_payload::<usize>(ui);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_uses_display_order_and_ctrl_preserves_other_selections() {
        let mut panel = PluginsPanel::default();
        let shown = || ["d", "b", "a", "c"].into_iter().map(String::from);
        panel.select_row("a", shown(), false, false);
        panel.select_row("d", shown(), false, true);
        assert_eq!(panel.selected, ["d", "b", "a"].into_iter().map(String::from).collect());
        panel.select_row("c", shown(), false, true);
        assert_eq!(panel.selected, ["a", "c"].into_iter().map(String::from).collect());
        panel.select_row("b", shown(), true, false);
        panel.select_row("a", shown(), true, false);
        panel.select_row("d", shown(), true, true);
        assert_eq!(panel.selected.len(), 4);
        panel.select_row("b", ["b"].into_iter().map(String::from), false, true);
        assert_eq!(panel.selected.len(), 1);
        assert!(panel.selected.contains("b"));
    }

    #[test]
    fn a_shown_plugin_is_in_the_middle_as_far_as_the_list_allows() {
        let height = 10.0 * ROW;
        assert_eq!(offset_of(2, 100, height), 0.0);
        assert_eq!(offset_of(50, 100, height), 45.5 * ROW);
        assert_eq!(offset_of(99, 100, height), 90.0 * ROW);
        assert_eq!(offset_of(3, 5, height), 0.0, "a list shorter than the view does not scroll");
    }

    #[test]
    fn flags_keep_the_plugin_type_and_show_each_companion_type_once() {
        let files = ["Cool - Main.ba2", "Cool - Textures.BA2", "Cool.ini", "Cool.Bsa"].map(String::from);
        assert_eq!(flag_label("ESL", &files), "ESL INI BSA BA2");
        assert_eq!(flag_label("", &files[..2]), "BA2");
        assert_eq!(flag_label("ESM", &[]), "ESM");
    }
}
