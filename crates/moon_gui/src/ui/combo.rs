//! The glass material for drop-down lists that can scroll.

use egui::{Color32, CornerRadius, Shape, Stroke, Ui};
use egui_glass::{Palette, frost};

/// `frost::menu_contents` for `ComboBox::show_ui`.
///
/// A combo box runs its contents inside its own scroll area, so the contents' rectangle is the
/// whole list, not the part on screen. `menu_contents` frames that rectangle and leaves blank
/// glass above and below a scrolled list; this one frames the visible part only.
pub(crate) fn combo_contents<R>(add: impl FnOnce(&mut Ui) -> R) -> impl FnOnce(&mut Ui) -> R {
    move |ui| {
        // The layer's own painter: the scroll area would clip the frame's margin away.
        let painter = ui.ctx().layer_painter(ui.layer_id());
        let slot = painter.add(Shape::Noop);
        let result = add(ui);
        let rect = ui.min_rect().intersect(ui.clip_rect()) + ui.spacing().menu_margin;
        if !ui.is_sizing_pass() && rect.is_positive() && rect.is_finite() {
            let p = Palette::get(ui.ctx());
            let radius = CornerRadius::same(p.menu_radius.min(18));
            let mut shapes = frost::popup_background(ui.ctx(), rect, radius, &p);
            let edge = if p.dark { Color32::from_white_alpha(42) } else { Color32::from_black_alpha(35) };
            shapes.push(Shape::rect_stroke(rect, radius, Stroke::new(1.0, edge), egui::StrokeKind::Inside));
            painter.set(slot, Shape::Vec(shapes));
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};

    #[test]
    fn the_frame_of_a_scrolled_list_stays_around_its_viewport() {
        let ctx = egui::Context::default();
        let button = std::cell::Cell::new(Rect::NOTHING);
        let frame = |time: f64, events| {
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 600.0));
            let input = RawInput { time: Some(time), screen_rect: Some(screen), events, ..Default::default() };
            let view = std::cell::Cell::new((Rect::NOTHING, Rect::NOTHING));
            let out = ctx.run_ui(input, |ui| {
                ui.add_space(200.0);
                let shown = egui::ComboBox::from_id_salt("long").show_ui(
                    ui,
                    combo_contents(|ui| {
                        for i in 0..40 {
                            ui.label(i.to_string());
                        }
                        view.set((ui.min_rect(), ui.clip_rect()));
                    }),
                );
                button.set(shown.response.rect);
            });
            // The glass edge is the only 1 pt stroke with this colour.
            fn find(shape: &Shape, edge: Color32, found: &mut Vec<Rect>) {
                match shape {
                    Shape::Vec(all) => all.iter().for_each(|s| find(s, edge, found)),
                    Shape::Rect(r) if r.stroke.color == edge => found.push(r.rect),
                    _ => {}
                }
            }
            let edge =
                if Palette::get(&ctx).dark { Color32::from_white_alpha(42) } else { Color32::from_black_alpha(35) };
            let mut found = Vec::new();
            out.shapes.iter().for_each(|s| find(&s.shape, edge, &mut found));
            out.drop_without_applying_deltas();
            (found, view.get())
        };
        frame(0.0, vec![]);
        let at = button.get().center();
        let press = |pressed| Event::PointerButton {
            pos: at,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        frame(0.1, vec![Event::PointerMoved(at), press(true)]);
        frame(0.2, vec![press(false)]);
        for i in 0..5 {
            frame(0.3 + f64::from(i) * 0.1, vec![]);
        }
        let (_, (_, clip)) = frame(1.0, vec![]);
        let scroll = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -150.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        };
        frame(1.1, vec![Event::PointerMoved(pos2(30.0, clip.center().y)), scroll]);
        for i in 0..10 {
            frame(1.2 + f64::from(i) * 0.1, vec![]);
        }
        let (found, (contents, clip)) = frame(3.0, vec![]);
        assert!(contents.top() < clip.top() - 50.0, "the list scrolled: {contents} in {clip}");
        assert!(contents.bottom() > clip.bottom() + 50.0);
        assert_eq!(found.len(), 1);
        assert!(clip.expand(12.0).contains_rect(found[0]), "{} around {clip}", found[0]);
    }
}
