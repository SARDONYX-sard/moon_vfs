//! The instance's MOD menu editor in Settings.

use egui::{ComboBox, ScrollArea, Sense, Stroke, TextEdit, Ui};
use egui_glass::{Button, Palette, widgets};
use moon_core::ModMenuItem;
use moon_i18n::{k, t, tf};

use super::mod_menu::{Command, Menu};
use crate::app::App;

#[derive(Clone, Default)]
struct Editor {
    menu: Menu,
    selected: Option<Vec<usize>>,
    reveal_selection: bool,
    search: String,
    confirm_apply: bool,
    confirm_reset: Option<bool>,
}

#[derive(Clone)]
enum Drag {
    Existing(Vec<usize>),
    New(ModMenuItem),
}

#[derive(Clone, Copy)]
enum Placement {
    Before,
    Inside,
    After,
}

struct Drop {
    drag: Drag,
    target: Vec<usize>,
    placement: Placement,
}

impl App {
    pub(super) fn mod_menu_tab(&mut self, ui: &mut Ui) {
        let Some(session) = &self.session else {
            return;
        };
        let actions = self.lua_mod_actions(&session.instance.game.id);
        let instance = &session.instance;
        let id = ui.make_persistent_id(("mod_menu_editor", instance.name()));
        let mut editor: Editor = ui.data_mut(|data| data.get_temp(id)).unwrap_or_default();

        let previous = editor.menu;
        ComboBox::from_id_salt("mod_menu_kind").selected_text(editor.menu.title()).show_ui(
            ui,
            egui_glass::frost::menu_contents(|ui| {
                for menu in Menu::ALL {
                    ui.selectable_value(&mut editor.menu, menu, menu.title());
                }
            }),
        );
        if editor.menu != previous {
            editor.selected = None;
            editor.search.clear();
        }

        let menu = editor.menu;
        let mut items = menu.items(&instance.config, &actions);
        if editor.selected.as_ref().is_some_and(|path| item_at(&items, path).is_none()) {
            editor.selected = None;
        }
        // Reserve space for the headings, editing controls and reset button.
        let height = (ui.available_height()
            - if editor.confirm_apply || editor.confirm_reset.is_some() { 250.0 } else { 195.0 })
        .max(64.0);
        let changed = ui.columns(2, |columns| {
            let (left, right) = columns.split_at_mut(1);
            let moved = editor.contents(&mut left[0], &mut items, &actions, height);
            let added = editor.catalog(&mut right[0], &mut items, &actions, height);
            moved || added
        });
        editor.reveal_selection = changed;

        let mut reset = None;
        let mut reset_all = None;
        ui.horizontal(|ui| {
            let response = ui.add(Button::new(format!("{} ▾", t(k::mod_menu::RESET))).ghost());
            egui::Popup::menu(&response).show(egui_glass::frost::menu_contents(|ui| {
                for (all, heading) in [(false, k::mod_menu::RESET_CURRENT), (true, k::mod_menu::RESET_ALL)] {
                    if all {
                        ui.separator();
                    }
                    widgets::section_label(ui, t(heading));
                    for (compact, label) in [(true, "Compact"), (false, "Classic")] {
                        if ui.button(label).clicked() {
                            if all {
                                editor.confirm_reset = Some(compact);
                                editor.confirm_apply = false;
                            } else {
                                reset = Some(compact);
                            }
                            ui.close();
                        }
                    }
                }
            }));
            if ui.add(Button::new(t(k::mod_menu::APPLY_ALL)).ghost()).clicked() {
                editor.confirm_apply = true;
                editor.confirm_reset = None;
            }
        });
        if let Some(compact) = editor.confirm_reset {
            ui.label(tf(k::mod_menu::RESET_ALL_CONFIRM, &[("preset", if compact { "Compact" } else { "Classic" })]));
            ui.horizontal(|ui| {
                if ui.add(Button::new(t(k::mod_menu::RESET))).clicked() {
                    reset_all = Some(compact);
                    editor.confirm_reset = None;
                }
                if ui.add(Button::new(t(k::mod_menu::CANCEL_APPLY)).ghost()).clicked() {
                    editor.confirm_reset = None;
                }
            });
        }
        let mut apply = false;
        if editor.confirm_apply {
            ui.label(t(k::mod_menu::APPLY_CONFIRM));
            ui.horizontal(|ui| {
                if ui.add(Button::new(t(k::mod_menu::APPLY_ALL))).clicked() {
                    apply = true;
                    editor.confirm_apply = false;
                }
                if ui.add(Button::new(t(k::mod_menu::CANCEL_APPLY)).ghost()).clicked() {
                    editor.confirm_apply = false;
                }
            });
        }
        let source_name = instance.name().to_owned();
        let layouts: Vec<_> = if apply {
            Menu::ALL
                .into_iter()
                .map(|m| {
                    let layout = if m == Menu::Actions && instance.config.mod_menu_layout(m.key()).is_none() {
                        None
                    } else {
                        Some(m.items(&instance.config, &actions))
                    };
                    (m.key(), layout)
                })
                .collect()
        } else {
            Vec::new()
        };
        if reset.is_some() || reset_all.is_some() {
            editor.selected = None;
            editor.reveal_selection = false;
        }
        ui.data_mut(|data| data.insert_temp(id, editor));

        if let Some(compact) = reset_all {
            let layouts: Vec<_> =
                Menu::ALL.into_iter().map(|menu| (menu.key(), preset_layout(menu, compact))).collect();
            if let Some(session) = &mut self.session
                && let Err(error) = session.instance.set_mod_menu_layouts(&layouts)
            {
                self.error(error.to_string());
            }
        } else if (changed || reset.is_some())
            && let Some(session) = &mut self.session
            && let Err(error) = session.instance.set_mod_menu_layout(
                menu.key(),
                match reset {
                    Some(compact) => preset_layout(menu, compact),
                    None => Some(items),
                },
            )
        {
            self.error(error.to_string());
        }
        if apply && !changed && reset.is_none() && reset_all.is_none() {
            let result = self.home.instance_names().map(|names| {
                let mut errors = Vec::new();
                for name in names.into_iter().filter(|name| name != &source_name) {
                    let result = moon_core::Instance::open(&self.home, &self.games, &name)
                        .and_then(|mut instance| instance.set_mod_menu_layouts(&layouts));
                    if let Err(error) = result {
                        errors.push(format!("{name}: {error}"));
                    }
                }
                errors
            });
            match result {
                Ok(errors) if errors.is_empty() => self.info(t(k::mod_menu::APPLIED_ALL)),
                Ok(errors) => self.error(errors.join("\n")),
                Err(error) => self.error(error.to_string()),
            }
        }
    }
}

