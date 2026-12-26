//! Small modal dialogs: a name prompt, a confirmation, and the profile manager.
//!
//! A dialog only collects input; on OK it pushes the [`Manage`] request it was opened for.

use egui::{Key, RichText, Ui};
use egui_glass::{Button, Palette, widgets};
use moon_core::{ModId, Side, install::OnExisting};
use moon_i18n::{k, t, tf};

use super::remove_dialog::Remove;
use crate::app::{Action, App, Manage, SendTo};

#[derive(Debug, Clone)]
pub(crate) enum Dialog {
    /// Ask for a name, then run `then` with it.
    Prompt {
        title: &'static str,
        text: String,
        then: Then,
    },
    /// Ask before doing something that cannot be undone from inside the app.
    Confirm {
        title: &'static str,
        message: String,
        then: Manage,
    },
    /// Ask before files leave the disk, and where they go.
    Remove(Remove),
    Profiles {
        selected: Option<String>,
        /// The selected profile's options, as loaded or edited: (profile, options).
        options: Option<(String, moon_core::instance::ProfileSettings)>,
    },
    Transfer(Box<crate::builtin::saves::transfer::Dialog>),
    /// Pick a backup of the mod list or load order to restore or delete.
    Backups {
        kind: moon_core::BackupKind,
        keys: Vec<String>,
        selected: Option<usize>,
    },
    /// Pick the mod that takes the overwrite's content.
    MoveOverwrite {
        filter: String,
        selected: Option<ModId>,
    },
    /// Install an archive: the name (guessed from the file name) can be edited.
    /// `mods_dir`: to tell, as the name is typed, whether a mod of that name exists.
    Install {
        archive: std::path::PathBuf,
        guess: moon_core::install::Guess,
        mods_dir: std::path::PathBuf,
        on: moon_core::install::OnExisting,
    },
    /// Pick a separator's colour; the row shows it while it is picked.
    Color {
        id: ModId,
        color: egui::Color32,
    },
}

/// What a name prompt does with the name.
#[derive(Debug, Clone)]
pub(crate) enum Then {
    NewMod(Option<(ModId, Side)>),
    NewSeparator(Option<(ModId, Side)>),
    Rename(ModId),
    NewProfile,
    CopyProfile(String),
    RenameProfile(String),
    /// Move mods to the priority typed in.
    Priority(Vec<ModId>),
    PluginPriority(Vec<String>),
    /// A new mod from the overwrite directory's content.
    ModFromOverwrite,
}

impl Then {
    fn request(self, name: String) -> Manage {
        match self {
            Self::NewMod(near) => Manage::CreateMod { name, near, separator: false },
            Self::NewSeparator(near) => Manage::CreateMod { name, near, separator: true },
            Self::Rename(id) => Manage::Rename(id, name),
            Self::ModFromOverwrite => Manage::ModFromOverwrite(name),
            Self::NewProfile => Manage::CreateProfile(name),
            Self::CopyProfile(from) => Manage::CopyProfile(from, name),
            Self::RenameProfile(from) => Manage::RenameProfile(from, name),
            // Not a number: to the bottom, where MO2 also clamps large values.
            Self::Priority(ids) => Manage::SendTo(ids, SendTo::Priority(name.parse().unwrap_or(usize::MAX))),
            Self::PluginPriority(names) => Manage::MovePlugins(names, name.parse().unwrap_or(usize::MAX)),
        }
    }
}

/// Width of the colour dialog and its picker: a colour needs little room.
const COLOR_WIDTH: f32 = 220.0;

/// What the dialog asks for after this frame.
pub(super) enum Outcome {
    Stay,
    Close,
    /// OK pressed: run what the prompt or confirmation was opened for.
    Ok,
    /// Replace this dialog with another (the profile manager opening a prompt).
    Open(Dialog),
}

