//! Problems of the open profile, as VS Code shows them: their number in the status bar, and a
//! panel that comes up from there with one row per problem. A click on a row goes to the plugin.

use egui::{Align, Label, Layout, Margin, Panel, Rect, RichText, ScrollArea, Sense, Shape, Ui, UiBuilder, vec2};
use egui_glass::{Button, Palette, frost};
use moon_core::{MasterState, ModList, Problem};
use moon_i18n::{k, t, tf};

use crate::app::{Action, App, problems::Problems};
use crate::ui::{icons::Icon, list_style::row_fill};

/// Height of a row, that of the other lists.
const ROW: f32 = super::grid::ROW_H;
/// Height of the panel when it is opened the first time: its header and five rows.
const HEIGHT: f32 = 160.0;
/// The header and two rows: below that the panel is of no use.
const MIN_HEIGHT: f32 = 90.0;

/// The number of errors and warnings in the status bar; a click opens or closes the panel.
/// Nothing is drawn while there is nothing to tell.
pub(super) fn counter(ui: &mut Ui, p: &Palette, problems: &mut Problems) {
    let (errors, warnings) = problems.counts();
    if problems.items().is_empty() && !problems.open {
        return;
    }

    // Reserved now and filled below: the hover is known once the contents have their size.
    let background = ui.painter().add(Shape::Noop);
    let contents = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (icon, count) in [(Icon::Error, errors), (Icon::Warning, warnings)] {
                ui.add(icon.image().fit_to_exact_size(vec2(14.0, 14.0)));
                ui.add(Label::new(RichText::new(count.to_string()).size(12.0).color(p.text)).selectable(false));
            }
        })
        .response;
    let area = contents.rect.expand2(vec2(5.0, 2.0));
    let response = ui
        .interact(area, ui.scope_id().with("problems"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_ui(frost::tooltip_contents(|ui| {
            ui.label(t(k::problems::HINT));
        }));
    if response.hovered() || problems.open {
        ui.painter().set(background, Shape::rect_filled(area, 5, p.fill2));
    }
    if response.clicked() {
        problems.open = !problems.open;
    }
    ui.separator();
}

impl App {
    /// The panel above the status bar.
    pub(super) fn problems_panel(&mut self, ui: &mut Ui) {
        let Some(session) = &self.session else { return };
        let mut open = self.problems.open;
        let mut close = false;
        Panel::bottom("problems")
            .resizable(true)
            // Opened from the status bar only: a handle there would lie on the status bar's edge.
            .drag_to_open(false)
            .show_separator_line(false)
            .default_size(HEIGHT)
            .size_range(MIN_HEIGHT..=(ui.available_height() * 0.6).max(MIN_HEIGHT))
            .frame(egui::Frame::NONE.inner_margin(Margin::symmetric(10, 6)))
            .show_collapsible(ui, &mut open, |ui| {
                let rect = ui.available_rect_before_wrap().intersect(ui.clip_rect());
                frost::paint_surface(ui.painter(), rect, egui::CornerRadius::same(8));
                egui::Frame::NONE.inner_margin(Margin::symmetric(8, 6)).show(ui, |ui| {
                    close = header(ui, self.problems.items(), &mut self.actions);
                    list(ui, self.problems.items(), session.mods(), &mut self.actions);
                });
            });
        self.problems.open = open && !close;
    }
}

/// The title, and the button that drops every plugin whose file is gone. Returns whether the
/// panel should close.
fn header(ui: &mut Ui, problems: &[Problem], actions: &mut Vec<Action>) -> bool {
    let mut close = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(t(k::problems::TITLE)).strong());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            close = ui.add(Button::new("×").small().ghost()).on_hover_text(t(k::backups::CLOSE)).clicked();

            let gone = problems.iter().filter(|p| matches!(p, Problem::PluginGone { .. })).count();
            if gone > 1 {
                let text = tf(k::problems::FORGET_ALL, &[("n", &gone.to_string())]);
                if ui.add(Button::new(text).small()).on_hover_text(t(k::problems::FORGET_HINT)).clicked() {
                    let names = problems.iter().filter_map(|p| match p {
                        Problem::PluginGone { name } => Some(name.clone()),
                        Problem::Master { .. } => None,
                    });
                    actions.push(Action::ForgetPlugins(names.collect()));
                }
            }
        });
    });
    close
}

fn list(ui: &mut Ui, problems: &[Problem], mods: &ModList, actions: &mut Vec<Action>) {
    let p = Palette::get(ui.ctx());
    if problems.is_empty() {
        ui.label(RichText::new(t(k::problems::NONE)).color(p.text3));
        return;
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW, problems.len(), |ui, range| {
        for index in range {
            actions.extend(row(ui, &p, index, &problems[index], mods));
        }
    });
}