fn preset_layout(menu: Menu, compact: bool) -> Option<Vec<ModMenuItem>> {
    (menu != Menu::Actions).then(|| menu.default_items(compact))
}

impl Editor {
    fn contents(
        &mut self,
        ui: &mut Ui,
        items: &mut Vec<ModMenuItem>,
        actions: &[(String, String)],
        height: f32,
    ) -> bool {
        widgets::section_label(ui, t(k::mod_menu::CONTENTS));
        let mut dropped = None;
        ScrollArea::vertical().id_salt("contents").max_height(height).auto_shrink(false).show(ui, |ui| {
            self.draw_items(ui, items, actions, &mut Vec::new(), &mut dropped);
            let size = egui::vec2(ui.available_width(), ui.available_height().max(24.0));
            let tail = ui.allocate_response(size, Sense::hover());
            drop_target(ui, tail.rect, &[items.len()], None, &mut dropped);
            super::drag_scroll::for_payload::<Drag>(ui);
        });

        let mut changed = false;
        if let Some(drop) = dropped
            && let Some(path) = move_item(items, drop)
        {
            self.selected = Some(path);
            changed = true;
        }

        changed |= self.controls(ui, items);
        if let Some(path) = &self.selected
            && let Some(ModMenuItem::Submenu { title, .. }) = item_at_mut(items, path)
        {
            ui.horizontal(|ui| {
                ui.label(t(k::mod_menu::SUBMENU_NAME));
                if title == "@more" {
                    let mut localized = t(k::mod_menu::MORE).to_owned();
                    if ui.add(TextEdit::singleline(&mut localized).desired_width(150.0)).changed() {
                        *title = localized;
                        changed = true;
                    }
                } else {
                    changed |= ui.add(TextEdit::singleline(title).desired_width(150.0)).changed();
                }
            });
        }

        changed
    }

