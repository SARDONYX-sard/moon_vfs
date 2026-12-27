//! Stable command IDs and the built-in order for each MOD menu.

use moon_core::{InstanceConfig, ModMenuItem};
use moon_i18n::{Key, k, t};

/// Titles of the built-in submenus: stored in a customized layout, shown in the UI's language.
const MORE_MENU: &str = "@more";
pub(in crate::ui) const UPDATE_MENU: &str = "@update";

/// The title of a submenu as shown; one the user typed is itself.
pub(in crate::ui) fn submenu_title(title: &str) -> &str {
    match title {
        MORE_MENU => t(k::mod_menu::MORE),
        UPDATE_MENU => t(k::mod_menu::UPDATE),
        typed => typed,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Menu {
    #[default]
    Mod,
    Separator,
    Foreign,
    Overwrite,
    AllMods,
    RowAllMods,
    Actions,
}

impl Menu {
    pub(crate) const ALL: [Self; 7] =
        [Self::Mod, Self::Separator, Self::Foreign, Self::Overwrite, Self::AllMods, Self::RowAllMods, Self::Actions];

    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Mod => "mod",
            Self::Separator => "separator",
            Self::Foreign => "foreign",
            Self::Overwrite => "overwrite",
            Self::AllMods => "all_mods",
            Self::RowAllMods => "row_all_mods",
            Self::Actions => "actions",
        }
    }

    pub(crate) fn title(self) -> &'static str {
        t(match self {
            Self::Mod => k::mod_menu::MOD_ROW,
            Self::Separator => k::mod_menu::SEPARATOR_ROW,
            Self::Foreign => k::mod_menu::FOREIGN_ROW,
            Self::Overwrite => k::mods::OVERWRITE,
            Self::AllMods => k::mods::LIST_OPTIONS,
            Self::RowAllMods => k::mod_menu::ROW_ALL_MODS,
            Self::Actions => k::mods::ACTIONS,
        })
    }

    pub(crate) fn items(self, config: &InstanceConfig, actions: &[(String, String)]) -> Vec<ModMenuItem> {
        if let Some(items) = config.mod_menu_layout(self.key()) {
            let mut items = items.to_vec();
            if matches!(self, Self::AllMods | Self::RowAllMods) {
                remove_obsolete_commands(self, &mut items);
            }
            return items;
        }

        if self == Self::Actions {
            return actions
                .iter()
                .filter(|(id, _)| config.mod_action_visible(id))
                .map(|(id, _)| ModMenuItem::command(lua_key(id)))
                .collect();
        }

        self.default_items(config.compact_mod_menu)
    }

    pub(crate) fn default_items(self, compact: bool) -> Vec<ModMenuItem> {
        // One menu for both presets: a flat list of every command is too long to read.
        if self == Self::Mod {
            use Command::*;
            let commands = |list: &[Command]| list.iter().map(|c| ModMenuItem::command(c.key())).collect::<Vec<_>>();
            let mut items = commands(&[
                AllModsCompact,
                Actions,
                Divider,
                ReloadedSettings,
                Enable,
                Disable,
                SortSelected,
                SendTo,
                RestoreHidden,
                Divider,
            ]);
            items.push(ModMenuItem::Submenu {
                title: UPDATE_MENU.into(),
                items: commands(&[
                    CheckSelected,
                    UpdateSelected,
                    IgnoreUpdate,
                    UnignoreUpdate,
                    PinVersion,
                    UnpinVersion,
                    Divider,
                    QueryInfo,
                ]),
            });
            items.extend(commands(&[Nexus, Website, Divider]));
            items.push(ModMenuItem::QuickActions {
                quick_actions: commands(&[OpenFolder, Rename, Reinstall, Backup, Information, Remove]),
            });
            return items;
        }
        if self == Self::Separator && compact {
            use Command::*;
            let command = |c: Command| ModMenuItem::command(c.key());
            return vec![
                command(AllModsCompact),
                command(InstallInside),
                command(NewModInside),
                command(Divider),
                command(SortSelected),
                command(SendTo),
                command(Divider),
                command(Color),
                ModMenuItem::Submenu {
                    title: MORE_MENU.into(),
                    items: [CollapseAll, CollapseOthers, ExpandAll, ResetColor].into_iter().map(command).collect(),
                },
                command(Divider),
                command(RemoveGroup),
                command(Divider),
                ModMenuItem::QuickActions {
                    quick_actions: [RenameSeparator, RemoveSeparator].into_iter().map(command).collect(),
                },
            ];
        }
        self.defaults()
            .iter()
            .filter(|&&command| {
                !(compact
                    && self == Self::RowAllMods
                    && matches!(command, Command::CheckUpdates | Command::UpdateAll | Command::Export))
            })
            // "Create separator above" is in the "All mods" submenu, as in MO2.
            .filter(|&&command| command != Command::NewSeparatorAbove)
            .map(|&command| {
                let nested = command == Command::AllMods && self.has_nested_separator();
                ModMenuItem::command(if nested { Command::AllModsCompact } else { command }.key())
            })
            .collect()
    }

    /// The row menus whose "All mods" can hold "Create separator above".
    const fn has_nested_separator(self) -> bool {
        matches!(self, Self::Mod | Self::Separator | Self::Foreign)
    }

    pub(crate) fn command(self, key: &str) -> Option<Command> {
        if self.has_nested_separator() && key == Command::AllModsCompact.key() {
            return Some(Command::AllModsCompact);
        }
        if key == Command::Divider.key() {
            return Some(Command::Divider);
        }
        self.defaults().iter().copied().find(|command| command.key() == key)
    }

    pub(crate) fn item_title<'a>(self, key: &'a str, actions: &'a [(String, String)]) -> &'a str {
        if let Some(command) = self.command(key) {
            return command.title();
        }

        lua_id(key).map_or(key, |id| lua_action(actions, key).map_or(id, |(_, title)| title.as_str()))
    }

    pub(crate) fn catalog(self, actions: &[(String, String)]) -> Vec<String> {
        let mut keys = vec![Command::Divider.key().to_owned()];
        keys.extend(self.defaults().iter().filter(|&&c| c != Command::Divider).map(|c| c.key().to_owned()));
        if self.has_nested_separator() {
            keys.push(Command::AllModsCompact.key().to_owned());
        }
        if self == Self::Actions {
            keys.extend(actions.iter().map(|(id, _)| lua_key(id)));
        }
        keys
    }

    fn defaults(self) -> &'static [Command] {
        use Command::*;

        match self {
            Self::Mod => &[
                AllMods,
                NewSeparatorAbove,
                Divider,
                Actions,
                Divider,
                Enable,
                Disable,
                Divider,
                SortSelected,
                SendTo,
                Divider,
                Rename,
                Reinstall,
                Remove,
                Backup,
                RestoreHidden,
                Divider,
                OpenFolder,
                ReloadedSettings,
                Information,
                CheckSelected,
                UpdateSelected,
                IgnoreUpdate,
                UnignoreUpdate,
                PinVersion,
                UnpinVersion,
                Website,
                Nexus,
                QueryInfo,
            ],
            Self::Separator => &[
                AllMods,
                NewSeparatorAbove,
                Divider,
                InstallInside,
                NewModInside,
                Divider,
                CollapseAll,
                CollapseOthers,
                ExpandAll,
                Divider,
                RenameSeparator,
                RemoveSeparator,
                RemoveGroup,
                Divider,
                SortSelected,
                SendTo,
                Divider,
                Color,
                ResetColor,
            ],
            Self::Foreign => &[AllMods, NewSeparatorAbove, Divider, SortSelected, SendTo, Divider, OpenFolder],
            Self::Overwrite => &[OpenFolder, Divider, NewModFromOverwrite, MoveOverwrite, Divider, ClearOverwrite],
            Self::AllMods => {
                &[Install, NewMod, NewSeparator, Divider, CollapseAll, ExpandAll, Divider, UpdateAll, Export]
            }
            Self::RowAllMods => &[
                InstallAbove,
                InstallBelow,
                NewModAbove,
                Divider,
                CollapseAll,
                ExpandAll,
                Divider,
                Refresh,
                CheckUpdates,
                UpdateAll,
                Export,
            ],
            Self::Actions => &[],
        }
    }
}

