//! The profile manager (MO2's profiles dialog): create, copy, rename, delete, and the
//! selected profile's options.

use crate::ui::Switch;
use egui::{RichText, Ui};
use egui_glass::{Button, Palette, widgets};
use moon_core::{Session, instance::ProfileSettings};
use moon_i18n::{k, t, tf};

/// One width for the action buttons, so they line up.
const WIDE: egui::Vec2 = egui::vec2(110.0, 0.0);
/// The profile list never gets shorter than this, however small the dialog is dragged.
const LIST_MIN_H: f32 = 160.0;
/// The section label above the list.
const LABEL_H: f32 = 24.0;

use super::dialogs::{Dialog, Outcome, Then};
use crate::app::{Action, Manage};

/// The profile list with its actions, and the options of the selected profile (MO2's
/// profile dialog). Returns the outcome and options the user changed.
pub(super) fn ui(
    ui: &mut Ui,
    names: &[String],
    selected: &mut Option<String>,
    options: &mut Option<(String, ProfileSettings)>,
    session: Option<&Session>,
    follows: &crate::app::follows::Follows,
    actions: &mut Vec<Action>,
) -> (Outcome, Option<(String, ProfileSettings)>) {
    let mut changed = None;
    // Opened without a choice: the open profile, as MO2 does.
    if selected.is_none() {
        *selected = session.map(|s| s.profile.name.clone());
    }
    let p = Palette::get(ui.ctx());
    let mut outcome = Outcome::Stay;
    // The whole height of the dialog, measured before the row: inside `horizontal` only one
    // line's height is available, and a scroll area takes no more than that unless told.
    let list_h = (ui.available_height() - LABEL_H).max(LIST_MIN_H);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width(240.0);
            widgets::section_label(ui, t(k::profiles::PROFILES));
            let list = egui::ScrollArea::vertical().auto_shrink([false, false]);
            list.min_scrolled_height(list_h).max_height(list_h).show(ui, |ui| {
                for name in names {
                    let on = selected.as_deref() == Some(name.as_str());
                    // Whom it follows under the name, how many follow it on the right.
                    let sub =
                        follows.source_of(name).map(|s| tf(k::status::SYNCED_TO, &[("name", s)])).unwrap_or_default();
                    let n = follows.followers_of(name).count();
                    let badge = (n > 0).then(|| format!("← {n}"));
                    if widgets::nav_item(ui, on, name, &sub, badge.as_deref()).clicked() {
                        *selected = Some(name.clone());
                    }
                }
            });
        });
        ui.vertical(|ui| {
            let prompt = |title, text: String, then| Outcome::Open(Dialog::Prompt { title, text, then });
            if ui.add(Button::new(t(k::profiles::CREATE)).min_size(WIDE)).clicked() {
                outcome = prompt(t(k::profiles::NEW_PROFILE), String::new(), Then::NewProfile);
            }
            let Some(name) = selected.clone() else {
                ui.label(RichText::new(t(k::profiles::SELECT_A_PROFILE)).color(p.text3));
                return;
            };
            if ui.add(Button::new(t(k::profiles::COPY)).min_size(WIDE)).clicked() {
                outcome = prompt(
                    t(k::profiles::COPY_PROFILE),
                    tf(k::profiles::COPY_NAME, &[("name", &name)]),
                    Then::CopyProfile(name.clone()),
                );
            }
            if ui.add(Button::new(t(k::profiles::RENAME)).min_size(WIDE)).clicked() {
                outcome = prompt(t(k::profiles::RENAME_PROFILE), name.clone(), Then::RenameProfile(name.clone()));
            }
            if ui.add(Button::new(t(k::profiles::DELETE_2)).danger().min_size(WIDE)).clicked() {
                outcome = Outcome::Open(Dialog::Confirm {
                    title: t(k::profiles::DELETE_PROFILE),
                    message: tf(k::profiles::DELETE_PROFILE_Q, &[("name", &name)]),
                    then: Manage::RemoveProfile(name.clone()),
                });
            }
            let Some(session) = session else { return };
            if session.instance.has_saves() && ui.add(Button::new(t(k::saves::TRANSFER)).min_size(WIDE)).clicked() {
                let transfer = crate::builtin::saves::transfer::Dialog::new(session, names, &name);
                outcome = Outcome::Open(Dialog::Transfer(Box::new(transfer)));
            }
            // Only the order of the selected profile, into the open one; checks stay.
            let other = name != session.profile.name;
            let response = ui
                .add_enabled(other, Button::new(t(k::profiles::USE_ITS_ORDER)).min_size(WIDE))
                .on_hover_text(tf(k::profiles::USE_ITS_ORDER_HINT, &[("name", &name)]))
                .on_disabled_hover_text(t(k::profiles::USE_ITS_ORDER_OPEN));
            if response.clicked() {
                actions.push(Action::Manage(Manage::OrderLike(name.clone())));
            }
            if options.as_ref().is_none_or(|(n, _)| *n != name) {
                *options = Some((name.clone(), session.instance.profile_settings(&name).unwrap_or_default()));
            }
            let Some((_, settings)) = options.as_mut() else { return };
            ui.add_space(10.0);
            widgets::section_label(ui, t(k::common::OPTIONS));
            let mut edited = false;
            edited |= ui
                .add(Switch::new(&mut settings.local_inis, t(k::profiles::PROFILE_SPECIFIC_GAME_INI_FILES)))
                .on_hover_text(t(k::profiles::THE_GAME_READS_THE_INIS_IN_THE_PROFILE_FOLDER_IN))
                .changed();
            edited |= ui
                .add(Switch::new(&mut settings.local_saves, t(k::profiles::PROFILE_SPECIFIC_SAVE_GAMES)))
                .on_hover_text(t(k::profiles::THE_GAME_SAVES_INTO_PROFILE_SAVES_USVFS))
                .changed();
            edited |= ui
                .add(Switch::new(&mut settings.archive_invalidation, t(k::profiles::AUTOMATIC_ARCHIVE_INVALIDATION)))
                .changed();
            let (follow_edited, all) = follow_order(ui, &name, names, &session.profile.name, settings);
            edited |= follow_edited;
            if edited {
                changed = Some((name.clone(), settings.clone()));
            }
            if let Some(from) = all {
                actions.push(Action::Manage(Manage::AllFollow(from)));
                // Every profile's settings change: read them again.
                *options = None;
            }
        });
    });
    (outcome, changed)
}

