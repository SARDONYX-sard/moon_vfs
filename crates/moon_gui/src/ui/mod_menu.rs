//! The mod list's menus, laid out like MO2's: the row context menu (mod, separator, foreign
//! content each get theirs) and the "All mods" menu it shares with the list options button.

use egui::Ui;
use egui_glass::MenuItem;
use moon_core::{ModEntry, ModId, ModKind, ModMenuItem, Session, Side};
use moon_grid::Selection;
use moon_i18n::{k, t, tf};

pub(crate) mod layout;

pub(super) use layout::{Command, Menu, submenu_title};
use layout::{UPDATE_MENU, lua_action};

use crate::app::mod_updates::UpdateRule;
use crate::{
    app::{Action, Manage, ModTool, SendTo},
    ui::{
        dialogs::{Dialog, Then},
        remove_dialog::{Removal, Remove},
    },
};

/// A menu entry that queues an action.
fn act(ui: &mut Ui, out: &mut Vec<Action>, label: &str, action: Action) {
    if ui.add(MenuItem::new(label)).clicked() {
        out.push(action);
        ui.close();
    }
}

/// An archive to install, the file dialog opening in `downloads` when it exists.
pub(crate) fn pick_archive_in(downloads: &std::path::Path) -> Option<std::path::PathBuf> {
    let dialog = rfd::FileDialog::new().add_filter(t(k::common::ARCHIVES), &["zip", "7z", "rar"]);
    let dialog = if downloads.is_dir() { dialog.set_directory(downloads) } else { dialog };
    dialog.pick_file()
}

fn prompt(title: &'static str, text: String, then: Then) -> Action {
    Action::Open(Dialog::Prompt { title, text, then })
}

/// Render separators only between visible entries.
fn grouped<T>(ui: &mut Ui, entries: impl Iterator<Item = Option<T>>, mut draw: impl FnMut(&mut Ui, T)) {
    let mut shown = false;
    let mut divider = false;
    for entry in entries {
        let Some(entry) = entry else {
            divider = shown;
            continue;
        };
        if divider {
            ui.separator();
            divider = false;
        }
        draw(ui, entry);
        shown = true;
    }
}

pub(super) fn commands(
    ui: &mut Ui,
    menu: Menu,
    session: &Session,
    visible: impl Fn(Command) -> bool,
    mut draw: impl FnMut(&mut Ui, Command),
) {
    let order = menu.items(&session.instance.config, &[]);
    render_commands(ui, menu, &order, &visible, &mut |ui, command, _| draw(ui, command));
}

fn render_commands(
    ui: &mut Ui,
    menu: Menu,
    items: &[ModMenuItem],
    visible: &impl Fn(Command) -> bool,
    draw: &mut impl FnMut(&mut Ui, Command, bool),
) {
    let entries = items.iter().filter_map(|item| match item {
        ModMenuItem::Command(key) => {
            let command = menu.command(key)?;
            if command == Command::Divider { Some(None) } else { visible(command).then_some(Some(item)) }
        }
        ModMenuItem::Submenu { items, .. } | ModMenuItem::QuickActions { quick_actions: items } => {
            has_command(menu, items, visible).then_some(Some(item))
        }
    });
    grouped(ui, entries, |ui, item| match item {
        ModMenuItem::Command(key) => {
            if let Some(command) = menu.command(key) {
                draw(ui, command, false);
            }
        }
        ModMenuItem::Submenu { title, items } => {
            ui.menu_button(submenu_title(title), |ui| {
                egui_glass::frost::menu(ui, |ui| render_commands(ui, menu, items, visible, draw));
            });
        }
        ModMenuItem::QuickActions { quick_actions } => {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for item in quick_actions {
                    if let ModMenuItem::Command(key) = item
                        && let Some(command) = menu.command(key)
                        && command.quick_icon().is_some()
                        && visible(command)
                    {
                        draw(ui, command, true);
                    }
                }
            });
            // Preserve commands that cannot be represented by an icon.
            let rest: Vec<_> = quick_actions.iter().filter(|item| {
                !matches!(item, ModMenuItem::Command(key) if menu.command(key).is_some_and(|c| c.quick_icon().is_some()))
            }).cloned().collect();
            render_commands(ui, menu, &rest, visible, draw);
        }
    });
}