fn remove_obsolete_commands(menu: Menu, items: &mut Vec<ModMenuItem>) {
    items.retain_mut(|item| match item {
        ModMenuItem::Command(key) => {
            !matches!(key.as_str(), "enable_all" | "disable_all")
                && !(menu == Menu::AllMods && matches!(key.as_str(), "refresh" | "check_updates"))
        }
        ModMenuItem::Submenu { items, .. } | ModMenuItem::QuickActions { quick_actions: items } => {
            remove_obsolete_commands(menu, items);
            true
        }
    });
}

impl Command {
    pub(in crate::ui) const SHORTCUTS: &'static [(Self, egui::Modifiers, egui::Key, &'static str)] = &[
        (Self::OpenFolder, egui::Modifiers::CTRL, egui::Key::Enter, "Ctrl+Enter"),
        (Self::Rename, egui::Modifiers::NONE, egui::Key::F2, "F2"),
        (Self::Reinstall, egui::Modifiers::CTRL, egui::Key::R, "Ctrl+R"),
        (Self::Backup, egui::Modifiers { shift: true, ..egui::Modifiers::CTRL }, egui::Key::B, "Ctrl+Shift+B"),
        (Self::Information, egui::Modifiers::ALT, egui::Key::Enter, "Alt+Enter"),
        (Self::Remove, egui::Modifiers::NONE, egui::Key::Delete, "Delete"),
        (Self::Export, egui::Modifiers { shift: true, ..egui::Modifiers::CTRL }, egui::Key::E, "Ctrl+Shift+E"),
        (Self::CheckUpdates, egui::Modifiers { shift: true, ..egui::Modifiers::CTRL }, egui::Key::U, "Ctrl+Shift+U"),
        (Self::ToggleEnabled, egui::Modifiers::NONE, egui::Key::Space, "Space"),
    ];

    pub(in crate::ui) fn shortcut(self) -> Option<&'static str> {
        let command = match self {
            Self::RenameSeparator => Self::Rename,
            Self::RemoveSeparator => Self::Remove,
            _ => self,
        };
        Self::SHORTCUTS.iter().find(|(c, ..)| *c == command).map(|(_, _, _, label)| *label)
    }

    pub(in crate::ui) fn tooltip(self) -> String {
        self.shortcut().map_or_else(|| self.title().to_owned(), |key| format!("{} ({key})", self.title()))
    }

    pub(super) fn quick_label(self) -> &'static str {
        t(match self {
            Self::OpenFolder => k::mod_menu::QUICK_OPEN,
            Self::Rename | Self::RenameSeparator => k::mod_menu::QUICK_RENAME,
            Self::Reinstall => k::mod_menu::QUICK_REINSTALL,
            Self::Backup => k::mod_menu::QUICK_BACKUP,
            Self::Information => k::mod_menu::QUICK_INFO,
            Self::Remove | Self::RemoveSeparator => k::mod_menu::QUICK_REMOVE,
            _ => return self.title(),
        })
    }

    pub(super) fn quick_icon(self) -> Option<egui::ImageSource<'static>> {
        Some(match self {
            Self::OpenFolder => egui::include_image!("../../../../../assets/icons/quick_folder.svg"),
            Self::Rename | Self::RenameSeparator => {
                egui::include_image!("../../../../../assets/icons/quick_rename.svg")
            }
            Self::Reinstall => egui::include_image!("../../../../../assets/icons/quick_reinstall.svg"),
            Self::Backup => egui::include_image!("../../../../../assets/icons/quick_backup.svg"),
            Self::Information => egui::include_image!("../../../../../assets/icons/quick_info.svg"),
            Self::Remove | Self::RemoveSeparator => {
                egui::include_image!("../../../../../assets/icons/quick_remove.svg")
            }
            _ => return None,
        })
    }
}

