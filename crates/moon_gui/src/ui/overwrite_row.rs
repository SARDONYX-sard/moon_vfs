//! MO2's overwrite row under the mod list: what games and tools wrote, with the commands to
//! keep it (as a new mod, or in an existing one) or throw it away.

use egui::{Align2, Sense, Ui, vec2};
use egui_glass::{MenuItem, Palette};
use moon_core::{ModKind, Session};
use moon_i18n::{k, t, tf};

use crate::{
    app::{Action, Manage},
    ui::dialogs::{Dialog, Then},
};

use super::mod_menu::{self, Command, Menu};

pub(crate) const ROW_H: f32 = 26.0;

/// Mods listed in "Move content to mod" before it scrolls.
const MENU_H: f32 = 360.0;

/// `selected`: the row is the selection, its files are in the Files tab. `tint`: the picked
/// mod shares files with it (see `grid::links`).
pub(crate) fn overwrite_row(
    ui: &mut Ui,
    session: &Session,
    selected: bool,
    tint: Option<egui::Color32>,
    settings: &crate::settings::GuiSettings,
    out: &mut Vec<Action>,
) {
    let p = Palette::get(ui.ctx());
    let files = session.overwrite_files().len();
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    // Red when files wait there, as MO2 marks it: they apply to every game start but belong
    // to no mod, so a profile switch or a clean-up would lose them.
    let (fill, text) = if files > 0 { (p.danger.gamma_multiply(0.18), p.text) } else { (p.fill, p.text3) };
    let fill = tint.unwrap_or(fill);
    let fill = if response.hovered() { fill.gamma_multiply(1.6) } else { fill };
    let shape = rect.shrink2(vec2(2.0, 1.0));
    ui.painter().rect_filled(shape, 4.0, fill);
    if selected {
        ui.painter().rect_stroke(shape, 4.0, egui::Stroke::new(1.5, p.accent), egui::StrokeKind::Inside);
    }
    let font = egui::TextStyle::Body.resolve(ui.style());
    ui.painter().text(rect.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, t(k::mods::OVERWRITE), font, text);
    let small = egui::TextStyle::Small.resolve(ui.style());
    let count = tf(k::mods::OVERWRITE_FILES, &[("n", &files.to_string())]);
    ui.painter().text(rect.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, count, small, p.text3);

    let dir = session.instance.overwrite_dir();
    use crate::settings::ModDoubleClick;
    let alt = crate::ui::explorer_click(&response);
    let gesture = if alt {
        settings.mod_alt_click
    } else if response.double_clicked() && ui.input(|i| i.modifiers.is_none()) {
        settings.mod_double_click
    } else {
        ModDoubleClick::Nothing
    };
    // Overwrite has files, but no mod metadata or enabled flag.
    if !alt && (response.clicked() || response.secondary_clicked()) {
        out.push(Action::SelectOverwrite(response.clicked() && settings.follow_files.contains(&settings.side_tab)));
    }
    if gesture == ModDoubleClick::Information {
        out.push(Action::OverwriteInfo);
    }
    if gesture == ModDoubleClick::OpenFolder {
        out.push(Action::Manage(Manage::OpenPath(dir.clone())));
    }
    let response = response.on_hover_text(dir.display().to_string());
    response.context_menu(egui_glass::frost::menu_contents(|ui| menu(ui, session, files, out)));
}

impl crate::app::App {
    pub(super) fn overwrite_info_window(&mut self) {
        let Some(mut files) = self.overwrite_info.take() else {
            return;
        };
        let Some(session) = &self.session else {
            return;
        };
        let mut open = true;
        let view = self.settings.lists.entry("overwrite_info".to_owned()).or_default();
        let before = view.clone();
        egui_glass::GlassWindow::new("overwrite_info", t(k::mods::OVERWRITE)).modal(0.75).show(
            &self.ctx,
            &mut open,
            |ui| {
                files.show_files(ui, session, None, self.rows.generation(), view, &mut self.pending_requests);
            },
        );
        if *view != before {
            self.actions.push(Action::SaveSettings);
        }
        if open {
            self.overwrite_info = Some(files);
        }
    }
}

fn menu(ui: &mut Ui, session: &Session, files: usize, out: &mut Vec<Action>) {
    mod_menu::commands(
        ui,
        Menu::Overwrite,
        session,
        |_| true,
        |ui, command| {
            let label = command.title();
            let action = match command {
                Command::OpenFolder => Action::Manage(Manage::OpenPath(session.instance.overwrite_dir())),
                Command::NewModFromOverwrite => Action::Open(Dialog::Prompt {
                    title: t(k::mods::CREATE_MOD_FROM_OVERWRITE),
                    text: String::new(),
                    then: Then::ModFromOverwrite,
                }),
                Command::MoveOverwrite => {
                    ui.add_enabled_ui(files > 0, |ui| {
                        ui.menu_button(
                            label,
                            egui_glass::frost::menu_contents(|ui| {
                                egui::ScrollArea::vertical().max_height(MENU_H).show(ui, |ui| {
                                    for entry in session.mods().entries().iter().filter(|e| e.kind == ModKind::Regular)
                                    {
                                        act(
                                            ui,
                                            out,
                                            &entry.name,
                                            true,
                                            Action::Manage(Manage::MoveOverwrite(entry.id)),
                                        );
                                    }
                                });
                            }),
                        );
                    });
                    return;
                }
                Command::ClearOverwrite => Action::Open(Dialog::Confirm {
                    title: t(k::mods::CLEAR_OVERWRITE),
                    message: tf(k::mods::CLEAR_OVERWRITE_Q, &[("n", &files.to_string())]),
                    then: Manage::ClearOverwrite,
                }),
                _ => return,
            };
            act(ui, out, label, files > 0 || command == Command::OpenFolder, action);
        },
    );
}

fn act(ui: &mut Ui, out: &mut Vec<Action>, label: &str, enabled: bool, action: Action) {
    if ui.add_enabled(enabled, MenuItem::new(label)).clicked() {
        out.push(action);
        ui.close();
    }
}
