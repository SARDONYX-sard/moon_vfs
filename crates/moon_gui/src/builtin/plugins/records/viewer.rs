use std::sync::{Arc, OnceLock, Weak};

use egui::{Context, ScrollArea, Ui};
use egui_glass::{GlassWindow, Palette};
use moon_core::Session;
use moon_i18n::{k, t};
use rustc_hash::FxHashMap;

use super::{
    Conflict,
    detail::{self, Field, Overlap, Source},
};

type ResultSlot<T> = OnceLock<std::io::Result<Vec<T>>>;
type Task<T> = Arc<ResultSlot<T>>;

fn task<T: Send + Sync + 'static>(
    ctx: &Context,
    read: impl FnOnce(&Weak<ResultSlot<T>>) -> std::io::Result<Vec<T>> + Send + 'static,
) -> Task<T> {
    let slot = Task::default();
    let weak = Arc::downgrade(&slot);
    let ctx = ctx.clone();
    let thread = std::thread::Builder::new().name("record_detail".into()).spawn(move || {
        let result = read(&weak);
        if let Some(slot) = weak.upgrade() {
            let _ = slot.set(result);
            ctx.request_repaint();
        }
    });
    if let Err(e) = thread {
        let _ = slot.set(Err(e));
    }
    slot
}

fn ready<'a, T>(ui: &mut Ui, slot: &'a Task<T>) -> Option<&'a [T]> {
    match slot.get() {
        Some(Ok(rows)) => Some(rows),
        Some(Err(e)) => {
            ui.colored_label(Palette::get(ui.ctx()).danger, e.to_string());
            None
        }
        None => {
            ui.spinner();
            None
        }
    }
}

#[derive(Debug)]
pub(super) struct Viewer {
    current: usize,
    peer: usize,
    peers: Vec<usize>,
    pair: [Source; 2],
    rows: Task<Overlap>,
    fields: Option<(usize, Task<Field>)>,
    filter: String,
    changes: bool,
    matches: Vec<usize>,
}

impl Viewer {
    pub(super) fn new(current: usize, conflict: &Conflict, session: &Session, ctx: &Context) -> Option<Self> {
        let peers: Vec<_> = conflict.later.iter().rev().chain(conflict.earlier.iter().rev()).copied().collect();
        let peer = *peers.first()?;
        let (pair, rows) = load(ctx, session, current, peer);
        Some(Self {
            current,
            peer,
            peers,
            pair,
            rows,
            fields: None,
            filter: String::new(),
            changes: false,
            matches: Vec::new(),
        })
    }

