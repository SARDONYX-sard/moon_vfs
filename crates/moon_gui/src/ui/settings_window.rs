//! The settings window: look, window chrome and how games are launched.

use crate::ui::Switch;
use egui::{ComboBox, RichText, Slider, Ui};
use egui_glass::{Backdrop, Palette, WindowControls, widgets};
use moon_deploy::link::LinkMode;
use moon_i18n::{k, t, tf};

use crate::{
    app::{Action, App},
    settings::{BackendChoice, GuiSettings, ModDoubleClick},
    ui::paths_form::PathsForm,
};

/// Stable indices used by menu shortcuts, independent of the visual grouping.
pub(crate) mod tab {
    pub(crate) const GENERAL: usize = 0;
    pub(crate) const THEME: usize = 1;
    pub(crate) const PATHS: usize = 2;
    pub(crate) const GAME: usize = 3;
    pub(crate) const NEXUS: usize = 4;
    pub(crate) const WORKAROUNDS: usize = 5;
    pub(crate) const PLUGINS: usize = 6;
    pub(crate) const MOD_MENU: usize = 7;
    use moon_i18n::{Key, k};

    pub(super) const TITLES: [Key; 8] = [
        k::common::GENERAL,
        k::settings::THEME,
        k::settings::PATHS_TAB,
        k::settings::GAME_TAB,
        k::settings::NEXUS_TAB,
        k::settings::WORKAROUNDS,
        k::plugins::TAB,
        k::mod_menu::TAB,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    Global,
    Game,
    Instance,
}

impl Scope {
    const GROUPS: [(Self, &'static [usize]); 3] = [
        (Self::Global, &[tab::GENERAL, tab::THEME, tab::NEXUS, tab::WORKAROUNDS, tab::PLUGINS]),
        (Self::Game, &[tab::GAME]),
        (Self::Instance, &[tab::PATHS, tab::MOD_MENU]),
    ];

    fn title(self) -> &'static str {
        t(match self {
            Self::Global => k::settings::SCOPE_GLOBAL,
            Self::Game => k::settings::SCOPE_GAME,
            Self::Instance => k::settings::SCOPE_INSTANCE,
        })
    }

    fn target(self, session: Option<&moon_core::Session>) -> String {
        match (self, session) {
            (Self::Global, _) => t(k::settings::TARGET_GLOBAL).to_owned(),
            (Self::Game, Some(s)) => tf(k::settings::TARGET_GAME, &[("name", &s.instance.game.name)]),
            (Self::Instance, Some(s)) => tf(k::settings::TARGET_INSTANCE, &[("name", s.instance.name())]),
            (_, None) => t(k::settings::TARGET_MISSING).to_owned(),
        }
    }
}

fn navigation(ui: &mut Ui, selected: &mut usize, session: Option<&moon_core::Session>) {
    let p = Palette::get(ui.ctx());
    let mut scope = Scope::Global;
    ui.scope(|ui| {
        let mut bar = egui::style::ScrollStyle::solid();
        bar.bar_width = 4.0;
        bar.bar_inner_margin = 2.0;
        bar.bar_outer_margin = 0.0;
        ui.spacing_mut().scroll = bar;
        egui::ScrollArea::horizontal().id_salt("settings_tabs").show(ui, |ui| {
            ui.horizontal(|ui| {
                for (group, tabs) in Scope::GROUPS {
                    if group != Scope::Global {
                        ui.separator();
                    }
                    ui.vertical(|ui| {
                        ui.label(RichText::new(group.title()).small().strong().color(p.text2));
                        let items: Vec<_> = tabs.iter().map(|&i| (i, t(tab::TITLES[i]))).collect();
                        widgets::tabs(ui, "settings_tabs", selected, &items);
                        if tabs.contains(selected) {
                            scope = group;
                        }
                    });
                }
            });
        });
    });
    ui.add_space(4.0);
    ui.label(RichText::new(scope.target(session)).color(p.accent).strong());
    ui.separator();
}

impl App {
    pub(crate) fn open_settings(&mut self, tab: usize) {
        self.show_settings = true;
        self.settings_tab = tab;
        // Read again from the instance: it may have changed since the window was last open.
        self.paths_form = None;
        self.game_form = None;
        self.nexus.handler = None; // MO2 or Vortex may have taken the links since
    }

