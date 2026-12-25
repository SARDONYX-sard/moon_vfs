//! The Downloads tab: archives in the instance's downloads directory, installable with one
//! click (MO2's downloads tab, without the Nexus part).
//!
//! The directory is listed when the tab is first shown, after an install, and on Refresh,
//! never every frame.

mod menu;
mod transfers;

use std::path::{Path, PathBuf};

use crate::ui::Switch;
use crate::ui::stripes;
use egui::{RichText, ScrollArea, Sense, Ui, vec2};
use egui_glass::{Button, Palette, widgets::SortBy};
use moon_core::install::download_meta::{self, DownloadInfo};
use moon_i18n::{k, t, tf};

use super::list::{self, Cells, Col, Width};
use crate::plugin_api::{Panel, PanelCtx, Request};
use rustc_hash::FxHashSet;

const ROW: f32 = 24.0;

#[derive(Debug)]
struct Download {
    path: PathBuf,
    name: String,
    size: u64,
    /// Seconds since the Unix epoch of the last write (MO2's "File time").
    modified: u64,
    installed: bool,
    /// From the `.meta`: Nexus page, hidden.
    info: DownloadInfo,
}

#[derive(Debug, Default)]
pub(super) struct DownloadsPanel {
    /// What the list was read for: directory, session generation, finished downloads.
    key: Option<(PathBuf, u64, u64)>,
    list: Vec<Download>,
    filter: String,
    /// Hidden downloads are listed too (MO2's "Show hidden").
    show_hidden: bool,
}

/// Header columns.
const NAME: usize = 0;
const SIZE: usize = 1;
const TIME: usize = 2;
const STATUS: usize = 3;

impl DownloadsPanel {
    fn refresh(&mut self, dir: &Path, ctx: &PanelCtx<'_>) {
        let session = ctx.session;
        // Archives already installed: by the `installationFile` of each mod's meta.ini.
        let installed: FxHashSet<String> = session
            .mods()
            .entries()
            .iter()
            .filter_map(|e| session.meta(e.id))
            .map(|m| m.installation_file.to_lowercase())
            .filter(|f| !f.is_empty())
            .collect();
        self.list = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| moon_archive::is_archive(p))
            .map(|path| {
                let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                let meta = path.metadata().ok();
                Download {
                    size: meta.as_ref().map_or(0, std::fs::Metadata::len),
                    modified: meta
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0, |d| d.as_secs()),
                    installed: installed.contains(&name.to_lowercase()),
                    info: download_meta::info(&path),
                    name,
                    path,
                }
            })
            .collect();
        self.list.sort_by_cached_key(|d| d.name.to_lowercase());
        self.key = Some((dir.to_path_buf(), ctx.generation, ctx.downloads_finished));
    }
}