fn has_command(menu: Menu, items: &[ModMenuItem], visible: &impl Fn(Command) -> bool) -> bool {
    items.iter().any(|item| match item {
        ModMenuItem::Command(key) => {
            menu.command(key).is_some_and(|command| command != Command::Divider && visible(command))
        }
        ModMenuItem::Submenu { items, .. } | ModMenuItem::QuickActions { quick_actions: items } => {
            has_command(menu, items, visible)
        }
    })
}

/// The All mods submenu or the list options button. Row menus also supply an anchor.
fn export_csv(session: &Session, out: &mut Vec<Action>) {
    let file = format!("{}.csv", session.profile.name);
    let dialog = rfd::FileDialog::new().add_filter("CSV", &["csv"]).set_file_name(file);
    if let Some(path) = dialog.save_file() {
        out.push(Action::ModTool(ModTool::ExportCsv(path)));
    }
}

pub(crate) fn all_mods(ui: &mut Ui, session: &Session, near: Option<ModId>, out: &mut Vec<Action>) {
    use Command::*;
    let menu = if near.is_some() { Menu::RowAllMods } else { Menu::AllMods };
    let has_nexus = !session.instance.game.nexus_domain.is_empty();

    commands(
        ui,
        menu,
        session,
        |command| !matches!(command, CheckUpdates | UpdateAll) || has_nexus,
        |ui, command| {
            let label = command.title();
            let action = match command {
                Install | InstallAbove | InstallBelow => {
                    if ui.add(MenuItem::new(label)).clicked() {
                        ui.close();
                        if let Some(file) = pick_archive_in(&session.instance.downloads_dir()) {
                            let side = if command == InstallBelow { Side::After } else { Side::Before };
                            let tool = match near {
                                Some(id) => ModTool::InstallNear(file, id, side),
                                None => ModTool::Install(file),
                            };
                            out.push(Action::ModTool(tool));
                        }
                    }
                    return;
                }
                NewMod | NewModAbove => {
                    let place = near.map(|id| (id, Side::Before));
                    prompt(t(k::dialog::NEW_MOD), String::new(), Then::NewMod(place))
                }
                NewSeparator => prompt(t(k::dialog::NEW_SEPARATOR), String::new(), Then::NewSeparator(None)),
                CollapseAll => Action::Manage(Manage::SetAllCollapsed(true)),
                ExpandAll => Action::Manage(Manage::SetAllCollapsed(false)),
                Refresh => Action::Rescan,
                CheckUpdates => Action::CheckUpdates(None),
                UpdateAll => Action::UpdateMods(None),
                Export => {
                    if ui.add(MenuItem::new(label).trailing(command.shortcut().unwrap_or_default())).clicked() {
                        ui.close();
                        export_csv(session, out);
                    }
                    return;
                }
                _ => return,
            };
            row_act(ui, out, command, false, action);
        },
    );
}

/// The row's context menu. Bulk actions use the selection when it contains the row.
pub(crate) fn row(
    ui: &mut Ui,
    session: &Session,
    selection: &Selection,
    id: ModId,
    mod_actions: &[(String, String)],
    configurable: bool,
) -> Option<Action> {
    let entry = session.mods().get(id)?;
    let ids = if selection.contains(id) { selection.ids().to_vec() } else { vec![id] };
    let menu = match entry.kind {
        ModKind::Regular => Menu::Mod,
        ModKind::Separator => Menu::Separator,
        ModKind::Foreign => Menu::Foreign,
    };
    let row = RowMenu { session, entry, ids, mod_actions };
    let mut out = Vec::new();
    let mut order = menu.items(&session.instance.config, &[]);
    for item in &mut order {
        if let ModMenuItem::Submenu { title, .. } = item
            && title == UPDATE_MENU
        {
            *title = row.update_title();
        }
    }
    render_commands(ui, menu, &order, &|command| row.visible(command, configurable), &mut |ui, command, quick| {
        row.draw(ui, command, quick, &mut out);
    });
    out.pop()
}

const fn update_rule(command: Command) -> Option<UpdateRule> {
    Some(match command {
        Command::IgnoreUpdate => UpdateRule::Ignore,
        Command::UnignoreUpdate => UpdateRule::Unignore,
        Command::PinVersion => UpdateRule::Pin,
        Command::UnpinVersion => UpdateRule::Unpin,
        _ => return None,
    })
}

struct RowMenu<'a> {
    session: &'a Session,
    entry: &'a ModEntry,
    ids: Vec<ModId>,
    mod_actions: &'a [(String, String)],
}

