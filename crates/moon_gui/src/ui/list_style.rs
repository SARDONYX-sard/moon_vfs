//! Shared selection and checkbox visuals for mods and plugins.

use egui::{Color32, CornerRadius, Rect, Response, Stroke, StrokeKind, Ui, vec2};
use egui_glass::{Palette, paint::lerp};

pub(crate) const MARK: f32 = 15.0;

pub(crate) fn row_fill(p: &Palette, base: Color32, hover: f32, selected: f32) -> Color32 {
    lerp(lerp(base, p.fill2.gamma_multiply(0.65), hover), p.accent.gamma_multiply(0.32), selected)
}

pub(crate) fn check(ui: &Ui, p: &Palette, rect: Rect, resp: &Response, animation: egui::Id, enabled: bool) {
    let t = ui.ctx().animate_bool_with_time(animation, enabled, 0.12);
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