impl Panel for DownloadsPanel {
    fn id(&self) -> &'static str {
        "downloads"
    }

    fn title(&self) -> &str {
        t(k::downloads::TAB_DOWNLOADS)
    }

    fn ui(&mut self, ui: &mut Ui, ctx: &mut PanelCtx<'_>) {
        let p = Palette::get(ui.ctx());
        let dir = ctx.session.instance.downloads_dir();
        let mut refresh =
            self.key.as_ref().is_none_or(|(d, g, f)| *d != dir || *g != ctx.generation || *f != ctx.downloads_finished);
        ui.horizontal(|ui| {
            refresh |= ui
                .add(
                    Button::new(t(k::common::REFRESH))
                        .icon(crate::ui::icons::Icon::Refresh.image(), egui::vec2(14.0, 14.0))
                        .small(),
                )
                .clicked();
            if ui.add(Button::new(t(k::common::OPEN_FOLDER)).small().ghost()).clicked() {
                ctx.requests.push(Request::OpenPath(dir.clone()));
            }
            if ui.add(Button::new(t(k::downloads::INSTALL_FROM_FILE)).small()).clicked()
                && let Some(file) = rfd::FileDialog::new()
                    .add_filter(t(k::common::ARCHIVES), &["zip", "7z", "rar"])
                    .set_directory(&dir)
                    .pick_file()
            {
                ctx.requests.push(Request::Install(file));
            }
        });
        if refresh {
            self.refresh(&dir, ctx);
        }
        transfers::transfers(ui, &p, ctx);
        // The switch beside the filter: the button row above has no room left in a narrow pane.
        ui.horizontal(|ui| {
            let switch = ui.ctx().fonts_mut(|f| {
                f.layout_no_wrap(t(k::downloads::SHOW_HIDDEN).to_owned(), egui::FontId::default(), p.text).size().x
            }) + 56.0;
            let width = (ui.available_width() - switch).max(80.0);
            crate::ui::search::field(ui, &mut self.filter, t(k::common::FILTER), width);
            ui.add(Switch::new(&mut self.show_hidden, t(k::downloads::SHOW_HIDDEN)));
        });
        if self.list.is_empty() {
            ui.label(
                RichText::new(tf(k::downloads::NO_ARCHIVES_IN, &[("dir", &dir.display().to_string())])).color(p.text3),
            );
            return;
        }
        let filter = crate::ui::search::filter(ui.ctx(), &self.filter);
        let mut shown: Vec<&Download> = self
            .list
            .iter()
            .filter(|d| self.show_hidden || !d.info.hidden)
            .filter(|d| filter.matches(&d.name))
            .collect();
        let columns = [
            Col::new("name", t(k::common::COL_NAME), Width::Fill),
            Col::new("size", t(k::downloads::COL_SIZE), Width::Fixed(64.0)),
            Col::new("time", t(k::downloads::COL_FILE_TIME), Width::Fixed(128.0)),
            Col::new("status", t(k::downloads::COL_STATUS), Width::Fixed(78.0)),
        ];
        let view = ctx.lists.entry("downloads".to_owned()).or_default();
        let head = list::header(ui, &columns, view, SortBy::new(NAME, false));
        match head.sort.column {
            SIZE => shown.sort_by_key(|d| d.size),
            TIME => shown.sort_by_key(|d| d.modified),
            STATUS => shown.sort_by_key(|d| d.installed),
            _ => {} // read sorted by name
        }
        if head.sort.descending {
            shown.reverse();
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut reread = false;
        ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW, shown.len(), |ui, range| {
            stripes::paint(ui, &p, stripes::List::Downloads, range.clone(), ROW);
            list::copy_selection(ui, || {
                shown.iter().map(|d| d.path.display().to_string()).collect::<Vec<_>>().join("\n")
            });
            for d in &shown[range] {
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                if response.hovered() {
                    ui.painter().rect_filled(rect, 4.0, p.fill2);
                }
                let color = if d.installed || d.info.hidden { p.text3 } else { p.text };
                let mut cells = Cells::new();
                cells.body(ui, head.cell(NAME, rect), &d.name, color);
                let size = format!("{:.1} MB", d.size as f64 / 1_048_576.0);
                cells.small(ui, head.cell(SIZE, rect), &size, p.text3, true);
                cells.small(ui, head.cell(TIME, rect), &moon_core::utc_label(d.modified), p.text3, false);
                let label = if d.installed { t(k::downloads::REINSTALL) } else { t(k::common::INSTALL) };
                if let Some(cell) = head.cell(STATUS, rect) {
                    let button =
                        if d.installed { Button::new(label).small().ghost() } else { Button::new(label).small() };
                    if ui.put(cell.shrink2(vec2(0.0, 2.0)), button).clicked() {
                        ctx.requests.push(Request::Install(d.path.clone()));
                    }
                }
                if crate::ui::explorer_click(&response) {
                    ctx.requests.push(Request::Reveal(d.path.clone()));
                } else if response.double_clicked() {
                    ctx.requests.push(Request::Install(d.path.clone()));
                }
                let response = cells.tooltip(response, false, |_| {});
                response
                    .context_menu(egui_glass::frost::menu_contents(|ui| reread |= menu::menu(ui, ctx, d, &self.list)));
            }
        });
        if reread {
            self.key = None; // the trashed archive goes from the list next frame
        }
    }
}
