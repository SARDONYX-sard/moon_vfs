//! Shared selection and checkbox visuals for mods and plugins.

use egui::{Color32, Context, CornerRadius, Id, Rect, Response, Stroke, StrokeKind, Ui, emath::GuiRounding as _, vec2};
use egui_glass::{Palette, paint::lerp};

pub(crate) const MARK: f32 = 15.0;

pub(crate) fn row_fill(p: &Palette, base: Color32, hover: f32, selected: f32) -> Color32 {
    lerp(lerp(base, p.fill2, hover), p.accent.gamma_multiply(0.32), selected)
}

/// A fade between off (0) and on (1), and the pass that drew it last.
#[derive(Debug, Clone, Copy)]
struct Fade {
    value: f32,
    pass: u64,
}

/// How far a part of a list row (its check, hover, selection) is on: 0 to 1, taking `seconds`.
///
/// Only a change the user can watch fades. `Context::animate_bool` keeps the last value of a row
/// that left the view for good, so a row scrolling back in faded from a state long gone, and the
/// checks flickered. Here a row not drawn in the last pass shows its state at once.
pub(crate) fn fade(ctx: &Context, id: Id, on: bool, seconds: f32) -> f32 {
    let target = f32::from(on);
    let pass = ctx.cumulative_pass_nr();
    let step = ctx.input(|i| i.stable_dt) / seconds;
    let value = ctx.data_mut(|data| {
        let value = match data.get_temp::<Fade>(id) {
            Some(last) if pass <= last.pass.saturating_add(1) => last.value + (target - last.value).clamp(-step, step),
            _ => target,
        };
        data.insert_temp(id, Fade { value, pass });
        value
    });

    if value != target {
        ctx.request_repaint();
    }
    value
}

pub(crate) fn check(ui: &Ui, p: &Palette, rect: Rect, resp: &Response, animation: Id, enabled: bool) {
    let t = fade(ui.ctx(), animation, enabled, 0.12);
    // Boxes are drawn at whole pixels and lines are not: rounded here, the tick keeps its place
    // in the box while the list scrolls by fractions of a pixel.
    let rect = rect.round_to_pixels(ui.pixels_per_point());
    let painter = ui.painter();
    let fill = lerp(p.fill2, p.accent, t);
    let stroke = if resp.hovered() { p.accent } else { p.line_strong };
    painter.rect(
        rect,
        CornerRadius::same(4),
        fill,
        Stroke::new(1.0, stroke.gamma_multiply(1.0 - t)),
        StrokeKind::Inside,
    );
    if t > 0.0 {
        // The tick grows with the animation instead of popping in.
        let c = rect.center();
        let s = Stroke::new(1.8, p.on_accent().gamma_multiply(t));
        let a = c + vec2(-3.5, 0.2);
        let b = c + vec2(-1.0, 2.8);
        let d = c + vec2(3.8, -2.8);
        painter.line_segment([a, a + (b - a) * t.min(0.5) * 2.0], s);
        if t > 0.5 {
            painter.line_segment([b, b + (d - b) * (t - 0.5) * 2.0], s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_fades_in_view_and_is_done_when_it_happened_out_of_view() {
        let ctx = Context::default();
        let mut time = 0.0;
        let mut frame = |drawn: Option<bool>| {
            time += 1.0 / 60.0;
            let mut value = None;
            let input = egui::RawInput { time: Some(time), ..Default::default() };
            ctx.run_ui(input, |ui| {
                value = drawn.map(|on| fade(ui.ctx(), Id::unique("row"), on, 0.12));
            })
            .drop_without_applying_deltas();
            value
        };
        assert_eq!(frame(Some(false)), Some(0.0));
        assert!(frame(Some(true)).is_some_and(|v| v > 0.0 && v < 1.0), "seen: it fades");

        frame(None);
        assert_eq!(frame(Some(true)), Some(1.0), "scrolled back in: no rest of the fade");
        frame(None);
        assert_eq!(frame(Some(false)), Some(0.0));
    }
}
