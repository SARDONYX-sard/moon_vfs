//! The conflicts tab of the mod information window: winning, losing and unique files, and the
//! files hidden with `.mohidden`, each with MO2's per-path menu (open, reveal, hide, unhide).

use std::path::{Path, PathBuf};

use egui::{Align2, FontId, RichText, ScrollArea, Sense, Ui, vec2};
use egui_glass::{MenuItem, Palette, widgets};
use moon_core::{ModId, Session};
use moon_i18n::{Key, k, t, tf};

use super::{ModInfo, dir_of, name_of};
use crate::app::Manage;

const ROW: f32 = 20.0;

/// What a click in the conflicts list asks for.
pub(super) enum Clicked {
    Manage(Manage),
    Preview(PathBuf),
    /// Move the window (and the grid's selection) to another mod.
    Select(ModId),
}

/// One line of the list: the sections share one scroll area, so the window keeps its size
/// and scrolling never jumps between nested areas.
enum Line<'a> {
    Header { section: usize, count: usize },
    Path { section: usize, path: &'a str, others: String, other: Option<Option<ModId>> },
}

const SECTIONS: [Key; 4] = [
    k::mod_info::WINNING_CONFLICTS,
    k::mod_info::LOSING_CONFLICTS,
    k::mod_info::NO_CONFLICT,
    k::mod_info::HIDDEN_FILES,
];
const HIDDEN: usize = 3;

pub(super) fn conflicts_tab(ui: &mut Ui, session: &Session, info: &mut ModInfo, p: &Palette) -> Vec<Clicked> {
    let mut clicked = Vec::new();
    let hidden_only = info.tab == 1;
    if !hidden_only && session.layer_of(info.id).is_none() {
        ui.label(RichText::new(t(k::mod_info::NOT_ACTIVE_ENABLE_THE_MOD_TO_SEE_ITS_CONFLICTS)).color(p.text3));
    }
    widgets::search_field(ui, &mut info.filter, t(k::mod_info::FILTER_PATHS), ui.available_width());
    ui.add_space(4.0);
    let needle = info.filter.trim().to_lowercase();
    let keep = |path: &str| needle.is_empty() || path.to_lowercase().contains(&needle);
    // Built per frame from the filtered lists; the joined names only for unfolded sections.
    let mut lines = Vec::new();
    if !hidden_only {
        let c = &info.conflicts;
        let winning: Vec<_> = c.winning.iter().filter(|(path, _)| keep(path)).collect();
        lines.push(Line::Header { section: 0, count: winning.len() });
        if info.open[0] {
            lines.extend(winning.iter().map(|(path, losers)| {
                let names: Vec<&str> = losers.iter().map(|l| name_of(session, *l)).collect();
                Line::Path { section: 0, path, others: names.join(", "), other: None }
            }));
        }
        let losing: Vec<_> = c.losing.iter().filter(|(path, _)| keep(path)).collect();
        lines.push(Line::Header { section: 1, count: losing.len() });
        if info.open[1] {
            lines.extend(losing.iter().map(|(path, winner)| Line::Path {
                section: 1,
                path,
                others: name_of(session, *winner).to_owned(),
                other: Some(*winner),
            }));
        }
        let unique: Vec<_> = c.unique.iter().filter(|path| keep(path)).collect();
        lines.push(Line::Header { section: 2, count: unique.len() });
        if info.open[2] {
            lines.extend(unique.iter().map(|path| Line::Path { section: 2, path, others: String::new(), other: None }));
        }
    }
    // Hidden files are read from the scan, so they show for an inactive mod too.
    let hidden: Vec<&str> = session
        .files(info.id)
        .map(|f| f.hidden().iter().map(|h| &**h).filter(|h| keep(h)).collect())
        .unwrap_or_default();
    if hidden_only || !hidden.is_empty() {
        lines.push(Line::Header { section: HIDDEN, count: hidden.len() });
        if info.open[HIDDEN] {
            lines.extend(hidden.iter().map(|path| Line::Path {
                section: HIDDEN,
                path,
                others: String::new(),
                other: None,
            }));
        }
    }

    let own = dir_of(session, Some(info.id));
    ui.spacing_mut().item_spacing.y = 0.0;
    // Leaves room for the previous / next row below.
    let height = (ui.available_height() - 48.0).max(120.0);
    ScrollArea::vertical().id_salt(("mod_info_conflicts", info.tab)).auto_shrink(false).max_height(height).show_rows(
        ui,
        ROW,
        lines.len(),
        |ui, range| {
            for line in &lines[range] {
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                if response.hovered() {
                    ui.painter().rect_filled(rect, 4.0, p.fill2);
                }
                let left = rect.left_center() + vec2(6.0, 0.0);
                match line {
                    Line::Header { section, count } => {
                        let arrow = if info.open[*section] { "⏷" } else { "⏵" };
                        let text = format!("{arrow}  {} ({count})", t(SECTIONS[*section]));
                        ui.painter().text(left, Align2::LEFT_CENTER, text, FontId::proportional(13.0), p.text);
                        if response.clicked() {
                            info.open[*section] ^= true;
                        }
                    }
                    Line::Path { section, path, others, other } => {
                        let right = ui.painter().text(
                            rect.right_center() - vec2(6.0, 0.0),
                            Align2::RIGHT_CENTER,
                            others,
                            FontId::proportional(11.5),
                            p.text3,
                        );
                        let clip = rect.with_max_x(right.left() - 8.0);
                        let color = if *section == HIDDEN { p.text3 } else { p.text };
                        ui.painter().with_clip_rect(clip).text(
                            left + vec2(16.0, 0.0),
                            Align2::LEFT_CENTER,
                            *path,
                            FontId::proportional(12.5),
                            color,
                        );
                        let mine = moon_overlay::path::join(&own, path);
                        let theirs = other.map(|o| (o, moon_overlay::path::join(&dir_of(session, o), path)));
                        let target = Target { id: info.id, rel: path, hidden: *section == HIDDEN };
                        path_menu(&response, &mine, theirs.as_ref(), &target, session, &mut clicked);
                        if crate::ui::explorer_click(&response) {
                            clicked.push(Clicked::Manage(Manage::Reveal(mine)));
                        } else if response.double_clicked() {
                            clicked.push(Clicked::Manage(Manage::OpenPath(mine)));
                        }
                    }
                }
            }
        },
    );
    clicked
}

