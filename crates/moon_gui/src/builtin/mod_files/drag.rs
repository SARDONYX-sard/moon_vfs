//! Dragging a file or folder of the Files tab into another folder of the same mod. The rows
//! only say what is dragged; where it lands is told from the pointer's place in the list, so
//! rows scrolled out of view need no thought.

use std::sync::Arc;

use egui::{Align2, CursorIcon, DragAndDrop, Id, LayerId, Order, PointerButton, Rect, Response, TextStyle, Ui, vec2};
use egui_glass::Palette;
use moon_i18n::{k, t, tf};

use super::{ModFilesPanel, ROW, Row, Target};
use crate::plugin_api::Request;

/// What is dragged: a listed path, and the list it is from.
struct Moving {
    target: Target,
    path: Arc<str>,
}

pub(super) fn start(response: &Response, target: Target, path: &str) {
    if response.drag_started_by(PointerButton::Primary) {
        DragAndDrop::set_payload(&response.ctx, Moving { target, path: path.into() });
    }
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// `path` is `folder` or below it; everything is below the root (`""`).
fn within(path: &str, folder: &str) -> bool {
    let (path, folder) = (path.as_bytes(), folder.as_bytes());
    folder.is_empty()
        || (path.get(..folder.len()).is_some_and(|start| start.eq_ignore_ascii_case(folder))
            && matches!(path.get(folder.len()), None | Some(b'/')))
}

/// Not where it is already, and not a folder into itself.
fn accepts(folder: &str, path: &str) -> bool {
    !parent(path).eq_ignore_ascii_case(folder) && !within(folder, path)
}

/// The drag over this list in this frame.
pub(super) struct Drop<'a> {
    moving: Arc<Moving>,
    /// Where a release would put it; the root is `""`.
    folder: Option<&'a str>,
}

impl ModFilesPanel {
    /// The path a row stands for.
    pub(super) fn path_of(&self, row: Row) -> &str {
        match row {
            Row::Dir(node) => &self.tree.dirs[node as usize].rel,
            Row::File { line, .. } => &self.lines[line as usize].path,
        }
    }

    /// The drag under way from this list, if any. `first`: the row at the top of `ui`.
    pub(super) fn drop_at(&self, ui: &Ui, target: Target, first: usize) -> Option<Drop<'_>> {
        let moving = DragAndDrop::payload::<Moving>(ui.ctx()).filter(|m| m.target == target)?;
        crate::ui::drag_scroll::for_payload::<Moving>(ui);
        let pointer = ui.ctx().pointer_latest_pos().filter(|_| ui.rect_contains_pointer(ui.clip_rect()));
        let folder = pointer.map(|pos| {
            let row = ((pos.y - ui.cursor().top()) / ROW).floor().max(0.0) as usize;
            match self.rows.get(first.saturating_add(row)) {
                Some(&row @ Row::Dir(_)) => self.path_of(row),
                Some(&row) => parent(self.path_of(row)),
                None => "",
            }
        });
        Some(Drop { folder: folder.filter(|to| accepts(to, &moving.path)), moving })
    }
}

