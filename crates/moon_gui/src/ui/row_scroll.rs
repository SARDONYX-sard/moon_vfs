//! The one way to jump to a row of a list. The raw `ScrollArea::vertical_scroll_offset` bounces when
//! rows were just added (a mod was installed, a separator unfolded): see [`egui_widgets::scroll`].
//! Clippy refuses it (`.clippy.toml`).

use egui::{ScrollArea, Ui, scroll_area::ScrollAreaOutput};
use egui_widgets::scroll;

/// `ScrollArea::show_rows`, with row `center` (if any) in the middle of the view, as far as the
/// list allows. It is there in this very frame and stays there.
///
/// The view must be as high as the room left in `ui`.
pub(crate) fn show_rows<R>(
    ui: &mut Ui,
    area: ScrollArea,
    row_height: f32,
    rows: usize,
    center: Option<usize>,
    add_rows: impl FnOnce(&mut Ui, std::ops::Range<usize>) -> R,
) -> ScrollAreaOutput<R> {
    let sizes = (row_height, ui.spacing().item_spacing.y);
    let offset = center.map(|row| scroll::centered_offset(row, sizes, rows, ui.available_height()));
    scroll::show_at(ui, area, offset, |ui, area| area.show_rows(ui, row_height, rows, add_rows))
}