    pub(super) fn settings_window(&mut self) {
        if !self.show_settings {
            return;
        }
        // Read the theme folder once per opening, not every frame.
        if self.theme_names.is_empty() {
            self.theme_names = crate::ui::theme_list::list(&self.home.themes_dir());
            self.language_names = moon_i18n::languages(&self.locale_dirs());
        }
        let before = self.settings.clone();
        let mut open = true;
        let mut paths_action = None;
        let mut export = false;
        let mut edit_theme = false;
        // A handle of its own: the tabs borrow `self` mutably.
        let ctx = self.ctx.clone();
        let settings = egui_glass::GlassWindow::new("settings", t(k::settings::SETTINGS)).modal(0.8);
        settings.show(&ctx, &mut open, |ui| {
            navigation(ui, &mut self.settings_tab, self.session.as_ref());
            egui::ScrollArea::vertical().id_salt(("settings_body", self.settings_tab)).auto_shrink(false).show(
                ui,
                |ui| match self.settings_tab {
                    tab::GENERAL => {
                        export = general(ui, &mut self.settings, &self.language_names);
                        self.data_section(ui);
                    }
                    tab::THEME => edit_theme = look(ui, &mut self.settings, &self.theme_names),
                    tab::PATHS => paths_action = self.paths_tab(ui),
                    tab::GAME => self.game_tab(ui),
                    tab::NEXUS => self.nexus_tab(ui),
                    tab::WORKAROUNDS => launch(ui, &mut self.settings),
                    tab::PLUGINS => self.lua_tab(ui),
                    tab::MOD_MENU => self.mod_menu_tab(ui),
                    _ => {}
                },
            );
        });
        if export {
            self.export_translation();
        }
        if edit_theme {
            self.open_theme_editor();
        }
        if self.settings != before {
            self.actions.push(Action::SaveSettings);
        }
        if let Some(action) = paths_action {
            if matches!(action, Action::SaveAndImport(_) | Action::ImportFromLoader) {
                open = false;
            }
            self.actions.push(action);
            self.paths_first_run = false;
        }
        if !open {
            self.show_settings = false;
            self.theme_names.clear();
            self.paths_form = None;
            self.game_form = None;
            self.paths_first_run = false;
        }
    }

    /// Write `<home>/locales/custom.json` (English, a translator's start) and switch to it. An
    /// existing file is kept: it may hold hours of translation.
    fn export_translation(&mut self) {
        let dir = self.home.root().join(crate::app::LOCALES_DIR);
        let path = dir.join("custom.json");
        if !path.exists()
            && let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, moon_i18n::ENGLISH_JSON))
        {
            self.error(format!("{}: {e}", path.display()));
            return;
        }
        self.language_names = moon_i18n::languages(&self.locale_dirs());
        "custom".clone_into(&mut self.settings.language);
        self.info(tf(k::settings::TRANSLATION_EXPORTED, &[("path", &path.display().to_string())]));
        self.actions.push(Action::Manage(crate::app::Manage::Reveal(path)));
    }

    /// MO2's Paths tab, for the open instance. Returns the requested save or import.
    fn paths_tab(&mut self, ui: &mut Ui) -> Option<Action> {
        let session = self.session.as_ref()?;
        let p = Palette::get(ui.ctx());
        if self.paths_first_run {
            ui.label(
                RichText::new(
                    "This instance has no data folders yet. Choose where mods, downloads and profiles go \
                     (any drive); they are created when first used.",
                )
                .color(p.accent),
            );
            ui.add_space(4.0);
        }
        let form = self.paths_form.get_or_insert_with(|| {
            let (config, game) = (&session.instance.config, &session.instance.game);
            let form = PathsForm::new(config);
            match (game.reloaded, game.flagrum) {
                (true, _) => form.with_loader("Reloaded-II", config),
                (_, true) => form.with_loader("Flagrum", config),
                _ => form,
            }
        });
        let import = form.ui(ui, session.instance.dir());
        ui.add_space(8.0);
        let mut config = session.instance.config.clone();
        form.apply(&mut config);
        let changed = config != session.instance.config;
        if import {
            return Some(if changed { Action::SaveAndImport(Box::new(config)) } else { Action::ImportFromLoader });
        }
        let (apply, revert) = ui
            .horizontal(|ui| {
                let apply = ui.add_enabled(changed, egui_glass::Button::new(t(k::settings::APPLY)).primary()).clicked();
                let revert = ui.add_enabled(changed, egui_glass::Button::new(t(k::settings::REVERT)).ghost()).clicked();
                ui.label(RichText::new(t(k::settings::APPLYING_REOPENS_THE_INSTANCE)).small().color(p.text3));
                (apply, revert)
            })
            .inner;
        if revert {
            self.paths_form = None;
        }
        apply.then(|| Action::SaveInstance(Box::new(config)))
    }
}

