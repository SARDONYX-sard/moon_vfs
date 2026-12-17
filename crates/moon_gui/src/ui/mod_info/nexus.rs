//! Read-only Nexus details. Only an explicit click spends an API request.

use crate::jobs::{Done, Jobs};
use egui::Ui;
use egui_glass::{Button, Palette};
use moon_core::ModMeta;
use moon_i18n::{k, t};

type Details = Result<Box<moon_nexus::ModInfo>, String>;

#[derive(Debug, Default)]
pub(crate) struct Page {
    game: String,
    id: u64,
    loading: bool,
    details: Option<Details>,
}

impl Page {
    fn select(&mut self, game: &str, id: u64) {
        if self.game != game || self.id != id {
            *self = Self { game: game.to_owned(), id, ..Self::default() };
        }
    }

    pub(crate) fn complete(&mut self, game: &str, id: u64, result: Details) {
        if self.loading && self.game == game && self.id == id {
            self.loading = false;
            self.details = Some(result);
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        game: &str,
        meta: &ModMeta,
        client: Option<&moon_nexus::Client>,
        jobs: &Jobs,
    ) {
        let id = meta.nexus_id.unwrap_or_default();
        self.select(game, id);
        let palette = Palette::get(ui.ctx());
        egui::Grid::new("nexus_metadata").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            for (key, value) in [
                (k::common::VERSION, &meta.version),
                (k::mod_info::LAST_CHECKED_VERSION, &meta.newest_version),
                (k::mod_info::SOURCE_ARCHIVE, &meta.installation_file),
            ] {
                if !value.is_empty() {
                    ui.label(t(key));
                    ui.add(egui::Label::new(value).truncate()).on_hover_text(value);
                    ui.end_row();
                }
            }
        });
        ui.add_space(8.0);
        if game.is_empty() {
            ui.label(t(k::nexus::NO_GAME_DOMAIN));
            return;
        }
        if id == 0 {
            ui.label(t(k::mod_info::MISSING_NEXUS_ID));
            return;
        }
        ui.horizontal(|ui| {
            let url = format!("https://www.nexusmods.com/{game}/mods/{id}");
            if ui.link(format!("{} (#{id})", t(k::mods::VISIT_ON_NEXUS))).on_hover_text(&url).clicked() {
                let _ = open::that_detached(url);
            }
            if self.loading {
                ui.spinner();
            } else if let Some(client) = client
                && ui.add(Button::new(t(k::mod_info::LOAD_NEXUS))).clicked()
            {
                let client = client.clone();
                let game = game.to_owned();
                self.loading = jobs.spawn_quiet("nexus_page", move || {
                    let result = client.mod_info(&game, id).map(Box::new).map_err(|e| e.to_string());
                    Done::NexusPage { game, id, result }
                });
                if !self.loading {
                    self.details = Some(Err(t(k::mod_info::NEXUS_START_FAILED).to_owned()));
                }
            }
        });
        if client.is_none() {
            ui.label(t(k::mod_info::NEXUS_LOGIN_HINT));
        }
        match &self.details {
            Some(Ok(page)) => {
                ui.separator();
                egui::ScrollArea::vertical().max_height((ui.available_height() - 60.0).max(80.0)).show(ui, |ui| {
                    ui.strong(&page.name);
                    ui.label(format!("{} {}", t(k::plugins::TIP_AUTHOR), page.author));
                    ui.label(format!("{}  {}", t(k::mods::COL_LATEST_VERSION), page.version));
                    ui.add_space(6.0);
                    ui.label(&page.summary);
                });
            }
            Some(Err(message)) => {
                ui.colored_label(palette.warn, message);
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_game_or_id_discards_old_details_and_late_responses() {
        let mut page = Page::default();
        page.select("skyrim", 42);
        page.loading = true;
        page.complete("skyrim", 42, Ok(Box::default()));
        assert!(matches!(page.details, Some(Ok(_))));
        page.select("skyrim", 43);
        assert!(page.details.is_none());
        page.select("skyrimse", 43);
        page.loading = true;
        page.complete("skyrim", 43, Err("old game".into()));
        page.complete("skyrimse", 42, Err("other mod".into()));
        assert!(page.loading && page.details.is_none());
        page.complete("skyrimse", 43, Err("offline".into()));
        assert!(!page.loading && page.details.is_some());
    }
}
