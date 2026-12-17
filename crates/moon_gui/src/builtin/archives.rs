//! The Archives tab: the `.bsa` / `.ba2` files the game sees, which mod provides each, and the
//! plugin that loads it (MO2's archives tab, read-only: the engine decides, not the list).

use crate::plugin_api::{Panel, PanelCtx, Request};
use egui::{ScrollArea, Sense, Ui, vec2};
use egui_glass::{MenuItem, Palette, widgets::SortBy};
use moon_core::{Archive, Session};
use moon_i18n::{k, t, tf};

use super::list::{self, Cells, Col, Width};

const ROW: f32 = 24.0;
const NAME: usize = 0;
const ORIGIN: usize = 1;
const LOADED: usize = 2;

#[derive(Debug, Default)]
pub(super) struct ArchivesPanel {
    /// The session generation the list was built for.
    generation: Option<u64>,
    list: Vec<Archive>,
    filter: String,
}

impl Panel for ArchivesPanel {
    fn id(&self) -> &'static str {
        "archives"
    }

    fn title(&self) -> &str {
        t(k::archives::TAB)
    }

    /// Only Bethesda games (the ones with a plugin load order) have archives loaded by name.
    fn applies(&self, session: &Session) -> bool {
        session.instance.game.plugins.is_some()
    }

    fn ui(&mut self, ui: &mut Ui, ctx: &mut PanelCtx<'_>) {
        let p = Palette::get(ui.ctx());
        if self.generation != Some(ctx.generation) {
            self.list = ctx.session.archives();
            self.generation = Some(ctx.generation);
        }
        let loaded = self.list.iter().filter(|a| a.plugin.is_some()).count();
        let hint = format!(
            "{} ({})",
            t(k::common::FILTER),
            tf(k::archives::COUNT, &[("loaded", &loaded.to_string()), ("n", &self.list.len().to_string())])
        );
        egui_glass::widgets::search_field(ui, &mut self.filter, &hint, ui.available_width());
        if self.list.is_empty() {
            ui.label(egui::RichText::new(t(k::archives::NONE)).color(p.text3));
            return;
        }
        let needle = self.filter.to_lowercase();
        let origin = |a: &Archive| {
            a.origin
                .and_then(|id| ctx.session.mods().get(id))
                .map_or_else(|| t(k::archives::GAME).to_owned(), |e| e.name.clone())
        };
        let mut shown: Vec<(&Archive, String)> = self
            .list
            .iter()
            .map(|a| (a, origin(a)))
            .filter(|(a, o)| {
                needle.is_empty() || a.name.to_lowercase().contains(&needle) || o.to_lowercase().contains(&needle)
            })
            .collect();
        let columns = [
            Col::new("name", t(k::common::COL_NAME), Width::Fill),
            Col::new("mod", t(k::common::COL_MOD), Width::Share(0.3)),
            Col::new("plugin", t(k::archives::COL_LOADED_BY), Width::Share(0.28)),
        ];
        let view = ctx.lists.entry("archives".to_owned()).or_default();
        let head = list::header(ui, &columns, view, SortBy::new(NAME, false));
        match head.sort.column {
            ORIGIN => shown.sort_by_cached_key(|(_, o)| o.to_lowercase()),
            LOADED => shown.sort_by_key(|(a, _)| a.plugin.is_none()),
            _ => {} // listed by name
        }
        if head.sort.descending {
            shown.reverse();
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW, shown.len(), |ui, range| {
            list::copy_selection(ui, || shown.iter().map(|(a, _)| a.name.as_str()).collect::<Vec<_>>().join("\n"));
            for (archive, origin) in &shown[range] {
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                if response.hovered() {
                    ui.painter().rect_filled(rect, 4.0, p.fill2);
                }
                // Not loaded by any plugin: the game ignores it unless its INI lists it.
                let color = if archive.plugin.is_some() { p.text } else { p.text3 };
                let mut cells = Cells::new();
                cells.body(ui, head.cell(NAME, rect), &archive.name, color);
                cells.small(ui, head.cell(ORIGIN, rect), origin, p.text2, false);
                let plugin = archive.plugin.as_deref().unwrap_or("—");
                cells.small(ui, head.cell(LOADED, rect), plugin, p.text3, false);
                let response = cells.tooltip(response, false, |_| {});
                if crate::ui::explorer_click(&response) {
                    ctx.requests.push(Request::Reveal(archive.path.clone()));
                }
                if let Some(id) = archive.origin {
                    response.context_menu(egui_glass::frost::menu_contents(|ui| {
                        if ui.add(MenuItem::new(t(k::tree::SELECT_ORIGIN))).clicked() {
                            ctx.requests.push(Request::Select(id));
                            ui.close();
                        }
                    }));
                }
            }
        });
    }
}
