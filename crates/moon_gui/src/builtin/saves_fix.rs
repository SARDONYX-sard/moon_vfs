//! MO2's "Fix enabled mods…" of a save: the plugins the save needs that are not enabled,
//! each with the mods that provide it; OK enables the chosen mods and the plugins.
//!
//! ```text
//!  Missing plugin          Mod
//!  ────────────────────────────────────────
//!  Precision.esp           [Precision      ▾]
//!  Fancy.esp               [Fancy Weather  ▾]
//!  Gone.esp                (no mod has it)
//!                                [OK] [Cancel]
//! ```

use crate::plugin_api::Request;
use egui::{ComboBox, RichText, Ui};
use egui_glass::{Button, Palette};
use moon_core::{ModId, ModKind, Session};
use moon_i18n::{k, t};

/// One plugin the save needs: the mods that have it at their top level (`None`: a game data
/// file, only to enable), and the chosen one.
#[derive(Debug)]
struct Missing {
    plugin: String,
    mods: Vec<ModId>,
    chosen: usize,
    in_data: bool,
}

#[derive(Debug)]
pub(super) struct FixMods {
    save: String,
    rows: Vec<Missing>,
}

impl FixMods {
    /// `needed`: the plugins of the save, in its order.
    pub(super) fn new<'a>(session: &Session, save: String, needed: impl Iterator<Item = &'a str>) -> Self {
        let list = session.plugins().plugins();
        let enabled = |name: &str| list.iter().any(|p| p.enabled && p.name.eq_ignore_ascii_case(name));
        let in_data = |name: &str| list.iter().any(|p| p.origin.is_none() && p.name.eq_ignore_ascii_case(name));
        let rows = needed
            .filter(|name| !enabled(name))
            .map(|name| {
                let mut mods: Vec<ModId> = session
                    .mods()
                    .entries()
                    .iter()
                    .filter(|e| e.kind == ModKind::Regular)
                    .filter(|e| {
                        session.files(e.id).is_some_and(|files| {
                            files.iter().any(|f| !f.rel.contains(['/', '\\']) && f.rel.eq_ignore_ascii_case(name))
                        })
                    })
                    .map(|e| e.id)
                    .collect();
                // An enabled provider first: choosing it changes the fewest mods.
                mods.sort_by_key(|&id| !session.mods().get(id).is_some_and(|e| e.enabled));
                Missing { plugin: name.to_owned(), mods, chosen: 0, in_data: in_data(name) }
            })
            .collect();
        Self { save, rows }
    }

    /// The dialog; `false` once closed. OK queues the requests.
    pub(super) fn show(&mut self, ctx: &egui::Context, session: &Session, requests: &mut Vec<Request>) -> bool {
        let mut open = true;
        let mut done = false;
        egui_glass::GlassWindow::new("fix_save_mods", t(k::saves::FIX_MODS_TITLE)).size(520.0, 0.0).scroll().show(
            ctx,
            &mut open,
            |ui| done = self.body(ui, session, requests),
        );
        open && !done
    }

    fn body(&mut self, ui: &mut Ui, session: &Session, requests: &mut Vec<Request>) -> bool {
        let p = Palette::get(ui.ctx());
        ui.label(RichText::new(&self.save).color(p.text2));
        if self.rows.is_empty() {
            ui.label(t(k::saves::MISSING_NONE));
        }
        let name = |id: ModId| session.mods().get(id).map_or("?", |e| e.name.as_str());
        egui::Grid::new("fix_save_grid").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
            ui.label(RichText::new(t(k::saves::FIX_PLUGIN)).color(p.text3));
            ui.label(RichText::new(t(k::saves::FIX_MOD)).color(p.text3));
            ui.end_row();
            for (i, row) in self.rows.iter_mut().enumerate() {
                ui.label(&row.plugin);
                match row.mods.len() {
                    0 if row.in_data => ui.label(RichText::new(t(k::saves::FIX_IN_DATA)).color(p.text2)),
                    0 => ui.label(RichText::new(t(k::saves::FIX_NO_MOD)).color(p.danger)),
                    _ => {
                        ComboBox::from_id_salt(("fix_mod", i))
                            .width(240.0)
                            .selected_text(name(row.mods[row.chosen]))
                            .show_ui(
                                ui,
                                egui_glass::frost::menu_contents(|ui| {
                                    for (at, &id) in row.mods.iter().enumerate() {
                                        ui.selectable_value(&mut row.chosen, at, name(id));
                                    }
                                }),
                            )
                            .response
                    }
                };
                ui.end_row();
            }
        });
        ui.add_space(8.0);
        let mut done = false;
        ui.horizontal(|ui| {
            if ui.add(Button::new(t(k::common::OK)).primary()).clicked() {
                self.apply(requests);
                done = true;
            }
            done |= ui.add(Button::new(t(k::common::CANCEL))).clicked();
        });
        done
    }

    /// Enable the chosen mods first: their plugins join the load order only then.
    fn apply(&self, requests: &mut Vec<Request>) {
        let mods: Vec<ModId> = self.rows.iter().filter_map(|r| r.mods.get(r.chosen).copied()).collect();
        let plugins: Vec<String> =
            self.rows.iter().filter(|r| r.in_data || !r.mods.is_empty()).map(|r| r.plugin.clone()).collect();
        if !mods.is_empty() {
            requests.push(Request::EnableMods(mods));
        }
        if !plugins.is_empty() {
            requests.push(Request::SetPluginsEnabled(plugins, true));
        }
    }
}
