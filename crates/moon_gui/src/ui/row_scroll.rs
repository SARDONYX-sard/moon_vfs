//! The one way to jump to a row of a list. The raw `ScrollArea::vertical_scroll_offset` bounces when
//! rows were just added (a mod was installed, a separator unfolded): see [`egui_widgets::scroll`].
//! Clippy refuses it (`.clippy.toml`).

use egui::{ScrollArea, Ui, scroll_area::ScrollAreaOutput};
use egui_widgets::scroll;

/// Where to scroll a list to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Jump {
    /// This row in the middle of the view.
    Center(usize),
    /// This far from the top, in points.
    Offset(f32),
}

/// `ScrollArea::show_rows`, scrolled to `jump` (if any), as far as the list allows. It is there in
/// this very frame and stays there.
///
/// The view must be as high as the room left in `ui`.
pub(crate) fn show_rows<R>(
    ui: &mut Ui,
    area: ScrollArea,
    row_height: f32,
    rows: usize,
    jump: Option<Jump>,
    add_rows: impl FnOnce(&mut Ui, std::ops::Range<usize>) -> R,
) -> ScrollAreaOutput<R> {
    let sizes = (row_height, ui.spacing().item_spacing.y);
    let view = ui.available_height();
    let offset = jump.map(|jump| match jump {
        Jump::Center(row) => scroll::centered_offset(row, sizes, rows, view),
        // Centring past the last row gives the end of the list: rows may be gone since the offset was kept.
        Jump::Offset(offset) => offset.min(scroll::centered_offset(rows, sizes, rows, view)).max(0.0),
    });
    scroll::show_at(ui, area, offset, |ui, area| area.show_rows(ui, row_height, rows, add_rows))
}