    fn controls(&mut self, ui: &mut Ui, items: &mut Vec<ModMenuItem>) -> bool {
        let selection = self.selected.as_mut().and_then(|path| {
            let (index, parent) = path.split_last_mut()?;
            let siblings = children_at_mut(items, parent)?;
            (*index < siblings.len()).then_some((index, siblings))
        });
        let (up, down, remove) = ui
            .horizontal_wrapped(|ui| {
                let up = selection.as_ref().is_some_and(|(i, _)| **i > 0);
                let down = selection.as_ref().is_some_and(|(i, rows)| i.saturating_add(1) < rows.len());
                let mut button = |enabled, key| ui.add_enabled(enabled, Button::new(t(key)).small()).clicked();
                (
                    button(up, k::plugins::MOVE_UP),
                    button(down, k::plugins::MOVE_DOWN),
                    button(selection.is_some(), k::mod_menu::REMOVE),
                )
            })
            .inner;

        let Some((index, siblings)) = selection else { return false };
        if remove {
            siblings.remove(*index);
            self.selected = None;
        } else if up || down {
            let next = if up { index.saturating_sub(1) } else { index.saturating_add(1) };
            siblings.swap(*index, next);
            *index = next;
        } else {
            return false;
        }
        true
    }

    fn catalog(
        &mut self,
        ui: &mut Ui,
        items: &mut Vec<ModMenuItem>,
        actions: &[(String, String)],
        height: f32,
    ) -> bool {
        widgets::section_label(ui, t(k::mod_menu::COMMANDS));
        crate::ui::search::field(ui, &mut self.search, t(k::common::FILTER), ui.available_width());
        let filter = crate::ui::search::filter(ui.ctx(), &self.search);
        let mut added = None;

        ScrollArea::vertical().id_salt("commands").max_height(height).show(ui, |ui| {
            let submenu = t(k::mod_menu::NEW_SUBMENU);
            let response = ui.add(Button::new(format!("+ {submenu}")).ghost().sense(Sense::click_and_drag()));
            response.dnd_set_drag_payload(Drag::New(ModMenuItem::submenu(submenu)));
            if response.clicked() {
                added = Some(ModMenuItem::submenu(submenu));
            }

            if self.menu == Menu::Mod {
                let item = ModMenuItem::QuickActions { quick_actions: Vec::new() };
                let response = ui.add(
                    Button::new(format!("+ {}", t(k::mod_menu::QUICK_ACTIONS))).ghost().sense(Sense::click_and_drag()),
                );
                response.dnd_set_drag_payload(Drag::New(item.clone()));
                if response.clicked() {
                    added = Some(item);
                }
            }
            for key in self.menu.catalog(actions) {
                let title = self.menu.item_title(&key, actions);
                if !filter.matches(title) {
                    continue;
                }

                let divider = self.menu.command(&key) == Some(Command::Divider);
                let available = divider || !contains_command(items, &key);
                let item = ModMenuItem::command(key.clone());
                let response =
                    ui.add_enabled(available, Button::new(format!("+ {title}")).ghost().sense(Sense::click_and_drag()));
                if available {
                    response.dnd_set_drag_payload(Drag::New(item.clone()));
                }
                if response.clicked() {
                    added = Some(item);
                }
            }
        });

        let Some(item) = added else {
            return false;
        };
        let path = self.selected.clone().map_or_else(
            || vec![items.len()],
            |mut path| {
                if let Some(ModMenuItem::QuickActions { quick_actions }) = item_at(items, &path) {
                    path.push(quick_actions.len());
                } else if let Some(index) = path.last_mut() {
                    *index = index.saturating_add(1);
                }
                path
            },
        );
        if !insert_at(items, &path, item) {
            return false;
        }
        self.selected = Some(path);
        true
    }
    fn draw_items(
        &mut self,
        ui: &mut Ui,
        items: &[ModMenuItem],
        actions: &[(String, String)],
        parent: &mut Vec<usize>,
        dropped: &mut Option<Drop>,
    ) {
        for (index, item) in items.iter().enumerate() {
            parent.push(index);
            let path = parent.clone();
            let title = match item {
                ModMenuItem::Command(key) => self.menu.item_title(key, actions),
                ModMenuItem::Submenu { title, .. } => {
                    if title == "@more" {
                        t(k::mod_menu::MORE)
                    } else {
                        title
                    }
                }
                ModMenuItem::QuickActions { .. } => t(k::mod_menu::QUICK_ACTIONS),
            };
            let label = if matches!(item, ModMenuItem::Submenu { .. } | ModMenuItem::QuickActions { .. }) {
                format!("▸ {title}")
            } else {
                title.to_owned()
            };
            let selected = self.selected.as_ref() == Some(&path);
            let response = ui.add(egui::Button::selectable(selected, label).sense(Sense::click_and_drag()));
            if selected && self.reveal_selection {
                response.scroll_to_me(None);
            }
            if response.clicked() {
                self.selected = Some(path.clone());
            }
            response.dnd_set_drag_payload(Drag::Existing(path.clone()));

            let mut row = response.rect;
            row.max.x = ui.max_rect().right();
            let bottom = match item {
                ModMenuItem::Submenu { items, .. } | ModMenuItem::QuickActions { quick_actions: items }
                    if !items.is_empty() =>
                {
                    ui.indent((&path, "children"), |ui| self.draw_items(ui, items, actions, parent, dropped))
                        .response
                        .rect
                        .bottom()
                }
                _ => row.bottom(),
            };
            drop_target(ui, row, &path, Some((item, bottom)), dropped);
            parent.pop();
        }
    }
}

