//! The one way to jump to a row of a list. Every list that scrolls by itself goes through
//! [`show_rows`]; clippy refuses `ScrollArea::vertical_scroll_offset` elsewhere (`.clippy.toml`).
//!
//! # Why the offset alone bounces
//! egui springs a list back when it is scrolled past its end (kinetic scrolling), and it takes
//! that end from the *last* frame. When rows were just added (a mod was installed, a separator
//! unfolded, a filter cleared), a jump to a new row is past the old end, even if it is in the
//! new range:
//!
//! | frame | rows | end | offset | what egui does |
//! |---|---|---|---|---|
//! | 1 | 100 | 2000 | 0 | |
//! | 2 | 110 | 2220 | 2220 (the jump) | is past 2000: springs back, with a speed |
//! | 3 | 110 | 2220 | about 2100 | in range now, but coasts on with that speed |

use egui::{ScrollArea, Ui, scroll_area::ScrollAreaOutput};

/// `ScrollArea::show_rows`, with row `center` (if any) in the middle of the view, as far as the
/// list allows. It is there in this very frame and stays there: no bounce, no coasting.
///
/// The view must be as high as the room left in `ui`, and the vertical item spacing 0, as the
/// rows are `row_height` apart.
pub(crate) fn show_rows<R>(
    ui: &mut Ui,
    area: ScrollArea,
    row_height: f32,
    rows: usize,
    center: Option<usize>,
    add_rows: impl FnOnce(&mut Ui, std::ops::Range<usize>) -> R,
) -> ScrollAreaOutput<R> {
    let Some(row) = center else { return area.show_rows(ui, row_height, rows, add_rows) };

    let offset = centered_offset(row, rows, row_height, ui.available_height());
    #[expect(clippy::disallowed_methods, reason = "the spring and the speed are off, right below")]
    let area = area.vertical_scroll_offset(offset);

    // For this frame only. The next one knows the new end.
    let kinetic = ui.spacing().scroll.kinetic;
    let still = &mut ui.spacing_mut().scroll.kinetic;
    still.rubber_band = false;
    // Every speed counts as stopped: a list still coasting from a swipe stays on the row too.
    still.stop_distance = f32::INFINITY;

    let output = area.show_rows(ui, row_height, rows, add_rows);
    ui.spacing_mut().scroll.kinetic = kinetic;
    output
}

/// The offset with row `row` of `rows` in the middle of a view `height` high, in the range that
/// can be scrolled.
#[expect(clippy::cast_precision_loss, reason = "row counts, far below 2^24")]
fn centered_offset(row: usize, rows: usize, row_height: f32, height: f32) -> f32 {
    let middle = (row as f32 + 0.5).mul_add(row_height, -height / 2.0);
    let end = (rows as f32).mul_add(row_height, -height);
    middle.min(end).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, RawInput, Rect, pos2, vec2};

    const ROW: f32 = 22.0;
    const HEIGHT: f32 = 10.0 * ROW;

    /// Draw one frame of a list of `rows` rows. Returns its offset.
    fn frame(ctx: &Context, rows: usize, center: Option<usize>) -> f32 {
        let mut offset = 0.0;
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, HEIGHT));
        ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let area = ScrollArea::vertical().auto_shrink(false);
            let output = show_rows(ui, area, ROW, rows, center, |ui, range| {
                for _ in range {
                    ui.allocate_space(vec2(100.0, ROW));
                }
            });
            // Unclamped: where the rows are drawn, a bounce included.
            offset = output.state.unclamped_offset().y;
        })
        .drop_without_applying_deltas();
        offset
    }

    #[test]
    fn stays_on_a_row_that_was_just_added() {
        // One mod installed; and a separator with many mods unfolded.
        for rows in [101, 150] {
            let ctx = Context::default();
            for _ in 0..3 {
                frame(&ctx, 100, None);
            }
            let end = (rows as f32).mul_add(ROW, -HEIGHT);
            assert_eq!(frame(&ctx, rows, Some(rows - 1)), end);
            for _ in 0..60 {
                assert_eq!(frame(&ctx, rows, None), end);
            }
        }
    }

    #[test]
    fn stays_when_rows_were_removed() {
        let ctx = Context::default();
        frame(&ctx, 100, Some(99));
        frame(&ctx, 100, None);
        assert_eq!(frame(&ctx, 50, Some(49)), 40.0 * ROW);
        for _ in 0..60 {
            assert_eq!(frame(&ctx, 50, None), 40.0 * ROW);
        }
    }

    #[test]
    fn a_shown_row_is_centered_in_the_scrollable_range() {
        let offset = |row, rows| centered_offset(row, rows, ROW, HEIGHT);
        assert_eq!(offset(2, 100), 0.0);
        assert_eq!(offset(50, 100), 45.5 * ROW);
        assert_eq!(offset(99, 100), 90.0 * ROW);
        assert_eq!(offset(3, 5), 0.0, "a list shorter than the view does not scroll");
    }
}