pub(super) fn lua_id(key: &str) -> Option<&str> {
    key.strip_prefix("lua:")
}

fn lua_key(id: &str) -> String {
    format!("lua:{id}")
}

pub(super) fn lua_action<'a>(actions: &'a [(String, String)], key: &str) -> Option<&'a (String, String)> {
    let id = lua_id(key)?;
    actions.iter().find(|(plugin, _)| plugin == id)
}

macro_rules! commands {
    ($($name:ident => $key:literal, $title:path;)+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(in crate::ui) enum Command { $($name,)+ }

        impl Command {
            const fn key(self) -> &'static str {
                match self { $(Self::$name => $key,)+ }
            }

            pub(in crate::ui) fn title(self) -> &'static str {
                let key: Key = match self { $(Self::$name => $title,)+ };
                t(key)
            }
        }
    };
}

commands! {
    ToggleEnabled => "toggle_enabled", k::mod_menu::TOGGLE_ENABLED;
    Divider => "divider", k::mod_menu::DIVIDER;
    AllMods => "all_mods", k::mods::ALL_MODS;
    AllModsCompact => "all_mods_compact", k::mods::ALL_MODS;
    Actions => "actions", k::mods::ACTIONS;
    NewSeparatorAbove => "new_separator_above", k::mods::CREATE_SEPARATOR_ABOVE;
    Enable => "enable", k::common::ENABLE_SELECTED;
    Disable => "disable", k::common::DISABLE_SELECTED;
    SortSelected => "sort_selected", k::mods::SORT_SELECTED;
    SendTo => "send_to", k::common::SEND_TO;
    Rename => "rename", k::mods::RENAME_MOD;
    Reinstall => "reinstall", k::mods::REINSTALL_MOD;
    Remove => "remove", k::mods::REMOVE_MOD;
    Backup => "backup", k::mods::CREATE_BACKUP;
    RestoreHidden => "restore_hidden", k::mods::RESTORE_HIDDEN_FILES;
    OpenFolder => "open_folder", k::mods::OPEN_IN_EXPLORER;
    ReloadedSettings => "reloaded_settings", k::mods::RELOADED_SETTINGS;
    Information => "information", k::mods::INFORMATION;
    CheckSelected => "check_selected", k::mods::CHECK_UPDATE_SELECTED;
    UpdateSelected => "update_selected", k::mods::UPDATE_SELECTED;
    IgnoreUpdate => "ignore_update", k::mods::IGNORE_UPDATE;
    UnignoreUpdate => "unignore_update", k::mods::UNIGNORE_UPDATE;
    PinVersion => "pin_version", k::mods::PIN_VERSION;
    UnpinVersion => "unpin_version", k::mods::UNPIN_VERSION;
    Website => "website", k::mods::VISIT_WEB_PAGE;
    Nexus => "nexus", k::mods::VISIT_ON_NEXUS;
    QueryInfo => "query_info", k::nexus::QUERY_INFO;
    InstallInside => "install_inside", k::mods::INSTALL_MOD_INSIDE;
    NewModInside => "new_mod_inside", k::mods::CREATE_EMPTY_MOD_INSIDE;
    CollapseAll => "collapse_all", k::mods::COLLAPSE_ALL;
    CollapseOthers => "collapse_others", k::mods::COLLAPSE_OTHERS;
    ExpandAll => "expand_all", k::mods::EXPAND_ALL;
    RenameSeparator => "rename_separator", k::mods::RENAME_SEPARATOR;
    RemoveSeparator => "remove_separator", k::mods::REMOVE_SEPARATOR;
    RemoveGroup => "remove_group", k::mods::REMOVE_GROUP;
    Color => "color", k::mods::SELECT_COLOR;
    ResetColor => "reset_color", k::mods::RESET_COLOR;
    Install => "install", k::mods::INSTALL_MOD_ELLIPSIS;
    InstallAbove => "install_above", k::mods::INSTALL_MOD_ABOVE;
    InstallBelow => "install_below", k::mods::INSTALL_MOD_BELOW;
    NewMod => "new_mod", k::menu::tools::NEW_MOD;
    NewModAbove => "new_mod_above", k::mods::CREATE_EMPTY_MOD_ABOVE;
    NewSeparator => "new_separator", k::menu::tools::NEW_SEPARATOR;
    Refresh => "refresh", k::common::REFRESH;
    CheckUpdates => "check_updates", k::mods::CHECK_UPDATES;
    UpdateAll => "update_all", k::mods::UPDATE_ALL;
    Export => "export", k::mods::EXPORT_TO_CSV;
    NewModFromOverwrite => "new_mod_from_overwrite", k::mods::CREATE_MOD_FROM_OVERWRITE_MENU;
    MoveOverwrite => "move_overwrite", k::mods::MOVE_OVERWRITE_TO_MOD;
    ClearOverwrite => "clear_overwrite", k::mods::CLEAR_OVERWRITE_MENU;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_menu_keeps_csv_in_both_modes_and_drops_old_refresh_commands() {
        let menu = Menu::AllMods;
        for compact in [false, true] {
            let items = menu.default_items(compact);
            assert!(items.contains(&ModMenuItem::command("export")));
            assert!(!items.contains(&ModMenuItem::command("refresh")));
            assert!(!items.contains(&ModMenuItem::command("check_updates")));
        }
        let config: InstanceConfig = serde_json::from_str(
            r#"{
            "game":"example","game_dir":"game",
            "mod_menu_layouts":{"all_mods":["refresh","enable_all","export","disable_all","check_updates"],
                                "row_all_mods":["enable_all","install_above","disable_all"]}
        }"#,
        )
        .unwrap();
        assert_eq!(menu.items(&config, &[]), [ModMenuItem::command("export")]);
        assert_eq!(Menu::RowAllMods.items(&config, &[]), [ModMenuItem::command("install_above")]);
    }

    #[test]
    fn compact_default_keeps_every_command_and_legacy_layout() {
        fn flatten(items: &[ModMenuItem], keys: &mut Vec<String>) {
            for item in items {
                match item {
                    ModMenuItem::Command(key) if key == "all_mods_compact" => {
                        keys.extend(["all_mods".to_owned(), "new_separator_above".to_owned()]);
                    }
                    ModMenuItem::Command(key) if key != "divider" => keys.push(key.clone()),
                    ModMenuItem::Command(_) => {}
                    ModMenuItem::Submenu { items, .. } | ModMenuItem::QuickActions { quick_actions: items } => {
                        flatten(items, keys);
                    }
                }
            }
        }
        let legacy: InstanceConfig = serde_json::from_str(r#"{"game":"example","game_dir":"game"}"#).unwrap();
        let fresh = InstanceConfig::new("example", "game");
        assert!(!legacy.compact_mod_menu);
        assert!(fresh.compact_mod_menu);
        for menu in [Menu::Mod, Menu::Separator] {
            let classic = menu.items(&legacy, &[]);
            let compact = menu.items(&fresh, &[]);
            if matches!(menu, Menu::Mod) {
                for items in [&classic, &compact] {
                    assert!(
                        items.iter().any(|item| matches!(item, ModMenuItem::Command(key) if key == "restore_hidden"))
                    );
                }
            }
            assert!(matches!(compact.last(), Some(ModMenuItem::QuickActions { .. })));
            let mut a = Vec::new();
            let mut b = Vec::new();
            flatten(&classic, &mut a);
            flatten(&compact, &mut b);
            a.sort();
            b.sort();
            assert_eq!(a, b);
            let encoded = serde_json::to_string(&compact).unwrap();
            assert_eq!(serde_json::from_str::<Vec<ModMenuItem>>(&encoded).unwrap(), compact);
        }
    }

    #[test]
    fn the_mod_menu_is_short_and_leaves_out_no_command() {
        fn commands<'a>(items: &'a [ModMenuItem], out: &mut Vec<&'a str>) {
            for item in items {
                match item {
                    ModMenuItem::Command(key) => out.push(key),
                    ModMenuItem::Submenu { items, .. } | ModMenuItem::QuickActions { quick_actions: items } => {
                        commands(items, out);
                    }
                }
            }
        }
        for menu in [Menu::Mod, Menu::Separator, Menu::Foreign] {
            let items = menu.default_items(false);
            let mut keys = Vec::new();
            commands(&items, &mut keys);
            assert!(keys.iter().all(|key| menu.command(key).is_some()));
            // These two are what "All mods" with the separator command is made of.
            let nested = [Command::AllMods, Command::NewSeparatorAbove];
            for command in menu.defaults().iter().filter(|c| !nested.contains(c)) {
                assert!(keys.contains(&command.key()), "{menu:?}: {command:?}");
            }
            assert!(keys.contains(&"all_mods_compact") && !keys.contains(&"new_separator_above"));
        }
        let items = Menu::Mod.default_items(false);
        assert_eq!(items, Menu::Mod.default_items(true));
        // Opening the page is used too often for a submenu.
        assert!(items.contains(&ModMenuItem::command("nexus")));
    }

    #[test]
    fn custom_order_and_action_visibility_take_precedence_over_defaults() {
        let config: InstanceConfig = serde_json::from_str(
            r#"{
            "game": "example",
            "game_dir": "game",
            "hidden_mod_actions": ["first"],
            "mod_menu_layouts": {"mod": ["information", "divider", "open_folder"]}
        }"#,
        )
        .unwrap();
        let actions = [("first".to_owned(), "First".to_owned()), ("second".to_owned(), "Second".to_owned())];

        assert_eq!(
            Menu::Mod.items(&config, &actions),
            [ModMenuItem::command("information"), ModMenuItem::command("divider"), ModMenuItem::command("open_folder")]
        );
        assert_eq!(Menu::Actions.items(&config, &actions), [ModMenuItem::command("lua:second")]);
        assert_eq!(Menu::Actions.catalog(&actions), ["divider", "lua:first", "lua:second"]);
        assert_eq!(Menu::Foreign.command("remove"), None);
    }
}
