use egui::{Color32, Response, Role, Sense, TextStyle, Ui, Widget, WidgetInfo, WidgetText, pos2, vec2};
use egui_glass::{Palette, paint::lerp};

/// A solid track avoids seams from clipped highlights at fractional DPI.
pub(crate) struct Switch<'a> {
    on: &'a mut bool,
    label: WidgetText,
}

impl<'a> Switch<'a> {
    pub(crate) fn new(on: &'a mut bool, label: impl Into<WidgetText>) -> Self {
        Self { on, label: label.into() }
    }
}

impl Widget for Switch<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let label = self.label.into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, TextStyle::Body);
        let track = vec2(36.0, 22.0);
        let gap = if label.size().x > 0.0 { 8.0 } else { 0.0 };
        let size = vec2(track.x + gap + label.size().x, track.y.max(label.size().y));
        let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
        if response.clicked() {
            *self.on = !*self.on;
            response.mark_changed();
        }
        response.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), *self.on, label.text()));
        if ui.is_rect_visible(rect) {
            let p = Palette::get(ui.ctx());
            let t = ui.ctx().animate_bool_with_time(response.id, *self.on, 0.16);
            let center = pos2(rect.left() + track.x * 0.5, rect.center().y);
            let bounds = egui::Rect::from_center_size(center, track);
            let neutral = if p.dark { Color32::from_white_alpha(50) } else { Color32::from_black_alpha(45) };
            let painter = ui.painter();
            painter.rect_filled(bounds, 11, lerp(neutral, p.accent, t));
            let radius = if response.hovered() { 9.5 } else { 8.5 };
            painter.circle_filled(center + vec2(14.0_f32.mul_add(t, -7.0), 0.0), radius, Color32::WHITE);
            if response.has_focus() {
                painter.rect_stroke(bounds.expand(2.0), 13, (1.5, p.accent), egui::StrokeKind::Outside);
            }
            let start = pos2(bounds.right() + gap, center.y - label.size().y * 0.5);
            painter.galley(start, label, if ui.is_enabled() { p.text2 } else { p.text3 });
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    }
}