impl RowMenu<'_> {
    fn visible(&self, command: Command, configurable: bool) -> bool {
        use Command::*;
        let session = self.session;
        let id = self.entry.id;
        let has_nexus = !session.instance.game.nexus_domain.is_empty();

        match command {
            Actions => Menu::Actions
                .items(&session.instance.config, self.mod_actions)
                .iter()
                .any(|item| has_lua_action(item, self.mod_actions)),
            // Both only for a selection with both states.
            Enable => self.any_enabled(false),
            Disable => self.any_enabled(true),
            ReloadedSettings => configurable,
            SortSelected => self.ids.len() > 1,
            RestoreHidden => {
                self.ids.iter().any(|&id| session.files(id).is_some_and(|files| !files.hidden().is_empty()))
            }
            UpdateSelected => {
                has_nexus
                    && self.ids.iter().any(|&id| session.meta(id).is_some_and(|m| m.nexus_id.is_some() && !m.pinned))
            }
            IgnoreUpdate | UnignoreUpdate | PinVersion | UnpinVersion => {
                has_nexus
                    && update_rule(command)
                        .is_some_and(|rule| self.ids.iter().any(|&id| session.meta(id).is_some_and(|m| rule.fits(m))))
            }
            CheckSelected => {
                has_nexus && self.ids.iter().any(|&id| session.meta(id).is_some_and(|meta| meta.nexus_id.is_some()))
            }
            Website => session.meta(id).is_some_and(|meta| meta.web_page().is_some()),
            Nexus => has_nexus && session.meta(id).is_some_and(|meta| meta.nexus_id.is_some()),
            // For empty groups it would be the plain removal.
            RemoveGroup => self.group_mods() > 0,
            QueryInfo => has_nexus && crate::app::nexus_info::mod_archive(session, id).is_some(),
            _ => true,
        }
    }

    /// The update submenu names what it is for, and the version of a known update.
    fn update_title(&self) -> String {
        let [id] = self.ids[..] else {
            return tf(k::mod_menu::UPDATE_MANY, &[("n", &self.ids.len().to_string())]);
        };
        let title = submenu_title(UPDATE_MENU);
        match self.session.meta(id).filter(|m| m.update_available()) {
            Some(meta) => format!("{title} ({})", meta.newest_version),
            None => title.to_owned(),
        }
    }

    fn any_enabled(&self, enabled: bool) -> bool {
        self.ids.iter().filter_map(|&id| self.session.mods().get(id)).any(|e| e.enabled == enabled)
    }

    fn simple_action(&self, command: Command) -> Option<Action> {
        use Command::*;
        let id = self.entry.id;
        Some(match command {
            Rename | RenameSeparator => prompt(t(k::mods::RENAME_TITLE), self.entry.name.clone(), Then::Rename(id)),
            Reinstall => Action::ModTool(ModTool::Reinstall(id)),
            Remove | RemoveSeparator => {
                let what = match self.ids.as_slice() {
                    [_] => format!("`{}`", self.entry.name),
                    ids => tf(k::mods::N_MODS, &[("n", &ids.len().to_string())]),
                };
                self.remove_action(what, self.ids.clone())
            }
            RemoveGroup => {
                let ids = self.session.with_groups(&self.ids);
                let mods = self.group_mods();
                let separators = ids.len().saturating_sub(mods);
                let what = tf(
                    k::mods::N_SEPARATORS_WITH_MODS,
                    &[("separators", &separators.to_string()), ("n", &mods.to_string())],
                );
                self.remove_action(what, ids)
            }
            Backup => Action::ModTool(ModTool::Backup(id)),
            OpenFolder => Action::Manage(Manage::OpenPath(self.session.mod_dir(&self.entry.dir_name()))),
            ReloadedSettings => Action::ReloadedSettings(id),
            IgnoreUpdate | UnignoreUpdate | PinVersion | UnpinVersion => {
                Action::Manage(Manage::SetUpdateRule(self.ids.clone(), update_rule(command)?))
            }
            Information => Action::ModInfo(id),
            _ => return None,
        })
    }

    /// How many mods "Remove separator and its mods" takes, the separators not counted.
    fn group_mods(&self) -> usize {
        let mods = self.session.mods();
        let ids = self.session.with_groups(&self.ids);
        ids.iter().filter(|&&id| mods.get(id).is_some_and(|e| e.kind == ModKind::Regular)).count()
    }

    /// Ask to remove `ids`; more than one are listed below the question.
    fn remove_action(&self, what: String, ids: Vec<ModId>) -> Action {
        let names = if ids.len() > 1 {
            ids.iter().filter_map(|&id| self.session.mods().get(id)).map(|e| e.name.clone()).collect()
        } else {
            Vec::new()
        };
        Action::Open(Dialog::Remove(Remove::new(t(k::mods::REMOVE_MODS), what, names, Removal::Mods(ids))))
    }

    fn draw(&self, ui: &mut Ui, command: Command, quick: bool, out: &mut Vec<Action>) {
        use Command::*;
        let session = self.session;
        let id = self.entry.id;
        let label = command.title();
        if let Some(action) = self.simple_action(command) {
            row_act(ui, out, command, quick, action);
            return;
        }
        let action = match command {
            AllMods | AllModsCompact => {
                ui.menu_button(label, |ui| {
                    egui_glass::frost::menu(ui, |ui| {
                        if command == AllModsCompact {
                            act(
                                ui,
                                out,
                                NewSeparatorAbove.title(),
                                prompt(
                                    t(k::dialog::NEW_SEPARATOR),
                                    String::new(),
                                    Then::NewSeparator(Some((id, Side::Before))),
                                ),
                            );
                            ui.separator();
                        }
                        all_mods(ui, session, Some(id), out);
                    });
                });
                return;
            }
            Actions => {
                ui.menu_button(label, |ui| egui_glass::frost::menu(ui, |ui| self.actions(ui, out)));
                return;
            }
            NewSeparatorAbove => {
                prompt(t(k::dialog::NEW_SEPARATOR), String::new(), Then::NewSeparator(Some((id, Side::Before))))
            }
            Enable => Action::SetEnabled(self.ids.clone(), true),
            Disable => Action::SetEnabled(self.ids.clone(), false),
            SortSelected => {
                ui.menu_button(label, |ui| {
                    egui_glass::frost::menu(ui, |ui| {
                        let sort = |descending| Action::Manage(Manage::SortByName(self.ids.clone(), descending));
                        act(ui, out, t(k::mods::SORT_ASCENDING), sort(false));
                        act(ui, out, t(k::mods::SORT_DESCENDING), sort(true));
                    });
                });
                return;
            }
            SendTo => {
                send_to(ui, session, &self.ids, out);
                return;
            }
            RestoreHidden => Action::Manage(Manage::RestoreHidden(self.ids.clone())),
            CheckSelected => Action::CheckUpdates(Some(self.ids.clone())),
            UpdateSelected => Action::UpdateMods(Some(self.ids.clone())),
            Website | Nexus => {
                if let Some(url) = self.url(command) {
                    link(ui, label, &url);
                }
                return;
            }
            QueryInfo => Action::QueryNexus(id),
            InstallInside => {
                if ui.add(MenuItem::new(label)).clicked() {
                    ui.close();
                    if let Some(file) = pick_archive_in(&session.instance.downloads_dir()) {
                        out.push(Action::ModTool(ModTool::InstallNear(file, id, Side::After)));
                    }
                }
                return;
            }
            NewModInside => prompt(t(k::dialog::NEW_MOD), String::new(), Then::NewMod(Some((id, Side::After)))),
            CollapseAll => Action::Manage(Manage::SetAllCollapsed(true)),
            CollapseOthers => Action::ModTool(ModTool::CollapseOthers(id)),
            ExpandAll => Action::Manage(Manage::SetAllCollapsed(false)),
            Color => {
                let current = session.meta(id).and_then(|meta| meta.color);
                color_item(ui, id, current, out);
                return;
            }
            ResetColor => Action::Manage(Manage::SetColor(id, None)),
            _ => return,
        };
        row_act(ui, out, command, quick, action);
    }

    fn url(&self, command: Command) -> Option<String> {
        let meta = self.session.meta(self.entry.id)?;
        match command {
            Command::Website => meta.web_page().map(str::to_owned),
            Command::Nexus => {
                let domain = &self.session.instance.game.nexus_domain;
                let id = meta.nexus_id?;
                Some(format!("https://www.nexusmods.com/{domain}/mods/{id}"))
            }
            _ => None,
        }
    }

    fn actions(&self, ui: &mut Ui, out: &mut Vec<Action>) {
        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            let order = Menu::Actions.items(&self.session.instance.config, self.mod_actions);
            self.render_actions(ui, &order, out);
        });
    }

    fn render_actions(&self, ui: &mut Ui, items: &[ModMenuItem], out: &mut Vec<Action>) {
        let entries = items.iter().filter_map(|item| match item {
            ModMenuItem::Command(key) if Menu::Actions.command(key) == Some(Command::Divider) => Some(None),
            _ => has_lua_action(item, self.mod_actions).then_some(Some(item)),
        });
        grouped(ui, entries, |ui, item| match item {
            ModMenuItem::Command(key) => {
                if let Some((plugin, title)) = lua_action(self.mod_actions, key) {
                    act(ui, out, title, Action::RunLuaModCommand(plugin.clone(), title.clone(), self.entry.id));
                }
            }
            ModMenuItem::Submenu { title, items } => {
                ui.menu_button(title, |ui| egui_glass::frost::menu(ui, |ui| self.render_actions(ui, items, out)));
            }
            ModMenuItem::QuickActions { quick_actions } => self.render_actions(ui, quick_actions, out),
        });
    }
}

