//! The left pane, as in MO2: the profile and the active count above the mod list, the filter
//! below it.

use egui::{Align, Layout, RichText, Ui, vec2};
use egui_glass::{Button, Palette, widgets};
use moon_grid::{EnabledFilter, VersionFilter, can_drag};
use moon_i18n::{k, t, tf};

use moon_core::{AppHome, BackupKind, Session};

use crate::{
    app::{Action, App, Manage},
    ui::icons::{self, Icon},
};

/// Width of the conflict jump buttons (`▲ 2/5 ▼`) right of the filter.
const JUMP_W: f32 = 96.0;

/// Height of the filter row under the grid.
const FILTER_H: f32 = 32.0;

impl App {
    pub(super) fn mod_pane(&mut self, ui: &mut Ui) {
        if self.session.is_none() {
            return;
        }

        let p = Palette::get(&self.ctx);

        self.mod_header(ui, &p);
        ui.add_space(4.0);

        let before = self.selection.ids().first().copied();
        self.mod_grid(ui);
        if !self.selection.is_empty()
            && self.selection.ids().first().copied() != before
            && self.settings.follow_files.contains(&self.settings.side_tab)
        {
            "files".clone_into(&mut self.settings.side_tab);
            self.actions.push(Action::SaveSettings);
        }
        self.mod_overwrite(ui, &p);
        self.mod_filter(ui);
    }

    fn mod_header(&mut self, ui: &mut Ui, p: &Palette) {
        let Some(session) = &self.session else { return };

        ui.horizontal(|ui| {
            profile_selector(ui, session, &self.profiles, &mut self.actions);
            mod_toolbar(ui, session, &self.home, &mut self.actions);
            active_count(ui, session, p);
        });
    }

    fn mod_grid(&mut self, ui: &mut Ui) {
        let height = (ui.available_height() - FILTER_H - super::overwrite_row::ROW_H).max(60.0);

        ui.allocate_ui(vec2(ui.available_width(), height), |ui| {
            self.grid(ui);
        });
    }

    fn mod_overwrite(&mut self, ui: &mut Ui, p: &Palette) {
        let Some(session) = &self.session else { return };

        let tint = self.rows.overwrite_tint(p);

        super::overwrite_row::overwrite_row(
            ui,
            session,
            self.overwrite_selected,
            tint,
            &self.settings,
            &mut self.actions,
        );
    }

    fn mod_filter(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            self.search_filter(ui);
            self.advanced_filter(ui);
            self.unlock_order(ui);

            // Right-aligned by hand: a right-to-left layout would mirror ▲ and ▼.
            ui.add_space((ui.available_width() - JUMP_W).max(0.0));
            self.rows.conflict_jump(ui);
        });
    }

    fn search_filter(&mut self, ui: &mut Ui) {
        let width = (ui.available_width() - 255.0).max(120.0);

        widgets::search_field(ui, &mut self.settings.view.filter, t(k::common::FILTER), width);
    }

    fn advanced_filter(&mut self, ui: &mut Ui) {
        let label = if self.settings.view.has_details() { "●" } else { "" };

        let button = Button::new(label).icon(Icon::Sort.image(), vec2(16.0, 16.0)).small();

        let response = ui.add(button).on_hover_text(t(k::advanced_filter::TITLE));

        egui::Popup::menu(&response).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(
            egui_glass::frost::menu_contents(|ui| {
                self.enabled_filter(ui);
                ui.separator();
                self.version_filter(ui);
                self.filter_actions(ui);
            }),
        );
    }

    fn enabled_filter(&mut self, ui: &mut Ui) {
        use EnabledFilter as E;

        ui.label(t(k::advanced_filter::ENABLED));

        for (value, key) in [
            (E::All, k::advanced_filter::ALL),
            (E::Active, k::advanced_filter::ACTIVE),
            (E::Inactive, k::advanced_filter::INACTIVE),
        ] {
            ui.radio_value(&mut self.settings.view.enabled_filter, value, t(key));
        }
    }

    fn version_filter(&mut self, ui: &mut Ui) {
        use VersionFilter as V;

        ui.label(t(k::advanced_filter::VERSION));

        for (value, key) in [
            (V::All, k::advanced_filter::ALL),
            (V::Older, k::advanced_filter::OLDER),
            (V::Latest, k::advanced_filter::LATEST),
            (V::Newer, k::advanced_filter::NEWER),
            (V::Unknown, k::advanced_filter::UNKNOWN),
        ] {
            ui.radio_value(&mut self.settings.view.version_filter, value, t(key));
        }
    }

    fn filter_actions(&mut self, ui: &mut Ui) {
        if ui.add(Button::new(t(k::advanced_filter::RESET)).small()).clicked() {
            self.settings.view.clear_details();
        }

        if ui.add(Button::new(t(k::advanced_filter::APPLY)).small()).clicked() {
            ui.close();
        }
    }

    fn unlock_order(&mut self, ui: &mut Ui) {
        let view = &mut self.settings.view;

        if can_drag(view) {
            return;
        }

        let button = Button::new(t(k::mods::UNLOCK_ORDER)).icon(Icon::Lock.image(), vec2(14.0, 14.0)).small();

        if ui.add(button).on_hover_text(t(k::mods::CLEAR_THE_FILTER_AND_SORT_BY_PRIORITY_TO_DRAG_RO)).clicked() {
            view.reset_order();
        }
    }
}