impl App {
    pub(super) fn dialog_window(&mut self) {
        let Some(mut dialog) = self.dialog.take() else { return };
        let mut open = true;
        let title = match &dialog {
            Dialog::Prompt { title, .. } | Dialog::Confirm { title, .. } => *title,
            Dialog::Remove(remove) => remove.title,
            Dialog::Transfer(_) => t(k::saves::TRANSFER),
            Dialog::Profiles { .. } => t(k::dialog::PROFILES_TITLE),
            Dialog::Install { .. } => t(k::dialog::INSTALL_MOD),
            Dialog::Backups { kind: moon_core::BackupKind::Mods, .. } => t(k::dialog::MOD_LIST_BACKUPS),
            Dialog::Backups { .. } => t(k::dialog::LOAD_ORDER_BACKUPS),
            Dialog::Color { .. } => t(k::mods::SELECT_COLOR),
            Dialog::MoveOverwrite { .. } => t(k::mods::MOVE_OVERWRITE_TITLE),
        };
        let mut outcome = Outcome::Stay;
        // Lists get a fixed height; prompts and confirmations fit their text.
        let (width, height) = match &dialog {
            Dialog::Profiles { .. } | Dialog::Transfer(_) => (640.0, 500.0),
            Dialog::Backups { .. } => (440.0, 360.0),
            Dialog::MoveOverwrite { .. } => (480.0, 480.0),
            Dialog::Color { .. } => (COLOR_WIDTH, 0.0),
            _ => (440.0, 0.0),
        };
        egui_glass::GlassWindow::new("dialog", title).size(width, height).show(&self.ctx, &mut open, |ui| {
            outcome = match &mut dialog {
                Dialog::Prompt { text, then, .. } => prompt(ui, text, matches!(then, Then::PluginPriority(_))),
                Dialog::Confirm { message, .. } => confirm(ui, message),
                Dialog::Remove(remove) => remove.ui(ui),
                Dialog::Transfer(state) => {
                    let Some(session) = &self.session else { return };
                    if let Some(plan) = state.show(ui, session, self.jobs.is_busy()) {
                        self.jobs.transfer_saves(plan);
                        Outcome::Close
                    } else {
                        Outcome::Stay
                    }
                }
                Dialog::Profiles { selected, options } => {
                    let session = self.session.as_ref();
                    let (out, changed) = super::profiles_dialog::ui(
                        ui,
                        &self.profiles,
                        selected,
                        options,
                        session,
                        &self.follows,
                        &mut self.actions,
                    );
                    if let Some((name, settings)) = changed {
                        self.actions.push(Action::Manage(Manage::SetProfileSettings(name, Box::new(settings))));
                    }
                    out
                }
                Dialog::Install { archive, guess, mods_dir, on } => install(ui, archive, guess, mods_dir, on),
                Dialog::Color { id, color } => {
                    // The picker fills the narrow dialog: egui's default width is a cramped one.
                    ui.spacing_mut().slider_width = COLOR_WIDTH;
                    egui::color_picker::color_picker_color32(ui, color, egui::color_picker::Alpha::Opaque);
                    super::mod_menu::preview_color(ui.ctx(), *id, *color);
                    buttons(ui, true, "OK", true)
                }
                Dialog::MoveOverwrite { filter, selected } => {
                    let Some(session) = &self.session else { return };
                    match super::pick_mod::ui(ui, session, filter, selected) {
                        super::pick_mod::Picked::None => Outcome::Stay,
                        super::pick_mod::Picked::Close => Outcome::Close,
                        super::pick_mod::Picked::Run(request) => {
                            self.actions.push(Action::Manage(request));
                            Outcome::Close
                        }
                    }
                }
                Dialog::Backups { kind, keys, selected } => match super::backups::ui(ui, *kind, keys, selected) {
                    super::backups::Picked::None => Outcome::Stay,
                    super::backups::Picked::Close => Outcome::Close,
                    super::backups::Picked::Run(request) => {
                        self.actions.push(Action::Manage(request));
                        Outcome::Close
                    }
                },
            };
        });
        match outcome {
            Outcome::Stay if open => self.dialog = Some(dialog),
            Outcome::Stay | Outcome::Close => {}
            Outcome::Open(next) => self.dialog = Some(next),
            Outcome::Ok => {
                let request = match dialog {
                    Dialog::Prompt { text, then, .. } => then.request(text.trim().to_owned()),
                    Dialog::Confirm { then, .. } => then,
                    Dialog::Remove(remove) => remove.request(),
                    Dialog::Color { id, color } => Manage::SetColor(id, Some([color.r(), color.g(), color.b()])),
                    Dialog::Profiles { .. }
                    | Dialog::Transfer(_)
                    | Dialog::Backups { .. }
                    | Dialog::MoveOverwrite { .. } => {
                        return;
                    }
                    Dialog::Install { archive, mut guess, on, .. } => {
                        guess.name = guess.name.trim().to_owned();
                        self.actions.push(Action::Install(archive, guess, on));
                        return;
                    }
                };
                self.actions.push(Action::Manage(request));
            }
        }
    }
}

