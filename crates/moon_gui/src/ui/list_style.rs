//! Shared selection and checkbox visuals for mods and plugins.

use std::ops::Range;

use egui::{Color32, Context, CornerRadius, Id, Rect, Response, Stroke, StrokeKind, Ui, vec2};
use egui_glass::{Palette, paint::lerp};

pub(crate) const MARK: f32 = 15.0;

/// The stripes' default and greatest strength, in percent.
pub(crate) const STRIPE: f32 = 4.0;
pub(crate) const STRIPE_MAX: f32 = 20.0;

/// Every other row of a list. From the text color, which stands out from the surface in every
/// theme: the fills are nearly clear in some, and darker than the surface in others.
pub(crate) fn stripe(ctx: &Context, p: &Palette) -> Color32 {
    let percent = ctx.data(|d| d.get_temp(stripe_id())).unwrap_or(STRIPE);
    p.text.gamma_multiply(percent / 100.0)
}

/// Set the stripes' strength, in percent. Kept in the context: the lists, some of them panels
/// that never see the settings, all read it there.
pub(crate) fn set_stripe(ctx: &Context, percent: f32) {
    let percent = percent.clamp(0.0, STRIPE_MAX);
    ctx.data_mut(|d| d.insert_temp(stripe_id(), percent));
}

fn stripe_id() -> Id {
    Id::unique("list_stripe")
}

/// Paint the stripes below the rows `range` of a `show_rows` list, before the rows are added.
/// They go by the row's place in the list, so they scroll with it.
pub(crate) fn stripes(ui: &Ui, p: &Palette, range: Range<usize>, height: f32) {
    let color = stripe(ui.ctx(), p);
    let first = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), height));
    for (slot, _) in range.enumerate().filter(|(_, row)| !row.is_multiple_of(2)) {
        let rect = first.translate(vec2(0.0, slot as f32 * height));
        ui.painter().rect_filled(rect.shrink2(vec2(2.0, 0.5)), 4, color);
    }
}

pub(crate) fn row_fill(p: &Palette, base: Color32, hover: f32, selected: f32) -> Color32 {
    lerp(lerp(base, p.fill2, hover), p.accent.gamma_multiply(0.32), selected)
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
