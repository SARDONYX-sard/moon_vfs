//! "Create files in mod instead of overwrite": the switch, the mod that takes the files, and
//! whether that mod also takes what the program changes in the files of other mods.

use egui::{Popup, PopupCloseBehavior, RichText, Ui};
use egui_glass::Button;
use moon_core::{ModId, ModList, instance::Executable};
use moon_i18n::{k, t};

use crate::ui::{Switch, pick_mod};

/// Size of the popup's list: names of mods are long, and an instance has hundreds.
const LIST_W: f32 = 400.0;
const LIST_H: f32 = 320.0;

/// The open popup's filter and row. One is enough: only one popup is open at a time.
#[derive(Debug, Default)]
pub(super) struct Picker {
    filter: String,
    selected: Option<ModId>,
}

/// `program`: tells the switches of the programs apart.
pub(super) fn ui(ui: &mut Ui, program: usize, exe: &mut Executable, mods: &ModList, picker: &mut Picker) {
    let output_mod = &mut exe.output_mod;
    // Switched on before a mod is picked: remembered here, or the switch would read
    // the still empty mod name and turn itself off again the next frame.
    let pending = ui.scope_id().with(("output_mod_on", program));
    let mut on = !output_mod.is_empty() || ui.data(|d| d.get_temp(pending).unwrap_or(false));

    // Wrapped: a long name goes below the switch, not out of the window.
    ui.horizontal_wrapped(|ui| {
        let switch = Switch::new(&mut on, t(k::executables::CREATE_FILES_IN_MOD_INSTEAD_OF_OVERWRITE));
        if ui.add(switch).changed() {
            ui.data_mut(|d| d.insert_temp(pending, on));
            if !on {
                output_mod.clear();
            }
        }
        if on {
            choose(ui, output_mod, mods, picker);
        }
    });

    // The copies need a mod to go to.
    if !exe.output_mod.is_empty() {
        let switch = Switch::new(&mut exe.keep_mods, t(k::executables::KEEP_MODS));
        ui.add(switch).on_hover_text(t(k::executables::KEEP_MODS_HINT));
    }
}

fn choose(ui: &mut Ui, output_mod: &mut String, mods: &ModList, picker: &mut Picker) {
    let shown = if output_mod.is_empty() { t(k::executables::CHOOSE_A_MOD) } else { output_mod.as_str() };
    let button = ui.add(Button::new(RichText::new(format!("{shown}  ▾"))));
    if button.clicked() {
        *picker = Picker { filter: String::new(), selected: mods.find(output_mod).map(|e| e.id) };
    }

    let popup = Popup::menu(&button).close_behavior(PopupCloseBehavior::CloseOnClickOutside).width(LIST_W);
    popup.show(egui_glass::frost::menu_contents(|ui| {
        let list = pick_mod::list(ui, mods, &mut picker.filter, &mut picker.selected, LIST_H);
        let picked = if crate::ui::submitted(ui) { list.current } else { list.clicked };
        if let Some(entry) = picked.and_then(|id| mods.get(id)) {
            output_mod.clone_from(&entry.name);
            ui.close();
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers, PointerButton, RawInput, pos2, vec2};
    use moon_core::ModKind;

    #[test]
    fn keeping_mods_is_offered_with_an_output_mod() {
        let ctx = egui::Context::default();
        let offered = |output: &str| {
            let mut exe = Executable { output_mod: output.into(), ..Executable::default() };
            let out = ctx.run_ui(RawInput::default(), |root| {
                ui(root, 0, &mut exe, &ModList::new(), &mut Picker::default());
            });
            let found = out.shapes.iter().any(
                |s| matches!(&s.shape, egui::Shape::Text(text) if text.galley.text() == t(k::executables::KEEP_MODS)),
            );
            out.drop_without_applying_deltas();
            found
        };
        assert!(!offered(""));
        assert!(offered("Output"));
    }

    #[test]
    fn typing_a_name_and_enter_picks_the_mod() {
        let ctx = egui::Context::default();
        let mut mods = ModList::new();
        for i in 0..300 {
            mods.push(&format!("Mod {i}"), true, ModKind::Regular);
        }
        let (mut output, mut picker) = ("Mod 250".to_owned(), Picker::default());
        let mut time = 0.0;
        let mut frame = |output: &mut String, events| {
            time += 0.1;
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 700.0));
            let input = RawInput { time: Some(time), screen_rect: Some(screen), events, ..Default::default() };
            let mut button = egui::Rect::NOTHING;
            let out = ctx.run_ui(input, |root| {
                button = root.horizontal(|ui| choose(ui, output, &mods, &mut picker)).response.rect;
            });
            let mut texts = Vec::new();
            for shape in &out.shapes {
                if let egui::Shape::Text(text) = &shape.shape
                    && shape.clip_rect.contains(text.pos + vec2(1.0, 8.0))
                {
                    texts.push(text.galley.text().to_owned());
                }
            }
            out.drop_without_applying_deltas();
            (button, texts)
        };
        let press = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::default(),
        };

        let at = frame(&mut output, vec![]).0.left_center() + vec2(12.0, 0.0);
        frame(&mut output, vec![Event::PointerMoved(at), press(at, true)]);
        frame(&mut output, vec![press(at, false)]);
        frame(&mut output, vec![Event::PointerMoved(pos2(890.0, 690.0))]);
        for _ in 0..10 {
            frame(&mut output, vec![]);
        }
        let texts = frame(&mut output, vec![]).1;
        assert!(texts.iter().any(|t| t == "Mod 250"), "opens at the mod that is set: {texts:?}");
        assert!(texts.iter().all(|t| t != "Mod 0"), "{texts:?}");

        frame(&mut output, vec![Event::Text("mod 42".into())]);
        let texts = frame(&mut output, vec![]).1;
        assert!(texts.iter().any(|t| t == "Mod 42") && texts.iter().all(|t| t != "Mod 41"), "{texts:?}");

        let enter = |pressed| Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::default(),
        };
        frame(&mut output, vec![enter(true)]);
        assert_eq!(output, "Mod 42");
    }
}