/// Profile selection and management.
fn profile_selector(ui: &mut Ui, session: &Session, profiles: &[String], actions: &mut Vec<Action>) {
    ui.label(t(k::mods::PROFILE));

    // Profile names are read when the instance opens, not every frame.
    let current = session.profile.name.as_str();
    let width = (ui.available_width() - 400.0).clamp(80.0, 520.0);

    egui::ComboBox::from_id_salt("profile").selected_text(current).width(width).show_ui(
        ui,
        egui_glass::frost::menu_contents(|ui| {
            for profile in profiles {
                if ui.selectable_label(profile == current, profile).clicked() && profile != current {
                    actions.push(Action::SwitchProfile(profile.clone()));
                }
            }
        }),
    );

    if ui.add(icons::small(Icon::Profiles)).on_hover_text(t(k::mods::MANAGE_PROFILES)).clicked() {
        actions.push(Action::Open(crate::ui::dialogs::Dialog::Profiles { selected: None, options: None }));
    }
}

/// MO2's toolbar between the profile selector and the active counter.
fn mod_toolbar(ui: &mut Ui, session: &Session, home: &AppHome, actions: &mut Vec<Action>) {
    icons::menu(ui, Icon::Menu, t(k::mods::LIST_OPTIONS), |ui| {
        list_options(ui, session, actions);
    });

    icons::menu(ui, Icon::Folder, t(k::common::OPEN_FOLDER), |ui| {
        open_folders(ui, session, home, actions);
    });

    if let Some(open) = icons::fold_buttons(ui) {
        actions.push(Action::Manage(Manage::SetAllCollapsed(!open)));
    }
    if ui.add(icons::small(Icon::Restore)).on_hover_text(t(k::mods::RESTORE_BACKUP)).clicked() {
        actions.push(Action::Backups(BackupKind::Mods));
    }
    if ui.add(icons::small(Icon::Save)).on_hover_text(t(k::mods::CREATE_BACKUP)).clicked() {
        actions.push(Action::Manage(Manage::Backup(BackupKind::Mods)));
    }
    update_button(ui, session, actions);
}

/// Check for mod updates when the game supports Nexus Mods.
fn update_button(ui: &mut Ui, session: &Session, actions: &mut Vec<Action>) {
    let enabled = !session.instance.game.nexus_domain.is_empty();

    if ui
        .add_enabled(enabled, icons::small(Icon::Refresh))
        .on_hover_ui(egui_glass::frost::tooltip_contents(|ui| {
            ui.label(super::mod_menu::Command::CheckUpdates.tooltip());
        }))
        .clicked()
    {
        actions.push(Action::CheckUpdates(None));
    }
}

/// Right-aligned active mod count.
fn active_count(ui: &mut Ui, session: &Session, p: &Palette) {
    let active = session.mods().active_layers().count();

    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.label(RichText::new(active.to_string()).size(20.0).monospace().color(p.text));

        ui.label(RichText::new(t(k::mods::ACTIVE)).color(p.text2));
    });
}

/// List-wide actions, independent of the selected mod.
fn list_options(ui: &mut Ui, session: &Session, actions: &mut Vec<Action>) {
    crate::ui::mod_menu::all_mods(ui, session, None, actions);

    ui.separator();
    order_like_profile(ui, session, actions);
}

/// Copy the mod order from another profile.
fn order_like_profile(ui: &mut Ui, session: &Session, actions: &mut Vec<Action>) {
    let others: Vec<String> = session
        .instance
        .profile_names()
        .unwrap_or_default()
        .into_iter()
        .filter(|name| *name != session.profile.name)
        .collect();

    ui.add_enabled_ui(!others.is_empty(), |ui| {
        ui.menu_button(
            t(k::mods::ORDER_LIKE_PROFILE),
            egui_glass::frost::menu_contents(|ui| {
                for name in others {
                    let response =
                        ui.add(egui_glass::MenuItem::new(&name)).on_hover_text(t(k::mods::ORDER_LIKE_PROFILE_HINT));

                    if response.clicked() {
                        actions.push(Action::Manage(Manage::OrderLike(name)));
                        ui.close();
                    }
                }
            }),
        );
    });
}

/// MO2's open folder menu: every directory the instance uses.
fn open_folders(ui: &mut Ui, session: &Session, home: &AppHome, actions: &mut Vec<Action>) {
    let instance = &session.instance;

    let mut open = |label: &str, path: std::path::PathBuf| {
        folder_entry(ui, label, path, actions);
    };

    open(t(k::common::GAME_FOLDER), instance.config.game_dir.clone());
    open(t(k::mods::GAME_DATA_FOLDER), instance.target_dir());

    // Bethesda games keep their INIs and saves in Documents/My Games/<name>.
    if let (Some(rules), Some(docs)) = (&instance.game.plugins, moon_core::instance::documents_dir()) {
        open(t(k::mods::MY_GAMES_FOLDER), docs.join("My Games").join(&rules.appdata));
    }

    open(t(k::mods::INSTANCE_FOLDER), instance.config.base(instance.dir()));
    open(t(k::mods::MODS_FOLDER), instance.mods_dir());
    open(t(k::mods::PROFILE_FOLDER), instance.profiles_dir().join(&session.profile.name));
    open(t(k::mods::DOWNLOADS_FOLDER), instance.downloads_dir());
    open(t(k::mods::OVERWRITE_FOLDER), instance.overwrite_dir());
    open(&tf(k::mods::HOME_FOLDER, &[("app", crate::APP_NAME)]), home.root().to_path_buf());
}

/// A folder menu entry, disabled when the directory does not exist.
fn folder_entry(ui: &mut Ui, label: &str, path: std::path::PathBuf, actions: &mut Vec<Action>) {
    let response =
        ui.add_enabled(path.is_dir(), egui_glass::MenuItem::new(label)).on_hover_text(path.display().to_string());

    if response.clicked() {
        actions.push(Action::Manage(Manage::OpenPath(path)));
        ui.close();
    }
}