fn drop_target(
    ui: &Ui,
    row: egui::Rect,
    path: &[usize],
    entry: Option<(&ModMenuItem, f32)>,
    dropped: &mut Option<Drop>,
) {
    // A drag suppresses Response::hovered(). Include the gap between adjacent rows.
    let gap = ui.spacing().item_spacing.y * 0.5;
    let hit = row.expand2(egui::vec2(0.0, gap));
    if !ui.rect_contains_pointer(hit) {
        return;
    }
    let Some(drag) = egui::DragAndDrop::payload::<Drag>(ui.ctx()) else { return };
    if matches!(&*drag, Drag::Existing(source) if path.starts_with(source)) {
        return;
    }
    let Some(pos) = ui.input(|input| input.pointer.interact_pos()) else { return };
    let stroke = Stroke::new(2.0, Palette::get(ui.ctx()).accent);
    let placement = match entry {
        Some((ModMenuItem::Submenu { .. } | ModMenuItem::QuickActions { .. }, _))
            if (pos.y - row.center().y).abs() < row.height() * 0.2 =>
        {
            ui.painter().rect_stroke(row, 3.0, stroke, egui::StrokeKind::Inside);
            Placement::Inside
        }
        Some((_, bottom)) if pos.y >= row.center().y => {
            ui.painter().hline(row.x_range(), bottom, stroke);
            Placement::After
        }
        _ => {
            ui.painter().hline(row.x_range(), row.top(), stroke);
            Placement::Before
        }
    };
    if ui.input(|input| input.pointer.any_released())
        && let Some(drag) = egui::DragAndDrop::take_payload::<Drag>(ui.ctx())
    {
        *dropped = Some(Drop { drag: (*drag).clone(), target: path.to_vec(), placement });
    }
}