pub(super) fn shortcut_action(session: &Session, selection: &Selection, command: Command, out: &mut Vec<Action>) {
    use Command::*;
    match command {
        Export => {
            export_csv(session, out);
            return;
        }
        CheckUpdates => {
            if !session.instance.game.nexus_domain.is_empty() {
                out.push(Action::CheckUpdates(None));
            }
            return;
        }
        ToggleEnabled => {
            let entries: Vec<_> = selection
                .ids()
                .iter()
                .filter_map(|&id| session.mods().get(id))
                .filter(|e| e.kind == ModKind::Regular)
                .collect();
            if !entries.is_empty() {
                let enabled = !entries.iter().all(|e| e.enabled);
                out.push(Action::SetEnabled(entries.iter().map(|e| e.id).collect(), enabled));
            }
            return;
        }
        _ => {}
    }
    let Some(&id) = selection.ids().last() else { return };
    let Some(entry) = session.mods().get(id) else { return };
    let command = match (entry.kind, command) {
        (ModKind::Regular, c) => c,
        (ModKind::Separator, Rename) => RenameSeparator,
        (ModKind::Separator, Remove) => RemoveSeparator,
        (ModKind::Foreign, OpenFolder) => OpenFolder,
        _ => return,
    };
    if command != Remove && command != RemoveSeparator && selection.ids().len() != 1 {
        return;
    }
    if matches!(command, Remove | RemoveSeparator)
        && selection.ids().iter().any(|&id| session.mods().get(id).is_none_or(|e| e.kind != entry.kind))
    {
        return;
    }
    let row = RowMenu { session, entry, ids: selection.ids().to_vec(), mod_actions: &[] };
    if let Some(action) = row.simple_action(command) {
        out.push(action);
    }
}

