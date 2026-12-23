//! The Saves tab (MO2's saves tab): the game's save files, newest first, with the character,
//! level and location read from the save header (Skyrim, Fallout 4) and the screenshot on
//! hover.
//!
//! The list is read when the tab opens, the instance changes or Refresh is pressed; only
//! the header's first bytes are read synchronously. Plugin checks run on a worker.

mod diagnostics;
pub(crate) mod transfer;

use diagnostics::{Checks, Status};

use std::{
    path::{Path, PathBuf},
    time::SystemTime,
};

use egui::{RichText, ScrollArea, Sense, TextureHandle, Ui, vec2};
use egui_glass::{Button, MenuItem, Palette, widgets::SortBy};
use jiff::{Timestamp, tz::TimeZone};
use moon_i18n::{Key, k, t};

use super::list::{self, Cells, Col, Header, Width};
use crate::plugin_api::{Panel, PanelCtx, Request};

const ROW: f32 = 22.0;
/// Header columns.
const CHARACTER: usize = 0;
const LOCATION: usize = 1;
const LEVEL: usize = 2;
const DATE: usize = 3;
const FILE: usize = 4;
const STATUS: usize = 5;

pub(super) fn local_date(seconds: u64, zone: TimeZone) -> String {
    let Some(at) = i64::try_from(seconds).ok().and_then(|s| Timestamp::from_second(s).ok()) else {
        return "—".to_owned();
    };
    at.to_zoned_datetime(zone).strftime("%Y-%m-%d %H:%M:%S").to_string()
}

#[derive(Debug)]
struct Save {
    path: PathBuf,
    /// File name without the extension.
    name: String,
    /// Seconds since the Unix epoch of the last write.
    modified: u64,
    /// `None` for games whose saves are not understood: the file name is shown.
    header: Option<bethesda_save::SaveHeader>,
}

#[derive(Default)]
pub(super) struct SavesPanel {
    picked: list::FileSelection,
    /// The folder the list was read from.
    dir: Option<PathBuf>,
    profile_generation: Option<u64>,
    local: bool,
    save_ext: String,
    save_glob: String,
    plugin_support: bool,
    depth: usize,
    saves: Vec<Save>,
    checks: Option<Checks>,
    filter: String,
    /// The screenshot and plugins of the last hovered save.
    detail: Option<(PathBuf, Detail)>,
    /// The open "Fix enabled mods" dialog.
    fix: Option<super::saves_fix::FixMods>,
}

/// What the tooltip shows beyond the row, read when a save is hovered (the whole file).
#[derive(Default)]
struct Detail {
    shot: Option<TextureHandle>,
    plugins: Option<bethesda_save::SavePlugins>,
    /// A co-save of the script extender (`.skse`, `.f4se`) is next to the save.
    script_extender: bool,
}

impl std::fmt::Debug for SavesPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SavesPanel").field("dir", &self.dir).field("saves", &self.saves.len()).finish_non_exhaustive()
    }
}

/// How deep below the saves folder saves are looked for: only in the folder a game names
/// (as MO2 does; a `Backup` folder beside the saves is not more saves), a few levels in the
/// Steam Cloud folder used when it names none (`remote/win64_save`, game by game).
fn depth(game: &moon_core::GameDef) -> usize {
    if game.saves_dir.trim().is_empty() { 3 } else { 0 }
}

/// Match file names before opening any save headers.
fn read_saves(dir: &Path, game: &moon_core::GameDef) -> Result<Vec<Save>, moon_glob::PatternError> {
    let pattern = (!game.save_glob.is_empty()).then(|| moon_glob::Pattern::new(&game.save_glob)).transpose()?;
    let ext = &game.save_ext;
    let mut saves: Vec<Save> = files_below(dir, depth(game))
        .into_iter()
        .filter(|path| match &pattern {
            Some(glob) => path.file_name().and_then(|name| name.to_str()).is_some_and(|name| glob.matches(name)),
            None => ext.is_empty() || path.extension().is_some_and(|x| x.eq_ignore_ascii_case(ext)),
        })
        .map(|path| {
            let modified = std::fs::metadata(&path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let header = bethesda_save::read_file(&path, false).ok();
            Save { path, name, modified, header }
        })
        .collect();
    saves.sort_by_key(|s| std::cmp::Reverse(s.modified));
    Ok(saves)
}

/// Files in `dir` and in its subfolders down to `depth` levels.
fn files_below(dir: &Path, depth: usize) -> Vec<std::path::PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files = Vec::new();
    for entry in entries.filter_map(|e| e.ok()) {
        match entry.file_type() {
            Ok(t) if t.is_file() => files.push(entry.path()),
            Ok(t) if t.is_dir() && depth > 0 => files.extend(files_below(&entry.path(), depth.saturating_sub(1))),
            _ => {}
        }
    }
    files
}