/// The Theme tab; returns whether "Edit theme…" was clicked.
fn look(ui: &mut Ui, s: &mut GuiSettings, themes: &crate::ui::theme_list::Themes) -> bool {
    widgets::section_label(ui, t(k::settings::APPEARANCE));
    let mut edit = false;
    ui.horizontal(|ui| {
        let shown = crate::ui::theme_list::label(themes, &s.theme);
        ComboBox::from_label(t(k::settings::THEME)).selected_text(shown).show_ui(
            ui,
            egui_glass::frost::menu_contents(|ui| {
                if let Some(name) = crate::ui::theme_list::entries(ui, themes, &s.theme) {
                    s.theme = name;
                }
            }),
        );
        edit = ui.add(egui_glass::Button::new(t(k::theme_editor::TITLE_BUTTON)).small()).clicked();
    });
    ComboBox::from_label(t(k::settings::BACKDROP)).selected_text(backdrop_label(s.backdrop)).show_ui(
        ui,
        egui_glass::frost::menu_contents(|ui| {
            for b in Backdrop::ALL {
                ui.selectable_value(&mut s.backdrop, b, backdrop_label(b));
            }
        }),
    );
    ui.add(Slider::new(&mut s.glass_opacity, 0.0..=2.0).text(t(k::settings::GLASS_OPACITY)));
    let stripe = Slider::new(&mut s.list_stripe, 0.0..=super::list_style::STRIPE_MAX);
    ui.add(stripe.step_by(0.5).suffix(" %").text(t(k::settings::LIST_STRIPE)));
    ui.horizontal(|ui| {
        ui.label(moon_i18n::t(k::settings::SIZE));
        let titles = crate::settings::UI_SCALES.map(|(name, _)| t(name));
        let mut at = crate::settings::UI_SCALES.iter().position(|(_, v)| (*v - s.ui_scale).abs() < 0.01).unwrap_or(1);
        if widgets::segmented(ui, "ui_scale", &mut at, &titles, false).changed() {
            s.ui_scale = crate::settings::UI_SCALES[at].1;
        }
    });
    background(ui, s);
    edit
}

/// A picture over the window's background, as in xbolt.
fn background(ui: &mut Ui, s: &mut GuiSettings) {
    widgets::section_label(ui, t(k::settings::BACKGROUND_IMAGE));
    ui.horizontal(|ui| {
        egui_glass::widgets::checkbox(ui, &mut s.background_enabled, t(k::settings::SHOW_BACKGROUND_IMAGE));
        ui.add_enabled(
            s.background_enabled,
            egui::TextEdit::singleline(&mut s.background_image)
                .desired_width(270.0)
                .hint_text(t(k::settings::NO_IMAGE)),
        );
        if ui.add(egui_glass::Button::new(t(k::install::BROWSE)).small()).clicked()
            && let Some(path) =
                rfd::FileDialog::new().add_filter("image", &["png", "jpg", "jpeg", "bmp", "gif"]).pick_file()
        {
            s.background_image = path.display().to_string();
            s.background_enabled = true;
        }
        if !s.background_image.is_empty() && ui.add(egui_glass::Button::new("✕").small().ghost()).clicked() {
            s.background_image.clear();
        }
    });
    ui.add_enabled(
        s.background_enabled,
        Slider::new(&mut s.background_opacity, 0.0..=1.0).fixed_decimals(2).text(t(k::settings::OPACITY)),
    );
}