/// The mod file a menu acts on.
struct Target<'a> {
    id: ModId,
    rel: &'a str,
    /// Listed among the hidden files: unhide instead of hide.
    hidden: bool,
}

/// The context menu of a path: open or reveal this mod's file, hide or unhide it, and for a
/// losing file the winning one, as MO2's conflict lists do.
fn path_menu(
    response: &egui::Response,
    mine: &Path,
    theirs: Option<&(Option<ModId>, PathBuf)>,
    target: &Target<'_>,
    session: &Session,
    clicked: &mut Vec<Clicked>,
) {
    response.context_menu(egui_glass::frost::menu_contents(|ui| {
        let mut item = |ui: &mut Ui, label: &str, then: Clicked| {
            if ui.add(MenuItem::new(label)).clicked() {
                clicked.push(then);
                ui.close();
            }
        };
        if crate::ui::preview::supported(mine) {
            item(ui, t(k::mod_info::PREVIEW), Clicked::Preview(mine.to_path_buf()));
        }
        item(ui, t(k::tree::OPEN), Clicked::Manage(Manage::OpenPath(mine.to_path_buf())));
        item(ui, t(k::tree::REVEAL), Clicked::Manage(Manage::Reveal(mine.to_path_buf())));
        let files = vec![target.rel.to_owned()];
        if target.hidden {
            item(ui, t(k::tree::UNHIDE), Clicked::Manage(Manage::UnhideFiles(target.id, files)));
        } else {
            item(ui, t(k::tree::HIDE), Clicked::Manage(Manage::HideFiles(target.id, files)));
        }
        if let Some((other, path)) = theirs {
            ui.separator();
            let name = name_of(session, *other);
            item(
                ui,
                &tf(k::common::OPEN_WINNING_FILE, &[("name", name)]),
                Clicked::Manage(Manage::OpenPath(path.clone())),
            );
            item(ui, t(k::common::REVEAL_THE_WINNING_FILE), Clicked::Manage(Manage::Reveal(path.clone())));
            if let Some(id) = other {
                item(ui, &tf(k::common::GO_TO, &[("name", name)]), Clicked::Select(*id));
            }
        }
        ui.separator();
        if ui.add(MenuItem::new(t(k::tree::COPY_PATH))).clicked() {
            ui.ctx().copy_text(mine.display().to_string());
            ui.close();
        }
    }));
}