impl SavesPanel {
    fn detail(&mut self, ui: &Ui, path: &Path) -> &Detail {
        if self.detail.as_ref().is_some_and(|(p, _)| p != path) {
            self.detail = None;
        }
        let (_, detail) = self.detail.get_or_insert_with(|| {
            let header = bethesda_save::read_file(path, true).ok();
            let shot = header.as_ref().and_then(|h| h.screenshot.as_ref()).map(|s| {
                let size = [s.width as usize, s.height as usize];
                let image = egui::ColorImage::from_rgba_unmultiplied(size, &s.rgba);
                ui.ctx().load_texture("save_shot", image, egui::TextureOptions::LINEAR)
            });
            let script_extender = ["skse", "f4se"].iter().any(|ext| path.with_extension(ext).is_file());
            (path.to_path_buf(), Detail { shot, plugins: header.and_then(|h| h.plugins), script_extender })
        });
        detail
    }

    fn row(&mut self, ui: &mut Ui, at: usize, shown: &[usize], ctx: &mut PanelCtx<'_>, head: &Header, p: &Palette) {
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
        self.picked.row(ui, &response, at, shown.iter().copied(), p);
        let save = &self.saves[at];
        let mut cells = Cells::new();
        match &save.header {
            Some(h) => {
                cells.body(ui, head.cell(CHARACTER, rect), &h.player, p.text);
                cells.small(ui, head.cell(LOCATION, rect), &h.location, p.text2, false);
                cells.small(ui, head.cell(LEVEL, rect), &h.level.to_string(), p.text2, true);
            }
            None => cells.body(ui, head.cell(CHARACTER, rect), &save.name, p.text),
        }
        let modified = local_date(save.modified, TimeZone::system());
        cells.small(ui, head.cell(DATE, rect), &modified, p.text3, false);
        cells.small(ui, head.cell(FILE, rect), &save.name, p.text3, false);
        if let Some(checks) = &self.checks
            && let Some(cell) = head.cell(STATUS, rect)
        {
            let (text, color) = match checks.status(at) {
                Status::Missing => (t(k::saves::WARNING), p.danger),
                Status::Ok => (t(k::common::OK), p.ok),
                Status::Pending => {
                    let placeholder = egui::Rect::from_center_size(cell.center(), vec2(32.0, 8.0)).intersect(cell);
                    ui.painter().rect_filled(placeholder, 4.0, p.text3.gamma_multiply(0.35));
                    ("", p.text3)
                }
                Status::Unknown => ("—", p.text3),
            };
            cells.small(ui, Some(cell), text, color, false);
        }
        let path = save.path.clone();
        if crate::ui::explorer_click(&response) {
            ctx.requests
                .push(Request::RevealMany(self.picked.targets(at).map(|i| self.saves[i].path.clone()).collect()));
        }
        // Cloned only for the hovered row: the tooltip reads the panel while showing it.
        let header = if response.hovered() { save.header.clone() } else { None };
        let response = match header {
            Some(header) => {
                let detail = self.detail(ui, &path);
                cells.tooltip(response, true, |ui| tooltip(ui, &header, modified, detail, ctx.session, p))
            }
            None => cells.tooltip(response, false, |_| {}),
        };
        response.context_menu(egui_glass::frost::menu_contents(|ui| {
            // Reads the whole save for its plugin list, only when picked.
            if self.picked.targets(at).count() == 1 && ui.add(MenuItem::new(t(k::saves::FIX_MODS))).clicked() {
                if let Ok(Some(plugins)) = bethesda_save::read_file(&path, true).map(|h| h.plugins) {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    self.fix = Some(super::saves_fix::FixMods::new(ctx.session, name, plugins.all()));
                }
                ui.close();
            }
            let paths = self.picked.targets(at).map(|i| self.saves[i].path.clone()).collect();
            if list::file_menu(ui, ctx, paths, true) {
                self.dir = None;
            }
        }));
    }
}

