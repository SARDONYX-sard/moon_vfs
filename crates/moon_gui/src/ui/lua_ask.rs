//! The dialogs a Lua plugin opens (`ctx.ui.ask`, `confirm`, `choose`), one at a time: the
//! plugin waits on the plugin thread until the dialog is answered or closed.
//!
//! ```text
//!  Rename pak mods                      (plugin: pak_tools)
//!  Prefix  [zz_          ]
//!  (x) Only show what changes
//!                                  [OK] [Cancel]
//! ```

use egui::{RichText, Ui};
use egui_glass::{Button, Palette};
use moon_i18n::{k, t, tf};
use moon_lua::{Answer, Ask, AskKind, Values};

use crate::app::{App, lua::ModActionState};

/// A dialog waiting for the user, with what they have typed so far.
#[derive(Debug)]
pub(crate) struct Pending {
    ask: Box<Ask>,
    values: Values,
    search: String,
    selected: Option<usize>,
}

impl Pending {
    pub(crate) fn new(ask: Box<Ask>) -> Self {
        Self { ask, values: Values::new(), search: String::new(), selected: None }
    }
}

impl App {
    pub(super) fn lua_mod_action_window(&mut self) {
        let Some(lua) = &mut self.lua else { return };
        let Some(action) = &lua.mod_action else { return };
        if !lua.asks.is_empty() {
            return;
        }
        let mut open = true;
        egui_glass::GlassWindow::new("lua_mod_action", &action.title).size(420.0, 0.0).show(
            &self.ctx,
            &mut open,
            |ui| match &action.state {
                ModActionState::Failed(error) => ui.label(error),
                ModActionState::Preparing | ModActionState::Applying => ui.spinner(),
            },
        );
        if !open && matches!(action.state, ModActionState::Failed(_)) {
            lua.mod_action = None;
        }
    }

    pub(super) fn lua_ask_window(&mut self) {
        let Some(pending) = self.lua.as_mut().and_then(|l| l.asks.front_mut()) else { return };
        let mut open = true;
        let title = if pending.ask.title.is_empty() { pending.ask.plugin.clone() } else { pending.ask.title.clone() };
        let answer = egui_glass::GlassWindow::new("lua_ask", title)
            .size(420.0, 0.0)
            .show(&self.ctx, &mut open, |ui| pending.ui(ui))
            .flatten();
        if answer.is_some() || !open {
            let Some(pending) = self.lua.as_mut().and_then(|l| l.asks.pop_front()) else { return };
            pending.ask.answer(answer.flatten());
        }
    }
}

impl Pending {
    /// `Some(answer)` once the user is done (`Some(None)`: cancelled).
    fn ui(&mut self, ui: &mut Ui) -> Option<Option<Answer>> {
        let p = Palette::get(ui.ctx());
        ui.label(RichText::new(tf(k::plugins::ASKED_BY, &[("plugin", &self.ask.plugin)])).small().color(p.text3));
        ui.add_space(4.0);
        let mut done = None;
        match &self.ask.kind {
            AskKind::Fields(fields) => {
                for field in fields {
                    super::lua_settings::field_ui(ui, field, &mut self.values);
                }
            }
            AskKind::Confirm(text) => {
                ui.label(text);
            }
            AskKind::Choose { text, choices, submit } => {
                if !text.is_empty() {
                    ui.label(text);
                }
                if submit.is_some() {
                    let width = ui.available_width();
                    if crate::ui::search::field(ui, &mut self.search, t(k::common::FILTER), width).changed() {
                        self.selected = None;
                    }
                    let filter = crate::ui::search::filter(ui.ctx(), &self.search);
                    egui::ScrollArea::vertical().max_height(250.0).show(ui, |ui| {
                        for (i, choice) in choices.iter().enumerate() {
                            if filter.matches(choice) && ui.selectable_label(self.selected == Some(i), choice).clicked()
                            {
                                self.selected = Some(i);
                            }
                        }
                    });
                } else {
                    for (i, choice) in choices.iter().enumerate() {
                        if ui.add(Button::new(choice.as_str())).clicked() {
                            done = Some(Some(Answer::Choice(i)));
                        }
                    }
                }
            }
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let ok = match &self.ask.kind {
                AskKind::Fields(_) => Some(Answer::Values(self.values.clone())),
                AskKind::Confirm(_) => Some(Answer::Yes),
                AskKind::Choose { .. } => None,
            };
            // Enter for a form (single-line fields); a confirmation waits for the click.
            let enter = matches!(self.ask.kind, AskKind::Fields(_)) && super::submitted(ui);
            if let Some(ok) = ok
                && (ui.add(Button::new(t(k::common::OK)).primary()).clicked() || enter)
            {
                done = Some(Some(ok));
            }
            if let AskKind::Choose { submit: Some(label), .. } = &self.ask.kind
                && ui.add_enabled(self.selected.is_some(), Button::new(label).primary()).clicked()
            {
                done = self.selected.map(|i| Some(Answer::Choice(i)));
            }
            if ui.add(Button::new(t(k::common::CANCEL))).clicked() {
                done = Some(None);
            }
        });
        done
    }
}
