//! Request the delta inside the target ScrollArea so another pane cannot consume it.

use egui::{DragAndDrop, Pos2, Ui, vec2};

const EDGE: f32 = 36.0;

pub(crate) fn for_payload<T: Send + Sync + 'static>(ui: &Ui) {
    if DragAndDrop::has_payload_of_type::<T>(ui.ctx())
        && let Some(pos) = ui.ctx().pointer_latest_pos()
    {
        near_list(ui, pos);
    }
}

/// Allow vertical overshoot, but ignore drags over a neighboring pane.
pub(super) fn near_list(ui: &Ui, pos: Pos2) {
    if ui.max_rect().x_range().contains(pos.x) && ui.clip_rect().expand2(vec2(0.0, EDGE)).contains(pos) {
        edge_scroll(ui, pos);
    }
}

/// Scroll faster closer to the edge, up to twice the speed past it.
pub(super) fn edge_scroll(ui: &Ui, pos: Pos2) {
    let area = ui.clip_rect();
    let speed = if pos.y < area.top() + EDGE {
        (area.top() + EDGE - pos.y).min(2.0 * EDGE) / EDGE * 14.0
    } else if pos.y > area.bottom() - EDGE {
        -(pos.y - (area.bottom() - EDGE)).min(2.0 * EDGE) / EDGE * 14.0
    } else {
        0.0
    };
    if speed != 0.0 {
        ui.scroll_with_delta_animation(vec2(0.0, speed), egui::style::ScrollAnimation::none());
        ui.ctx().request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, RawInput, ScrollArea, pos2};

    #[test]
    fn only_scroll_at_the_target_lists_edges() {
        let ctx = Context::default();
        let frame = |pos, dragging| {
            let mut offset = 0.0;
            let input = RawInput { events: vec![Event::PointerMoved(pos)], ..Default::default() };
            ctx.run_ui(input, |ui| {
                if dragging {
                    DragAndDrop::set_payload(ui.ctx(), 1usize);
                } else {
                    DragAndDrop::clear_payload(ui.ctx());
                }
                let list = ScrollArea::vertical().max_width(200.0).max_height(200.0).show(ui, |ui| {
                    ui.set_min_size(vec2(180.0, 1000.0));
                    for_payload::<usize>(ui);
                });
                offset = list.state.clamped_offset().y;
            })
            .drop_without_applying_deltas();
            offset
        };
        let bottom = pos2(100.0, 195.0);
        assert_eq!(frame(bottom, false), 0.0);
        // egui applies the scroll target on the following frame.
        frame(bottom, true);
        let first = frame(bottom, true);
        assert!(first > 0.0);
        let second = frame(bottom, true);
        assert!(second > first);
        let stopped = frame(pos2(100.0, 100.0), true);
        assert_eq!(frame(pos2(300.0, 195.0), true), stopped);
        assert_eq!(frame(bottom, false), stopped);
        assert_eq!(frame(pos2(100.0, 10.0), true), stopped);
        assert!(frame(pos2(100.0, 10.0), true) < stopped);
    }
}