/// Whom profile `name` takes its mod order from, and whether it does: the switch, the
/// source, and "all profiles" (every other profile follows that source). Returns whether
/// the settings changed, and the source when "all profiles" was pressed.
fn follow_order(
    ui: &mut Ui,
    name: &str,
    names: &[String],
    open: &str,
    settings: &mut ProfileSettings,
) -> (bool, Option<String>) {
    let mut edited = ui
        .add(Switch::new(&mut settings.sync_order, t(k::profiles::SYNC_ORDER)))
        .on_hover_text(t(k::profiles::SYNC_ORDER_HINT))
        .changed();
    // Switched on without a source yet: the open profile, else the first other one.
    if settings.sync_order && settings.order_from.is_none() {
        let first = names.iter().find(|n| *n != name).map(String::as_str);
        settings.order_from = if open == name { first } else { Some(open) }.map(str::to_owned);
        edited = true;
    }
    let mut all = None;
    ui.add_enabled_ui(settings.sync_order, |ui| {
        ui.horizontal(|ui| {
            ui.label(t(k::profiles::ORDER_FROM));
            let shown = settings.order_from.as_deref().unwrap_or("—");
            egui::ComboBox::from_id_salt("order_from").selected_text(shown).width(150.0).show_ui(
                ui,
                egui_glass::frost::menu_contents(|ui| {
                    for other in names.iter().filter(|n| *n != name) {
                        let on = settings.order_from.as_deref() == Some(other.as_str());
                        if ui.selectable_label(on, other).clicked() && !on {
                            settings.order_from = Some(other.clone());
                            edited = true;
                        }
                    }
                }),
            );
        });
        if let Some(from) = settings.order_from.as_deref() {
            let hint = tf(k::profiles::ALL_FOLLOW_HINT, &[("name", from)]);
            if ui.add(Button::new(t(k::profiles::ALL_FOLLOW)).min_size(WIDE)).on_hover_text(hint).clicked() {
                all = Some(from.to_owned());
            }
        }
    });
    (edited, all)
}