fn item_at<'a>(items: &'a [ModMenuItem], path: &[usize]) -> Option<&'a ModMenuItem> {
    let (&index, rest) = path.split_first()?;
    let item = items.get(index)?;
    if rest.is_empty() {
        return Some(item);
    }
    let items = match item {
        ModMenuItem::Submenu { items, .. } | ModMenuItem::QuickActions { quick_actions: items } => items,
        _ => return None,
    };
    item_at(items, rest)
}

fn item_at_mut<'a>(items: &'a mut [ModMenuItem], path: &[usize]) -> Option<&'a mut ModMenuItem> {
    let (&index, rest) = path.split_first()?;
    let item = items.get_mut(index)?;
    if rest.is_empty() {
        return Some(item);
    }
    let items = match item {
        ModMenuItem::Submenu { items, .. } | ModMenuItem::QuickActions { quick_actions: items } => items,
        _ => return None,
    };
    item_at_mut(items, rest)
}

fn children_at_mut<'a>(items: &'a mut Vec<ModMenuItem>, parent: &[usize]) -> Option<&'a mut Vec<ModMenuItem>> {
    if parent.is_empty() {
        return Some(items);
    }
    let items = match item_at_mut(items, parent)? {
        ModMenuItem::Submenu { items, .. } | ModMenuItem::QuickActions { quick_actions: items } => items,
        _ => return None,
    };
    Some(items)
}

fn remove_at(items: &mut Vec<ModMenuItem>, path: &[usize]) -> Option<ModMenuItem> {
    let (&index, parent) = path.split_last()?;
    let siblings = children_at_mut(items, parent)?;
    (index < siblings.len()).then(|| siblings.remove(index))
}

fn insert_at(items: &mut Vec<ModMenuItem>, path: &[usize], item: ModMenuItem) -> bool {
    let Some((&index, parent)) = path.split_last() else { return false };
    let Some(siblings) = children_at_mut(items, parent) else { return false };
    if index > siblings.len() {
        return false;
    }
    siblings.insert(index, item);
    true
}

fn contains_command(items: &[ModMenuItem], key: &str) -> bool {
    items.iter().any(|item| match item {
        ModMenuItem::Command(current) => current == key,
        ModMenuItem::Submenu { items, .. } | ModMenuItem::QuickActions { quick_actions: items } => {
            contains_command(items, key)
        }
    })
}

