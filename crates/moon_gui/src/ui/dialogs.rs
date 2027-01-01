//! Small modal dialogs: a name prompt, a confirmation, and the profile manager.
//!
//! A dialog only collects input; on OK it pushes the [`Manage`] request it was opened for.

use egui::{Key, Ui};
use egui_glass::Button;
use moon_core::{ModId, Session, Side};
use moon_i18n::{k, t};

use super::remove_dialog::Remove;
use crate::{
    app::{Action, App, Manage, SendTo},
    settings::GuiSettings,
};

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
    /// Pick the mod that takes the overwrite's content, or only the file or folder `rel` of it.
    MoveOverwrite {
        rel: Option<String>,
        filter: String,
        selected: Option<ModId>,
    },
    /// Install an archive, or a mod again.
    Install(Box<super::install_dialog::Install>),
    /// Pick a separator's colour; the row shows it while it is picked.
    Color {
        id: ModId,
        color: egui::Color32,
    },
}

impl Dialog {
    /// Starts at the mod chosen last: a tool's output goes to the same one again and again.
    pub(crate) fn move_overwrite(session: &Session, settings: &GuiSettings, rel: Option<String>) -> Self {
        let last = settings.overwrite_mod.get(session.instance.name());
        let selected = last.and_then(|name| session.mods().find(name)).map(|e| e.id);
        Self::MoveOverwrite { rel, filter: String::new(), selected }
    }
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
    /// Whether it asks for a priority, and not for a name.
    const fn is_number(&self) -> bool {
        matches!(self, Self::Priority(_) | Self::PluginPriority(_))
    }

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

/// Width of the dialogs with names of mods: about 50 Japanese letters, as translated names are long.
const NAME_WIDTH: f32 = 900.0;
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
            Dialog::Install(install) => install.title(),
            Dialog::Backups { kind: moon_core::BackupKind::Mods, .. } => t(k::dialog::MOD_LIST_BACKUPS),
            Dialog::Backups { .. } => t(k::dialog::LOAD_ORDER_BACKUPS),
            Dialog::Color { .. } => t(k::mods::SELECT_COLOR),
            Dialog::MoveOverwrite { rel: Some(_), .. } => t(k::mod_files::SEND_TITLE),
            Dialog::MoveOverwrite { .. } => t(k::mods::MOVE_OVERWRITE_TITLE),
        };
        let mut outcome = Outcome::Stay;
        // Lists get a fixed height; prompts and confirmations fit their text. Names of mods and
        // profiles are often long. egui remembers a window's size by its id, so that a small
        // dialog with the id of a large one would get its size, or the other way around.
        let (id, (width, height)) = match &dialog {
            Dialog::Prompt { then, .. } if !then.is_number() => ("dialog_name", (NAME_WIDTH, 0.0)),
            Dialog::Install(_) => ("dialog_install", (NAME_WIDTH, 0.0)),
            Dialog::Profiles { .. } | Dialog::Transfer(_) => ("dialog_profiles", (640.0, 500.0)),
            Dialog::Backups { .. } => ("dialog_backups", (440.0, 360.0)),
            Dialog::MoveOverwrite { .. } => ("dialog_overwrite", (NAME_WIDTH, 600.0)),
            Dialog::Color { .. } => ("dialog_color", (COLOR_WIDTH, 0.0)),
            _ => ("dialog", (440.0, 0.0)),
        };
        egui_glass::GlassWindow::new(id, title).size(width, height).show(&self.ctx, &mut open, |ui| {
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
                Dialog::Install(install) => install.ui(ui),
                Dialog::Color { id, color } => {
                    // The picker fills the narrow dialog: egui's default width is a cramped one.
                    ui.spacing_mut().slider_width = COLOR_WIDTH;
                    egui::color_picker::color_picker_color32(ui, color, egui::color_picker::Alpha::Opaque);
                    super::mod_menu::preview_color(ui.ctx(), *id, *color);
                    buttons(ui, true, "OK", true)
                }
                Dialog::MoveOverwrite { rel, filter, selected } => {
                    let Some(session) = &self.session else { return };
                    match super::pick_mod::ui(ui, session, rel.as_deref(), filter, selected) {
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
                    Dialog::Install(install) => {
                        self.actions.extend(install.action());
                        return;
                    }
                };
                self.actions.push(Action::Manage(request));
            }
        }
    }
}

fn prompt(ui: &mut Ui, text: &mut String, numeric: bool) -> Outcome {
    let edit = ui.add(egui::TextEdit::singleline(text).desired_width(f32::INFINITY));
    edit.request_focus();
    let valid = if numeric { text.trim().parse::<usize>().is_ok() } else { !text.trim().is_empty() };
    buttons(ui, valid, "OK", true)
}

fn confirm(ui: &mut Ui, message: &str) -> Outcome {
    ui.label(message);
    ui.add_space(6.0);
    // Not on Enter: a confirmation often removes something.
    buttons(ui, true, t(k::dialog::YES), false)
}

/// OK and Cancel; `enter`: Enter or Ctrl+Enter presses OK too (see [`super::submitted`]).
pub(super) fn buttons(ui: &mut Ui, can_ok: bool, ok_label: &str, enter: bool) -> Outcome {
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