impl Panel for SavesPanel {
    fn id(&self) -> &'static str {
        "saves"
    }

    fn title(&self) -> &str {
        t(k::saves::TITLE)
    }

    fn applies(&self, session: &moon_core::Session) -> bool {
        session.instance.has_saves()
    }

    fn ui(&mut self, ui: &mut Ui, ctx: &mut PanelCtx<'_>) {
        let p = Palette::get(ui.ctx());
        if let Some(fix) = &mut self.fix
            && !fix.show(ui.ctx(), ctx.session, ctx.requests)
        {
            self.fix = None;
        }
        if self.profile_generation != Some(ctx.generation) {
            self.profile_generation = Some(ctx.generation);
            self.local = ctx.session.instance.profile_settings(&ctx.session.profile.name).is_ok_and(|s| s.local_saves);
        }
        let location =
            if self.local { Some(ctx.session.profile.dir.join("saves")) } else { ctx.session.instance.saves_dir() };
        let Some(dir) = location else {
            ui.label(RichText::new(t(k::saves::UNKNOWN_DIR)).color(p.text3));
            return;
        };
        let game = &ctx.session.instance.game;
        let mut refresh =
            ui.ctx().data_mut(|data| data.remove_temp::<bool>(transfer::refresh_id()).unwrap_or_default())
                || self.dir.as_ref() != Some(&dir)
                || self.save_ext != game.save_ext
                || self.save_glob != game.save_glob
                || self.plugin_support != game.plugins.is_some()
                || self.depth != depth(game);
        ui.horizontal(|ui| {
            let icon = crate::ui::icons::Icon::Refresh.image();
            refresh |= ui.add(Button::new(t(k::saves::REFRESH)).icon(icon, vec2(14.0, 14.0)).small()).clicked();
            if ui.add(Button::new(t(k::tree::OPEN_FOLDER)).small().ghost()).clicked() {
                ctx.requests.push(Request::OpenPath(dir.clone()));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(moon_i18n::tf(k::saves::COUNT, &[("n", &self.saves.len().to_string())])).small(),
                );
            });
        });
        if refresh {
            let Ok(saves) = read_saves(&dir, game) else {
                ui.colored_label(p.danger, t(k::game_form::INVALID_SAVE_GLOB));
                return;
            };
            self.picked = Default::default();
            self.saves = saves;
            self.plugin_support = game.plugins.is_some();
            self.checks = Checks::start(ui.ctx(), game, &self.saves);
            self.detail = None;
            self.save_ext.clone_from(&game.save_ext);
            self.save_glob.clone_from(&game.save_glob);
            self.depth = depth(game);
            self.dir = Some(dir.clone());
        }
        egui_glass::widgets::search_field(ui, &mut self.filter, t(k::saves::FILTER), ui.available_width());
        if self.saves.is_empty() {
            ui.label(
                RichText::new(moon_i18n::tf(k::saves::NONE, &[("dir", &dir.display().to_string())])).color(p.text3),
            );
            return;
        }
        if let Some(checks) = &mut self.checks {
            checks.update(ctx.session);
        }
        let needle = self.filter.trim().to_lowercase();
        let mut shown: Vec<usize> = (0..self.saves.len())
            .filter(|&i| {
                let s = &self.saves[i];
                needle.is_empty()
                    || s.name.to_lowercase().contains(&needle)
                    || s.header.as_ref().is_some_and(|h| {
                        h.player.to_lowercase().contains(&needle) || h.location.to_lowercase().contains(&needle)
                    })
            })
            .collect();
        let columns = [
            Col::new("character", t(k::saves::CHARACTER), Width::Fill),
            Col::new("location", t(k::saves::LOCATION), Width::Share(0.28)),
            Col::new("level", t(k::saves::LEVEL), Width::Fixed(32.0)),
            Col::new("date", t(k::saves::DATE), Width::Fixed(128.0)),
            Col::new("file", t(k::saves::FILE), Width::Share(0.2)),
            Col::new("status", t(k::saves::STATUS), Width::Fixed(64.0)),
        ];
        let columns = if self.checks.is_some() { &columns[..] } else { &columns[..STATUS] };
        let view = ctx.lists.entry("saves".to_owned()).or_default();
        if view.columns.0.is_empty() {
            // The file name is long and rarely needed: hidden until asked for.
            let ids: Vec<&str> = columns.iter().map(|c| c.id).collect();
            view.columns.set_hidden(&ids, "file", true);
        }
        let head = list::header(ui, columns, view, SortBy::new(DATE, true));
        let sort = head.sort;
        let saves = &self.saves;
        let player = |i: usize| {
            saves[i].header.as_ref().map_or_else(|| saves[i].name.to_lowercase(), |h| h.player.to_lowercase())
        };
        match sort.column {
            CHARACTER => shown.sort_by_cached_key(|&i| player(i)),
            LEVEL => shown.sort_by_key(|&i| saves[i].header.as_ref().map_or(0, |h| h.level)),
            LOCATION => shown.sort_by_cached_key(|&i| {
                saves[i].header.as_ref().map(|h| h.location.to_lowercase()).unwrap_or_default()
            }),
            FILE => shown.sort_by_cached_key(|&i| saves[i].name.to_lowercase()),
            STATUS => {
                if let Some(checks) = &self.checks {
                    shown.sort_by_key(|&i| checks.status(i));
                }
            }
            _ => shown.sort_by_key(|&i| saves[i].modified),
        }
        self.picked.retain(&shown);
        if sort.descending {
            shown.reverse();
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW, shown.len(), |ui, range| {
            self.picked.keys(ui, shown.iter().copied(), |i| self.saves[i].path.display().to_string());
            for &at in &shown[range] {
                self.row(ui, at, &shown, ctx, &head, &p);
            }
        });
    }
}