fn move_item(items: &mut Vec<ModMenuItem>, drop: Drop) -> Option<Vec<usize>> {
    let mut target = drop.target;
    match drop.placement {
        Placement::Before => {}
        Placement::After => {
            let last = target.last_mut()?;
            *last = last.saturating_add(1);
        }
        Placement::Inside => {
            let children = match item_at(items, &target)? {
                ModMenuItem::Submenu { items, .. } | ModMenuItem::QuickActions { quick_actions: items } => items,
                _ => return None,
            };
            target.push(children.len());
        }
    }

    let item = match drop.drag {
        Drag::New(item) => item,
        Drag::Existing(source) => {
            if target.starts_with(&source) {
                return None;
            }
            let item = remove_at(items, &source)?;
            let level = source.len().saturating_sub(1);
            if target.len() > level && target[..level] == source[..level] && source[level] < target[level] {
                target[level] = target[level].saturating_sub(1);
            }
            item
        }
    };
    insert_at(items, &target, item).then_some(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_move_and_remove_the_new_submenu() {
        use egui::{Context, Event, PointerButton, RawInput};

        let ctx = Context::default();
        let mut editor = Editor::default();
        let original = vec![ModMenuItem::command("rename")];
        let mut items = original.clone();
        let frame = |events, editor: &mut Editor, items: &mut Vec<ModMenuItem>| {
            ctx.run_ui(RawInput { events, ..Default::default() }, |ui| {
                ui.columns(2, |columns| {
                    editor.contents(&mut columns[0], items, &[], 120.0);
                    editor.catalog(&mut columns[1], items, &[], 120.0);
                });
            })
        };
        let add = format!("+ {}", t(k::mod_menu::NEW_SUBMENU));
        for (label, index) in [
            (add.as_str(), Some(1)),
            (t(k::plugins::MOVE_UP), Some(0)),
            (t(k::plugins::MOVE_DOWN), Some(1)),
            (t(k::mod_menu::REMOVE), None),
        ] {
            let output = frame(vec![], &mut editor, &mut items);
            let pos = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => Some(text.pos + text.galley.size() * 0.5),
                    _ => None,
                })
                .unwrap();
            output.drop_without_applying_deltas();
            for pressed in [true, false] {
                frame(
                    vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                    &mut editor,
                    &mut items,
                )
                .drop_without_applying_deltas();
            }
            assert_eq!(editor.selected, index.map(|i| vec![i]), "{label}");
        }
        assert_eq!(items, original);
        assert!(editor.selected.is_none());
    }

    #[test]
    fn drag_preview_and_release_agree_beyond_the_label() {
        use egui::{Context, DragAndDrop, Event, PointerButton, RawInput, pos2};

        let row = egui::Rect::from_min_max(pos2(10.0, 40.0), pos2(300.0, 60.0));
        let item = ModMenuItem::command("a");
        for drag in [Drag::New(item.clone()), Drag::Existing(vec![2])] {
            let ctx = Context::default();
            let mut dropped = None;
            for (pos, pressed) in
                [(pos2(400.0, 100.0), Some(true)), (pos2(280.0, 45.0), None), (pos2(280.0, 45.0), Some(false))]
            {
                let mut events = vec![Event::PointerMoved(pos)];
                if let Some(pressed) = pressed {
                    events.push(Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    });
                }
                let output = ctx.run_ui(RawInput { events, ..Default::default() }, |ui| {
                    if pressed == Some(true) {
                        DragAndDrop::set_payload(ui.ctx(), drag.clone());
                    }
                    drop_target(ui, row, &[0], Some((&item, row.bottom())), &mut dropped);
                });
                if pressed.is_none() {
                    assert!(output.shapes.iter().any(|s| matches!(&s.shape,
                        egui::Shape::LineSegment { points, .. } if *points == [row.left_top(), row.right_top()]
                    )));
                    assert!(dropped.is_none());
                }
                output.drop_without_applying_deltas();
            }
            assert!(matches!(dropped, Some(Drop { placement: Placement::Before, target, .. }) if target == [0]));
        }
    }

    #[test]
    fn drag_reorders_and_groups_without_self_nesting() {
        let mut items = vec![ModMenuItem::command("a"), ModMenuItem::submenu("Tools"), ModMenuItem::command("b")];
        let path = move_item(
            &mut items,
            Drop { drag: Drag::Existing(vec![0]), target: vec![1], placement: Placement::Inside },
        );
        assert_eq!(path, Some(vec![0, 0]));
        assert_eq!(item_at(&items, &[0, 0]), Some(&ModMenuItem::command("a")));

        let path = move_item(
            &mut items,
            Drop { drag: Drag::Existing(vec![1]), target: vec![0, 0], placement: Placement::After },
        );
        assert_eq!(path, Some(vec![0, 1]));
        assert_eq!(item_at(&items, &[0, 1]), Some(&ModMenuItem::command("b")));

        let before = items.clone();
        assert!(
            move_item(
                &mut items,
                Drop { drag: Drag::Existing(vec![0]), target: vec![0, 0], placement: Placement::After }
            )
            .is_none()
        );
        assert_eq!(items, before);
    }
}