    pub(super) fn show(&mut self, ctx: &Context, session: &Session) -> bool {
        let mut open = true;
        let list = session.plugins().plugins();
        GlassWindow::new("record_conflicts", t(k::plugins::DETAILS)).modal(0.85).show(ctx, &mut open, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(&list[self.current].name);
                ui.label(t(k::plugins::COMPARE_WITH));
                let before = self.peer;
                egui::ComboBox::from_id_salt("peer").width(280.0).selected_text(&list[self.peer].name).show_ui(
                    ui,
                    egui_glass::frost::menu_contents(|ui| {
                        for &peer in &self.peers {
                            ui.selectable_value(&mut self.peer, peer, &list[peer].name);
                        }
                    }),
                );
                if self.peer != before {
                    (self.pair, self.rows) = load(ctx, session, self.current, self.peer);
                    self.fields = None;
                    self.filter.clear();
                    self.matches.clear();
                }
                ui.checkbox(&mut self.changes, t(k::plugins::CHANGES_ONLY));
            });
            ui.separator();
            let Some(rows) = ready(ui, &self.rows) else { return };
            if rows.is_empty() {
                ui.label(t(k::plugins::NO_SHARED_RECORDS));
                return;
            }
            let mut selected = None;
            ui.horizontal_top(|ui| {
                let width = ui.available_width();
                ui.allocate_ui_with_layout(
                    egui::vec2(width * 0.32, ui.available_height()),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        let hint = format!("{} ({})", t(k::common::FILTER), rows.len());
                        let before = self.filter.clone();
                        egui_glass::widgets::search_field(ui, &mut self.filter, &hint, ui.available_width());
                        if before != self.filter {
                            self.matches.clear();
                            if !self.filter.is_empty() {
                                let needle = self.filter.to_lowercase();
                                self.matches.extend(
                                    rows.iter()
                                        .enumerate()
                                        .filter_map(|(i, row)| row.label.to_lowercase().contains(&needle).then_some(i)),
                                );
                            }
                        }
                        let filtered = !self.filter.is_empty();
                        let count = if filtered { self.matches.len() } else { rows.len() };
                        let index = |i: usize| if filtered { self.matches[i] } else { i };
                        selected = self
                            .fields
                            .as_ref()
                            .map(|(i, _)| *i)
                            .filter(|i| !filtered || self.matches.binary_search(i).is_ok())
                            .or_else(|| (count > 0).then(|| index(0)));
                        ScrollArea::vertical()
                            .auto_shrink(false)
                            .id_salt(("shared", self.current, self.peer))
                            .show_rows(ui, 22.0, count, |ui, range| {
                                for i in range.map(index) {
                                    let label = &rows[i].label;
                                    let item = egui::Button::selectable(selected == Some(i), label).truncate();
                                    if ui.add_sized([ui.available_width(), 22.0], item).on_hover_text(label).clicked() {
                                        selected = Some(i);
                                    }
                                }
                            });
                    },
                );
                ui.separator();
                ui.vertical(|ui| {
                    let Some(index) = selected else { return };
                    let row = &rows[index];
                    if self.fields.as_ref().is_none_or(|(i, _)| *i != index) {
                        let pair = self.pair.clone();
                        let records = row.records;
                        self.fields = Some((index, task(ctx, move |_| detail::compare(&pair, records))));
                    }
                    ui.strong(&row.label);
                    ui.columns(2, |cols| {
                        for (side, col) in cols.iter_mut().enumerate() {
                            let heading = if side == 0 { k::plugins::EARLIER } else { k::plugins::LATER };
                            col.label(format!("{} · {}", t(heading), self.pair[side].name));
                            if self.pair[side].header != 16 {
                                col.monospace(format!("FormID {:08X}", row.records[side].id));
                            }
                        }
                    });
                    ui.separator();
                    if let Some((_, slot)) = &self.fields
                        && let Some(fields) = ready(ui, slot)
                    {
                        let p = Palette::get(ui.ctx());
                        if !fields.iter().any(|f| f.changed) {
                            ui.label(t(k::plugins::SAME_FIELDS));
                        }
                        ScrollArea::both()
                            .auto_shrink(false)
                            .id_salt(("fields", self.current, self.peer, index, self.changes))
                            .show(ui, |ui| {
                                for field in fields.iter().filter(|f| !self.changes || f.changed) {
                                    let color = if field.changed { p.warn } else { p.text3 };
                                    ui.colored_label(color, &field.label);
                                    ui.columns(2, |cols| {
                                        for (col, value) in cols.iter_mut().zip(&field.values) {
                                            col.add(
                                                egui::Label::new(egui::RichText::new(value).monospace())
                                                    .wrap()
                                                    .selectable(true),
                                            );
                                        }
                                    });
                                    ui.separator();
                                }
                            });
                    }
                });
            });
        });
        open
    }
}

fn load(ctx: &Context, session: &Session, a: usize, b: usize) -> ([Source; 2], Task<Overlap>) {
    let list = session.plugins().plugins();
    let header = session.instance.game.plugins.as_ref().map_or(24, |r| usize::from(r.record_len));
    let pair = [a.min(b), a.max(b)].map(|i| Source {
        path: list[i].path.clone(),
        name: list[i].name.clone(),
        masters: list[i].header.masters.clone(),
        header,
    });
    let mut scaled = Vec::new();
    if session.instance.game.id == "starfield" {
        for p in list {
            if pair.iter().any(|s| {
                s.name.eq_ignore_ascii_case(&p.name) || s.masters.iter().any(|m| m.eq_ignore_ascii_case(&p.name))
            }) {
                scaled.push((p.name.to_lowercase(), p.path.clone()));
            }
        }
    }
    let sources = pair.clone();
    let rows = task(ctx, move |weak| {
        let mut scales = FxHashMap::default();
        for (name, path) in scaled {
            let mut plugin = esplugin::Plugin::new(esplugin::GameId::Starfield, &path);
            plugin.parse_file(esplugin::ParseOptions::header_only()).map_err(std::io::Error::other)?;
            if plugin.is_light_plugin() {
                scales.insert(name, 0xfff);
            } else if plugin.is_medium_plugin() {
                scales.insert(name, 0xffff);
            }
        }
        detail::overlaps(&sources, &scales, || weak.strong_count() == 0)
    });
    (pair, rows)
}
