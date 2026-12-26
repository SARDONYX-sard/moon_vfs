//! A separator row, drawn as MO2 does: a band across the row with the title centered and a
//! collapse arrow, instead of cells. The right end tells how many mods of the group are enabled
//! (`1/3`), which a folded group would hide.

use egui::{Align2, Color32, Rect, Shape, Stroke, TextStyle, Ui, pos2, vec2};
use egui_glass::Palette;
use moon_core::ModEntry;

use super::EnabledCount;

/// Between the count and what is right of it: the scroll bar, or the end of the band.
const COUNT_MARGIN: f32 = 10.0;

/// Paint the band and arrow. The row handles clicks and drags across both.
/// `color`: the separator's color from `meta.ini` (MO2 compatible), else the theme accent.
pub(super) fn show(ui: &mut Ui, band: Rect, entry: &ModEntry, group: EnabledCount, open: bool, color: Option<[u8; 3]>) {
    let p = Palette::get(ui.ctx());
    let (fill, text_color) = match color {
        // A user color is painted solid, as MO2 does, with text that stays readable on it.
        Some([r, g, b]) => {
            let luma = 0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b);
            let text = if luma > 140.0 { Color32::from_gray(20) } else { Color32::WHITE };
            (Color32::from_rgb(r, g, b).gamma_multiply(0.9), text)
        }
        None => (p.accent.gamma_multiply(0.22), p.text),
    };
    ui.painter().rect_filled(band.shrink2(vec2(2.0, 1.0)), 5, fill);

    let arrow = Rect::from_min_size(band.min, vec2(22.0, band.height()));
    let arrow_id = ui.scope_id().with(("sep_arrow", entry.id));
    // 0 = folded (pointing right), 1 = open (pointing down).
    let t = crate::ui::list_style::fade(ui.ctx(), arrow_id, open, 0.15);
    let angle = t * std::f32::consts::FRAC_PI_2;
    let (sin, cos) = angle.sin_cos();
    let c = arrow.center();
    let rot = |x: f32, y: f32| c + vec2(x * cos - y * sin, x * sin + y * cos);
    let arrow_color = text_color.gamma_multiply(if ui.rect_contains_pointer(arrow) { 1.0 } else { 0.7 });
    ui.painter().add(Shape::line(vec![rot(-2.5, -4.0), rot(3.0, 0.0), rot(-2.5, 4.0)], Stroke::new(1.6, arrow_color)));

    let count_left = paint_count(ui, band, group, text_color.gamma_multiply(0.7));

    let font = TextStyle::Body.resolve(ui.style());
    let text = ui.painter().layout_no_wrap(entry.name.clone(), font, text_color);
    let pos = Align2::CENTER_CENTER.anchor_size(band.center(), text.size()).min;
    let title = band.shrink2(vec2(24.0, 0.0));
    let title = title.with_max_x(title.right().min(count_left - 6.0));
    ui.painter().with_clip_rect(title).galley(pos, text, text_color);
}

/// Paint `enabled/total` at the right end of the band, nothing for a group without mods.
/// Returns where it begins: a long title stops there.
fn paint_count(ui: &Ui, band: Rect, group: EnabledCount, color: Color32) -> f32 {
    if group.total == 0 {
        return band.right();
    }
    let text = format!("{}/{}", group.enabled, group.total);
    let font = TextStyle::Small.resolve(ui.style());
    // The scroll bar floats over the rows and grows to `bar_width` under the pointer: the count
    // stays clear of it, also when it is wide.
    let bar = ui.clip_rect().right() - ui.spacing().scroll.bar_width;
    let right = band.right().min(bar) - COUNT_MARGIN;
    ui.painter().text(pos2(right, band.center().y), Align2::RIGHT_CENTER, text, font, color).left()
}