fn prompt(ui: &mut Ui, text: &mut String, numeric: bool) -> Outcome {
    let edit = ui.add(egui::TextEdit::singleline(text).desired_width(320.0));
    edit.request_focus();
    let valid = if numeric { text.trim().parse::<usize>().is_ok() } else { !text.trim().is_empty() };
    buttons(ui, valid, "OK", true)
}

fn install(
    ui: &mut Ui,
    archive: &std::path::Path,
    guess: &mut moon_core::install::Guess,
    mods_dir: &std::path::Path,
    on: &mut OnExisting,
) -> Outcome {
    let p = Palette::get(ui.ctx());
    ui.label(RichText::new(archive.display().to_string()).small().color(p.text3));
    egui::Grid::new("install").num_columns(2).show(ui, |ui| {
        ui.label(t(k::common::NAME));
        ui.add(egui::TextEdit::singleline(&mut guess.name).desired_width(320.0));
        ui.end_row();
        ui.label(t(k::common::VERSION));
        ui.add(egui::TextEdit::singleline(&mut guess.version));
        ui.end_row();
    });
    // MO2's question for a taken name: merge, replace, or (a new name) install beside it.
    let name = guess.name.trim();
    let exists = !name.is_empty() && mods_dir.join(name).exists();
    if exists {
        ui.add_space(4.0);
        ui.label(RichText::new(tf(k::dialog::MOD_EXISTS, &[("name", name)])).color(p.warn));
        // Merge first and chosen at first: it deletes nothing.
        const CHOICES: [OnExisting; 2] = [OnExisting::Merge, OnExisting::Replace];
        if *on == OnExisting::Refuse {
            *on = OnExisting::Merge;
        }
        let mut index = CHOICES.iter().position(|c| c == on).unwrap_or(0);
        let labels = [t(k::dialog::MERGE), t(k::dialog::REPLACE)];
        if widgets::segmented(ui, "install_existing", &mut index, &labels, true).changed() {
            *on = CHOICES[index];
        }
        ui.label(RichText::new(t(k::dialog::RENAME_HINT)).small().color(p.text3));
    }
    let ok = !name.is_empty();
    buttons(ui, ok, t(k::common::INSTALL), true)
}

fn confirm(ui: &mut Ui, message: &str) -> Outcome {
    ui.label(message);
    ui.add_space(6.0);
    // Not on Enter: a confirmation often removes something.
    buttons(ui, true, t(k::dialog::YES), false)
}

/// OK and Cancel; `enter`: Enter or Ctrl+Enter presses OK too (see [`super::submitted`]).
fn buttons(ui: &mut Ui, can_ok: bool, ok_label: &str, enter: bool) -> Outcome {
    let mut outcome = Outcome::Stay;
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let ok = ui.add_enabled(can_ok, Button::new(ok_label).primary()).clicked();
        if ok || (can_ok && enter && super::submitted(ui)) {
            outcome = Outcome::Ok;
        }
        if ui.add(Button::new(t(k::common::CANCEL)).ghost()).clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
            outcome = Outcome::Close;
        }
    });
    outcome
}