/// These preferences apply across games, even when no instance is open.
fn follow_files(ui: &mut Ui, selected: &mut Vec<String>) {
    let sources = [("data", k::tree::TAB_DATA), ("saves", k::saves::TITLE), ("archives", k::archives::TAB)];
    ui.horizontal_wrapped(|ui| {
        let count = sources.iter().filter(|(id, _)| selected.iter().any(|s| s == id)).count();
        let mut all = count == sources.len();
        let partial = count > 0 && !all;
        if ui.add(egui::Checkbox::new(&mut all, t(k::settings::FOLLOW_FILES)).indeterminate(partial)).changed() {
            selected.retain(|s| !sources.iter().any(|(id, _)| s == id));
            if all {
                selected.extend(sources.iter().map(|(id, _)| (*id).to_owned()));
            }
        }
        ui.separator();
        ui.weak(t(k::settings::FOLLOW_SOURCES));
        for (id, title) in sources {
            let mut on = selected.iter().any(|s| s == id);
            if ui.checkbox(&mut on, t(title)).changed() {
                if on {
                    selected.push(id.to_owned());
                } else {
                    selected.retain(|s| s != id);
                }
            }
        }
    });
}

/// Returns whether the translation file is to be exported.
fn general(ui: &mut Ui, s: &mut GuiSettings, languages: &[String]) -> bool {
    let p = Palette::get(ui.ctx());
    widgets::section_label(ui, t(k::settings::LANGUAGE_HEADING));
    let shown = if s.language == "system" { moon_i18n::t(k::settings::LANGUAGE_SYSTEM) } else { s.language.as_str() };
    ComboBox::from_label(moon_i18n::t(k::settings::LANGUAGE)).selected_text(shown).show_ui(
        ui,
        egui_glass::frost::menu_contents(|ui| {
            ui.selectable_value(&mut s.language, "system".to_owned(), moon_i18n::t(k::settings::LANGUAGE_SYSTEM));
            for lang in languages {
                ui.selectable_value(&mut s.language, lang.clone(), lang.as_str());
            }
        }),
    );
    ui.add(Switch::new(&mut s.auto_translate, t(k::settings::AUTO_TRANSLATE)));
    let export = ui
        .add(egui_glass::Button::new(t(k::settings::EXPORT_TRANSLATION)).small().ghost())
        .on_hover_text(t(k::settings::EXPORT_TRANSLATION_HINT))
        .clicked();
    ui.separator();
    widgets::section_label(ui, t(k::settings::LIST_CONTROLS));
    ui.add(Switch::new(&mut s.vim_navigation, t(k::settings::VIM_NAVIGATION)));
    let choices = [
        (ModDoubleClick::Information, k::mod_info::MOD_INFORMATION),
        (ModDoubleClick::OpenFolder, k::tree::OPEN_FOLDER),
        (ModDoubleClick::ToggleEnabled, k::mod_menu::TOGGLE_ENABLED),
        (ModDoubleClick::Nothing, k::settings::NO_ACTION),
    ];
    for (label, value) in
        [(k::settings::MOD_DOUBLE_CLICK, &mut s.mod_double_click), (k::settings::MOD_ALT_CLICK, &mut s.mod_alt_click)]
    {
        let selected = choices.iter().find(|(action, _)| action == value).map_or("", |(_, key)| t(*key));
        ComboBox::from_label(t(label)).width(200.0).selected_text(selected).show_ui(
            ui,
            egui_glass::frost::menu_contents(|ui| {
                for (action, key) in choices {
                    ui.selectable_value(value, action, t(key));
                }
            }),
        );
    }
    ui.label(RichText::new(t(k::settings::LIST_CLICK_HINT)).small().color(p.text3));
    follow_files(ui, &mut s.follow_files);
    if ui.add(Switch::new(&mut s.follow_origin, t(k::settings::FOLLOW_ORIGIN))).changed() {
        s.plugins_follow_origin = None;
    }
    ui.separator();
    widgets::section_label(ui, t(k::settings::WINDOW));
    ui.add(Switch::new(&mut s.transparent, t(k::settings::TRANSPARENT_WINDOW)));
    if ui.add(Switch::new(&mut s.custom_title_bar, t(k::settings::CUSTOM_TITLE_BAR))).changed() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Decorations(!s.custom_title_bar));
    }
    let mut mac = s.window_controls == WindowControls::Mac;
    if ui.add(Switch::new(&mut mac, t(k::settings::TRAFFIC_LIGHT_BUTTONS))).changed() {
        s.window_controls = if mac { WindowControls::Mac } else { WindowControls::Windows };
    }
    ui.label(RichText::new(t(k::settings::WINDOW_CHANGES_APPLY_AFTER_A_RESTART)).size(11.5).color(p.text3));
    export
}