fn has_lua_action(item: &ModMenuItem, actions: &[(String, String)]) -> bool {
    match item {
        ModMenuItem::Command(key) => lua_action(actions, key).is_some(),
        ModMenuItem::Submenu { items, .. } | ModMenuItem::QuickActions { quick_actions: items } => {
            items.iter().any(|item| has_lua_action(item, actions))
        }
    }
}

fn link(ui: &mut Ui, label: &str, url: &str) {
    if ui.add(MenuItem::new(label)).on_hover_text(url).clicked() {
        ui.close();
        let _ = open::that_detached(url);
    }
}

fn row_act(ui: &mut Ui, out: &mut Vec<Action>, command: Command, quick: bool, action: Action) {
    if let Some(icon) = command.quick_icon().filter(|_| quick) {
        let palette = egui_glass::Palette::get(ui.ctx());
        let color =
            if matches!(command, Command::Remove | Command::RemoveSeparator) { palette.danger } else { palette.text };
        let galley =
            ui.painter().layout_no_wrap(command.quick_label().to_owned(), egui::FontId::proportional(10.0), color);
        let width = (galley.size().x + 6.0).max(28.0);
        let response = ui.add(egui_glass::Button::new("").small().ghost().min_size(egui::vec2(width, 36.0)));
        let center = response.rect.center();
        let rect =
            egui::Rect::from_center_size(egui::pos2(center.x, response.rect.top() + 11.0), egui::vec2(16.0, 16.0));
        egui::Image::new(icon).tint(color).paint_at(ui, rect);
        let pos = egui::pos2(center.x - galley.size().x / 2.0, response.rect.top() + 21.0);
        ui.painter().galley(pos, galley, color);
        let response = response.on_hover_ui(egui_glass::frost::tooltip_contents(|ui| {
            ui.label(command.tooltip());
        }));
        if response.clicked() {
            out.push(action);
            ui.close();
        }
    } else {
        let mut item = MenuItem::new(command.title());
        if let Some(key) = command.shortcut() {
            item = item.trailing(key);
        }
        if ui.add(item).clicked() {
            out.push(action);
            ui.close();
        }
    }
}