/// MO2's save tooltip: number, character, level, location, date, script extender data, the
/// plugins the save needs that the load order lacks, and the screenshot.
fn tooltip(
    ui: &mut Ui,
    header: &bethesda_save::SaveHeader,
    modified: String,
    detail: &Detail,
    session: &moon_core::Session,
    p: &Palette,
) {
    egui::Grid::new("save_tip").num_columns(2).spacing([12.0, 2.0]).show(ui, |ui| {
        let mut row = |key: Key, value: String| {
            ui.label(RichText::new(t(key)).color(p.text3));
            ui.label(value);
            ui.end_row();
        };
        row(k::saves::NUMBER, header.save_number.to_string());
        row(k::saves::CHARACTER, header.player.clone());
        row(k::saves::LEVEL, header.level.to_string());
        row(k::saves::LOCATION, header.location.clone());
        row(k::saves::DATE, modified);
        row(k::saves::SCRIPT_EXTENDER, t(if detail.script_extender { k::saves::YES } else { k::saves::NO }).to_owned());
    });
    if let Some(plugins) = &detail.plugins {
        let active: rustc_hash::FxHashSet<String> =
            session.plugins().plugins().iter().filter(|p| p.enabled).map(|p| p.name.to_lowercase()).collect();
        let missing: Vec<&str> = plugins.all().filter(|n| !active.contains(&n.to_lowercase())).collect();
        ui.add_space(4.0);
        ui.label(RichText::new(t(k::saves::MISSING)).color(p.text3));
        if missing.is_empty() {
            ui.label(t(k::saves::MISSING_NONE));
        }
        for name in missing.iter().take(20) {
            ui.label(RichText::new(*name).color(p.danger));
        }
        if missing.len() > 20 {
            ui.label(RichText::new(format!("… +{}", missing.len().saturating_sub(20))).color(p.danger));
        }
    }
    if let Some(texture) = &detail.shot {
        ui.add_space(4.0);
        let size = texture.resolution_vec2();
        let scale = (320.0 / size.x).min(1.0);
        ui.image((texture.id(), size * scale));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_date_crosses_midnight() {
        assert_eq!(local_date(16 * 3600, TimeZone::fixed(jiff::tz::offset(9))), "1970-01-02 01:00:00");
    }

    #[test]
    fn a_named_folder_is_read_alone() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("Backup")).unwrap();
        for f in ["a.sav", "Backup/b.sav", "c.txt"] {
            std::fs::write(dir.path().join(f), "").unwrap();
        }
        let cloud = moon_core::GameDef { save_ext: "sav".into(), ..Default::default() };
        let named = moon_core::GameDef { saves_dir: "%GAME_PATH%/Saves".into(), ..cloud.clone() };
        let names = |game: &moon_core::GameDef| -> Vec<String> {
            let mut n: Vec<String> = read_saves(dir.path(), game).unwrap().into_iter().map(|s| s.name).collect();
            n.sort();
            n
        };
        assert_eq!(names(&named), ["a"]);
        assert_eq!(names(&cloud), ["a", "b"], "the Steam Cloud folder is searched below");
    }

    #[test]
    fn glob_matches_the_whole_file_name_including_extension() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["001A_slot.BIN", "002Slot.bin", "001Slot.bin.bak", "001Slot.sav"] {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        let mut game =
            moon_core::GameDef { save_ext: "sav".into(), save_glob: "001*Slot.bin".into(), ..Default::default() };
        let saves = read_saves(dir.path(), &game).unwrap();
        assert_eq!(saves.len(), 1);
        assert_eq!(saves[0].name, "001A_slot");
        game.save_glob = "00[1-3]??Slot.bin".into();
        assert_eq!(read_saves(dir.path(), &game).unwrap().len(), 1);
        game.save_glob = "[".into();
        assert!(read_saves(dir.path(), &game).is_err());
    }
}