/// One problem: icon, plugin, what is wrong with it, and a button for the next step.
fn row(ui: &mut Ui, p: &Palette, index: usize, problem: &Problem, mods: &ModList) -> Option<Action> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let id = ui.scope_id().with(("problem", index));
    let mut response = ui.interact(rect, id, Sense::click());
    let (icon, plugin) = match problem {
        Problem::Master { plugin, .. } => (Icon::Error, plugin.name.as_str()),
        Problem::PluginGone { name } => (Icon::Warning, name.as_str()),
    };
    // A plugin that is gone has no row to go to.
    if problem.is_error() {
        response =
            response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_ui(frost::tooltip_contents(|ui| {
                ui.label(t(k::problems::MASTER_HINT));
            }));
    }
    let fill = row_fill(p, egui::Color32::TRANSPARENT, f32::from(response.hovered()), 0.0);
    ui.painter().rect_filled(rect.shrink2(vec2(2.0, 0.5)), 6, fill);

    // Drawn over the row, so its button takes the click before the row does.
    let cell = Rect::from_min_max(rect.min + vec2(6.0, 0.0), rect.max - vec2(6.0, 0.0));
    let builder =
        UiBuilder::new().scope_id(id.with("cells")).max_rect(cell).layout(Layout::left_to_right(Align::Center));
    let mut ui = ui.new_child(builder);
    ui.spacing_mut().item_spacing.x = 6.0;
    ui.add(icon.image().fit_to_exact_size(vec2(14.0, 14.0)));
    ui.add(Label::new(RichText::new(plugin).color(p.text)).selectable(false));
    let step = ui
        .with_layout(Layout::right_to_left(Align::Center), |ui| {
            let step = next_step(ui, problem, mods);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(Label::new(RichText::new(message(problem, mods)).color(p.text2)).selectable(false).truncate());
            });
            step
        })
        .inner;

    step.or_else(|| (response.clicked() && problem.is_error()).then(|| Action::ShowPlugin(plugin.to_owned())))
}

fn message(problem: &Problem, mods: &ModList) -> String {
    let Problem::Master { master, state, .. } = problem else {
        return t(k::problems::PLUGIN_GONE).to_owned();
    };
    let master = ("master", master.as_str());
    match *state {
        MasterState::NotInstalled => tf(k::problems::MASTER_NOT_INSTALLED, &[master]),
        MasterState::ModOff(id) => {
            let name = mods.get(id).map_or("?", |e| e.name.as_str());
            tf(k::problems::MASTER_MOD_OFF, &[master, ("mod", name)])
        }
        MasterState::PluginOff => tf(k::problems::MASTER_OFF, &[master]),
        MasterState::LoadedLater => tf(k::problems::MASTER_LATER, &[master]),
    }
}

/// The button at the end of a row: go to what causes the problem, or drop a plugin that is gone.
fn next_step(ui: &mut Ui, problem: &Problem, mods: &ModList) -> Option<Action> {
    let mut go_to = |name: &str| ui.add(Button::new(tf(k::problems::GO_TO, &[("name", name)])).small()).clicked();
    match problem {
        Problem::Master { state: MasterState::NotInstalled, .. } => None,
        Problem::Master { state: MasterState::ModOff(id), .. } => {
            let entry = mods.get(*id)?;
            go_to(&entry.name).then_some(Action::ShowMod(*id))
        }
        Problem::Master { master, .. } => go_to(master).then(|| Action::ShowPlugin(master.clone())),
        Problem::PluginGone { name } => ui
            .add(Button::new(t(k::problems::FORGET)).small())
            .on_hover_text(t(k::problems::FORGET_HINT))
            .clicked()
            .then(|| Action::ForgetPlugins(vec![name.clone()])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput};
    use moon_core::{ModKind, plugins::PluginFile};

    /// The actions of a click on the first text that starts with `target`.
    fn click(problems: &[Problem], mods: &ModList, target: &str) -> Vec<Action> {
        let ctx = egui::Context::default();
        let mut actions = Vec::new();
        let frame = |events, actions: &mut Vec<Action>| {
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 300.0));
            let input = RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let out = ctx.run_ui(input, |ui| list(ui, problems, mods, actions));
            let at = out.shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(text) if text.galley.text().starts_with(target) => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                _ => None,
            });
            out.drop_without_applying_deltas();
            at
        };
        frame(vec![], &mut actions);
        let pos = frame(vec![], &mut actions).expect("the text is drawn");
        let button =
            |pressed| Event::PointerButton { pos, pressed, button: PointerButton::Primary, modifiers: Modifiers::NONE };
        frame(vec![Event::PointerMoved(pos)], &mut actions);
        frame(vec![button(true)], &mut actions);
        frame(vec![button(false)], &mut actions);
        actions
    }

    #[test]
    fn a_row_goes_to_the_plugin_and_its_button_to_the_cause() {
        let mut mods = ModList::new();
        let library = mods.push("Library", false, ModKind::Regular);
        let plugin = PluginFile::new("User.esp", None, Default::default(), Default::default()).into();
        let problems = [
            Problem::Master { plugin, master: "Lib.esm".into(), state: MasterState::ModOff(library) },
            Problem::PluginGone { name: "Old.esp".into() },
        ];
        assert!(matches!(&click(&problems, &mods, "User.esp")[..], [Action::ShowPlugin(name)] if name == "User.esp"));

        let go_to = tf(k::problems::GO_TO, &[("name", "Library")]);
        assert!(matches!(&click(&problems, &mods, &go_to)[..], [Action::ShowMod(id)] if *id == library));

        assert!(click(&problems, &mods, "Old.esp").is_empty(), "nowhere to go");
        let forget = click(&problems, &mods, t(k::problems::FORGET));
        assert!(matches!(&forget[..], [Action::ForgetPlugins(names)] if *names == ["Old.esp"]));
    }
}