fn launch(ui: &mut Ui, s: &mut GuiSettings) {
    widgets::section_label(ui, t(k::settings::LAUNCH));
    ui.horizontal(|ui| {
        launch_label(ui, t(k::settings::BACKEND), t(k::settings::BACKEND_HINT));
        ComboBox::from_id_salt("launch_backend")
            .width(220.0)
            .selected_text(backend_label(s.backend))
            .show_ui(
                ui,
                egui_glass::frost::menu_contents(|ui| {
                    for &b in BACKENDS {
                        ui.selectable_value(&mut s.backend, b, backend_label(b)).on_hover_text(backend_hint(b));
                    }
                }),
            )
            .response
            .on_hover_text(backend_hint(s.backend));
    });
    ui.horizontal(|ui| {
        launch_label(ui, t(k::settings::LINK_MODE), t(k::settings::LINK_MODE_HINT));
        ComboBox::from_id_salt("launch_link_mode")
            .width(220.0)
            .selected_text(link_label(s.link_mode))
            .show_ui(
                ui,
                egui_glass::frost::menu_contents(|ui| {
                    for m in [LinkMode::Hardlink, LinkMode::Symlink, LinkMode::Copy] {
                        ui.selectable_value(&mut s.link_mode, m, link_label(m)).on_hover_text(link_hint(m));
                    }
                }),
            )
            .response
            .on_hover_text(link_hint(s.link_mode));
    });
    ui.horizontal(|ui| {
        let text = s
            .usvfs_dll
            .as_ref()
            .map_or_else(|| t(k::settings::USVFS_NEXT_TO_PROGRAM).to_owned(), |p| p.display().to_string());
        launch_label(ui, t(k::settings::USVFS_DLL), t(k::settings::USVFS_DLL_HINT));
        ui.add_sized([220.0, 22.0], egui::Label::new(&text).truncate().halign(egui::Align::Min))
            .on_hover_text(format!("{}\n{}", text, t(k::settings::USVFS_DLL_HINT)));
        if ui.add(egui_glass::Button::new(t(k::common::BROWSE)).small()).clicked()
            && let Some(file) = rfd::FileDialog::new().add_filter("DLL", &["dll"]).pick_file()
        {
            s.usvfs_dll = Some(file);
        }
        if s.usvfs_dll.is_some() && ui.add(egui_glass::Button::new(t(k::settings::RESET)).small().ghost()).clicked() {
            s.usvfs_dll = None;
        }
    });
    ui.horizontal(|ui| {
        ui.label(t(k::settings::CURSEFORGE_KEY));
        ui.add(egui::TextEdit::singleline(&mut s.curseforge_key).password(true).desired_width(260.0));
    });
}

/// The backdrop's name; egui_glass names them in English.
fn backdrop_label(b: Backdrop) -> &'static str {
    match b {
        Backdrop::Clear => t(k::settings::BACKDROP_CLEAR),
        Backdrop::Wallpaper => t(k::settings::BACKDROP_WALLPAPER),
        other => other.label(), // Acrylic, Vibrancy, Mica: product names
    }
}