/// A separator's colour before one is picked: MO2's default yellow.
const DEFAULT_COLOR: [u8; 3] = [0xff, 0xf5, 0x7a];

/// Where the picker keeps the colour being chosen, with the pass it was last shown in.
fn preview_key(id: ModId) -> egui::Id {
    egui::Id::unique(("separator_color", id))
}

/// The colour being picked for separator `id`, while its picker is open: the row shows it
/// at once, before OK writes it.
pub(crate) fn color_preview(ctx: &egui::Context, id: ModId) -> Option<[u8; 3]> {
    let (color, pass) = ctx.data(|d| d.get_temp::<(egui::Color32, u64)>(preview_key(id)))?;
    // Shown this pass or the last: a picker closed without OK leaves the saved colour.
    (ctx.cumulative_pass_nr().saturating_sub(pass) <= 1).then(|| [color.r(), color.g(), color.b()])
}

/// Show `color` on separator `id` for this pass and the next (the picker calls it each pass).
pub(crate) fn preview_color(ctx: &egui::Context, id: ModId, color: egui::Color32) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(preview_key(id), (color, pass)));
}

/// "Select color" with the current colour as a swatch; it opens the picker in a window of
/// its own (the menu closes: a picker inside a menu is cramped and closes on a stray click).
fn color_item(ui: &mut Ui, id: ModId, current: Option<[u8; 3]>, out: &mut Vec<Action>) {
    let [r, g, b] = current.unwrap_or(DEFAULT_COLOR);
    let color = egui::Color32::from_rgb(r, g, b);
    let response = ui.add(MenuItem::new(t(k::mods::SELECT_COLOR)));
    let swatch =
        egui::Rect::from_center_size(response.rect.right_center() - egui::vec2(18.0, 0.0), egui::vec2(22.0, 12.0));
    ui.painter().rect(
        swatch,
        3.0,
        color,
        egui::Stroke::new(1.0, egui::Color32::from_white_alpha(90)),
        egui::StrokeKind::Inside,
    );
    if response.clicked() {
        out.push(Action::Open(Dialog::Color { id, color }));
        ui.close();
    }
}

/// MO2's "Send to" submenu: top, bottom, a priority, a separator's group.
fn send_to(ui: &mut Ui, session: &Session, ids: &[ModId], out: &mut Vec<Action>) {
    // A multi-selection can be put in name order among itself.
    ui.menu_button(t(k::common::SEND_TO), |ui| {
        egui_glass::frost::menu(ui, |ui| {
            let send = |to| Action::Manage(Manage::SendTo(ids.to_vec(), to));
            act(ui, out, t(k::common::TOP), send(SendTo::Top));
            act(ui, out, t(k::common::BOTTOM), send(SendTo::Bottom));
            // Offered only when there is a conflict to go to.
            if session.conflict_bounds(ids).is_some() {
                act(ui, out, t(k::mods::FIRST_CONFLICT), send(SendTo::FirstConflict));
                act(ui, out, t(k::mods::LAST_CONFLICT), send(SendTo::LastConflict));
            }
            let ask = Dialog::Prompt {
                title: t(k::mods::SET_PRIORITY),
                text: String::new(),
                then: Then::Priority(ids.to_vec()),
            };
            act(ui, out, t(k::mods::PRIORITY), Action::Open(ask));
            ui.menu_button(t(k::mods::SEPARATOR), |ui| {
                egui_glass::frost::menu(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        for sep in session.mods().entries().iter().filter(|e| e.kind == ModKind::Separator) {
                            act(ui, out, &sep.name, send(SendTo::Separator(sep.id)));
                        }
                    });
                });
            });
        });
    });
}