impl Drop<'_> {
    /// Tint the next row when it belongs to the folder a release would move into.
    pub(super) fn tint(&self, ui: &Ui, path: &str) {
        if self.folder.is_some_and(|folder| within(path, folder)) {
            let rect = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), ROW));
            ui.painter().rect_filled(rect, 0.0, Palette::get(ui.ctx()).accent.gamma_multiply(0.18));
        }
    }

    /// Once the rows are drawn: `header` stands for the root while dragging, as a long list
    /// has no row or empty space in view that does.
    pub(super) fn finish(mut self, ui: &Ui, header: Rect, requests: &mut Vec<Request>) {
        let p = Palette::get(ui.ctx());
        if accepts("", &self.moving.path) {
            let over = ui.rect_contains_pointer(header);
            if over {
                self.folder = Some("");
            }
            ui.painter().rect_filled(header, 4.0, p.accent.gamma_multiply(if over { 1.0 } else { 0.6 }));
            let font = TextStyle::Small.resolve(ui.style());
            let label = t(k::mod_files::DROP_AT_TOP);
            ui.painter().text(header.center(), Align2::CENTER_CENTER, label, font, p.on_accent());
        }
        ui.ctx().set_cursor_icon(if self.folder.is_some() { CursorIcon::Grabbing } else { CursorIcon::NoDrop });
        self.ghost(ui, &p);
        if let Some(folder) = self.folder
            && ui.input(|i| i.pointer.primary_released())
        {
            let (from, to) = (self.moving.path.to_string(), folder.to_owned());
            requests.push(Request::MoveFile(self.moving.target, from, to));
            DragAndDrop::clear_payload(ui.ctx());
        }
    }

    fn ghost(&self, ui: &Ui, p: &Palette) {
        let Some(pos) = ui.ctx().pointer_latest_pos() else { return };
        let name = self.moving.path.rsplit('/').next().unwrap_or_default();
        let text = match self.folder {
            Some("") => tf(k::mod_files::MOVE_TO, &[("name", name), ("folder", t(k::mod_files::TOP_FOLDER))]),
            Some(folder) => tf(k::mod_files::MOVE_TO, &[("name", name), ("folder", folder)]),
            None => name.to_owned(),
        };
        let layer = LayerId::new(Order::Tooltip, Id::unique("file_drag_ghost"));
        let painter = ui.ctx().layer_painter(layer);
        let galley = painter.layout_no_wrap(text, TextStyle::Small.resolve(ui.style()), p.on_accent());
        let size = galley.size() + vec2(16.0, 8.0);
        // The panel is at the right edge of the window: stay inside it.
        let left = (pos.x + 14.0).min(ui.ctx().content_rect().right() - size.x);
        let rect = Rect::from_min_size(egui::pos2(left, pos.y + 14.0), size);
        painter.rect_filled(rect, 8, p.accent);
        painter.galley(rect.min + vec2(8.0, 4.0), galley, p.on_accent());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drop_must_change_the_place() {
        assert!(accepts("sub", "a.ini"));
        assert!(accepts("", "sub/a.ini"));
        assert!(accepts("sub2", "sub"), "a folder of a similar name is another folder");
        assert!(!accepts("", "a.ini") && !accepts("SUB", "sub/a.ini"), "it is there already");
        assert!(!accepts("sub", "sub") && !accepts("Sub/deep", "sub"), "a folder into itself");
    }

    /// Drag from every place in the panel to every other: only the moves that make sense come out.
    #[test]
    fn drags_ask_for_the_moves_between_folders() {
        use egui::{Event, Modifiers, PointerButton, RawInput, pos2};
        use moon_core::{AppHome, GameRegistry, Instance, InstanceConfig, Session};

        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join("home")).unwrap();
        let config = InstanceConfig::new("skyrimse", tmp.path().join("game"));
        let instance = Instance::create(&home, &GameRegistry::default(), "I", config).unwrap();
        std::fs::create_dir_all(instance.overwrite_dir().join("sub")).unwrap();
        for file in ["sub/a.ini", "b.ini"] {
            std::fs::write(instance.overwrite_dir().join(file), "").unwrap();
        }
        let session = Session::open(instance, "Default").unwrap();

        let ctx = egui::Context::default();
        let mut panel = ModFilesPanel::default();
        let mut view = moon_grid::ListView::default();
        let mut requests = Vec::new();
        let mut frame = |event: Event| {
            let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 220.0)));
            let input = RawInput { screen_rect, events: vec![event], ..Default::default() };
            ctx.run_ui(input, |ui| panel.show_files(ui, &session, None, 0, &mut view, &mut requests))
                .drop_without_applying_deltas();
        };
        let at = |y: u8| pos2(60.0, f32::from(y) * 10.0 + 5.0);
        let button = |y, pressed| Event::PointerButton {
            pos: at(y),
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        for from in 5..22 {
            for to in (5..22).filter(|to| *to != from) {
                frame(Event::PointerMoved(at(from)));
                frame(button(from, true));
                frame(Event::PointerMoved(at(to)));
                frame(Event::PointerMoved(at(to)));
                frame(button(to, false));
            }
        }
        let moves: std::collections::BTreeSet<_> = requests
            .into_iter()
            .map(|r| match r {
                Request::MoveFile(None, from, to) => (from, to),
                other => panic!("{other:?}"),
            })
            .collect();
        let expected = [("b.ini", "sub"), ("sub/a.ini", "")].map(|(a, b)| (a.to_owned(), b.to_owned()));
        assert_eq!(moves, expected.into());
    }
}