pub(super) const BACKENDS: &[BackendChoice] = &[
    BackendChoice::Auto,
    BackendChoice::Usvfs,
    BackendChoice::Link,
    #[cfg(windows)]
    BackendChoice::Steam,
];

pub(super) fn backend_label(b: BackendChoice) -> &'static str {
    match b {
        BackendChoice::Auto => t(k::settings::BACKEND_AUTO),
        BackendChoice::Usvfs => t(k::settings::BACKEND_USVFS),
        BackendChoice::Link => t(k::settings::BACKEND_LINK),
        BackendChoice::Steam => t(k::settings::BACKEND_STEAM),
    }
}

fn link_label(m: LinkMode) -> &'static str {
    match m {
        LinkMode::Hardlink => t(k::settings::HARD_LINKS),
        LinkMode::Symlink => t(k::settings::SYMBOLIC_LINKS),
        LinkMode::Copy => t(k::settings::COPIES),
    }
}

fn launch_label(ui: &mut Ui, label: &str, hint: &str) {
    ui.add_sized([110.0, 22.0], egui::Label::new(label).halign(egui::Align::Min)).on_hover_text(hint);
}

pub(super) fn backend_hint(b: BackendChoice) -> &'static str {
    match b {
        BackendChoice::Auto => t(k::settings::BACKEND_AUTO_HINT),
        BackendChoice::Usvfs => t(k::settings::BACKEND_USVFS_HINT),
        BackendChoice::Link => t(k::settings::BACKEND_LINK_HINT),
        BackendChoice::Steam => t(k::settings::BACKEND_STEAM_HINT),
    }
}

fn link_hint(m: LinkMode) -> &'static str {
    match m {
        LinkMode::Hardlink => t(k::settings::HARD_LINKS_HINT),
        LinkMode::Symlink => t(k::settings::SYMBOLIC_LINKS_HINT),
        LinkMode::Copy => t(k::settings::COPIES_HINT),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_in_other_scopes_are_immediately_clickable() {
        let ctx = egui::Context::default();
        let mut selected = tab::PLUGINS;
        for target in [tab::MOD_MENU, tab::GAME, tab::GENERAL, tab::PATHS] {
            let mut frame = |events| {
                ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
                    navigation(ui, &mut selected, None);
                })
            };
            let output = frame(vec![]);
            let pos = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == t(tab::TITLES[target]) => {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .unwrap();
            output.drop_without_applying_deltas();
            for pressed in [true, false] {
                frame(vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ])
                .drop_without_applying_deltas();
            }
            assert_eq!(selected, target);
        }
    }

    #[test]
    fn files_toggle_selects_and_clears_all_sources() {
        use egui::{Event, Modifiers, PointerButton, RawInput, pos2};
        let ctx = egui::Context::default();
        let mut selected = vec!["archives".to_owned()];
        let frame = |events, selected: &mut Vec<String>| {
            ctx.run_ui(RawInput { events, ..Default::default() }, |ui| {
                follow_files(ui, selected);
            })
            .drop_without_applying_deltas();
        };
        let pos = pos2(12.0, 12.0);
        frame(vec![Event::PointerMoved(pos)], &mut selected);
        for expected in [vec!["data", "saves", "archives"], vec![]] {
            for pressed in [true, false] {
                let event =
                    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
                frame(vec![event], &mut selected);
            }
            assert_eq!(selected, expected);
        }
    }

    #[test]
    fn every_settings_tab_has_one_scope() {
        let mut scopes = [None; tab::TITLES.len()];
        for (scope, tabs) in Scope::GROUPS {
            for &index in tabs {
                assert!(scopes[index].replace(scope).is_none());
            }
        }
        assert!(scopes.iter().all(Option::is_some));
        assert_eq!(scopes[tab::GAME], Some(Scope::Game));
        assert_eq!(scopes[tab::PATHS], Some(Scope::Instance));
        assert_eq!(scopes[tab::MOD_MENU], Some(Scope::Instance));
        assert_eq!(scopes[tab::WORKAROUNDS], Some(Scope::Global));
    }
}
