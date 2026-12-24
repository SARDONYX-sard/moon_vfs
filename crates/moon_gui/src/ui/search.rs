//! The filter box of every list: one syntax everywhere (see [`moon_filter`]), explained on hover,
//! outlined while its regular expression is invalid.

use std::sync::Arc;

use egui::{Response, Ui, cache::FrameCache};
use egui_glass::{Palette, widgets};
use moon_filter::Filter;
use moon_i18n::{k, t};

#[derive(Default)]
struct Compiler;

impl egui::cache::ComputerMut<&str, Arc<Filter>> for Compiler {
    fn compute(&mut self, text: &str) -> Arc<Filter> {
        Arc::new(Filter::new(text))
    }
}

/// `text` compiled. Lists filter on every frame and compiling a regex is not free: egui keeps it
/// for as long as the same text is asked for.
pub(crate) fn filter(ctx: &egui::Context, text: &str) -> Arc<Filter> {
    ctx.memory_mut(|m| Arc::clone(m.caches.cache::<FrameCache<Arc<Filter>, Compiler>>().get(text)))
}

pub(crate) fn field(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    // The widget's response covers only its text: the scope has the whole box.
    let shown = ui.scope(|ui| widgets::search_field(ui, text, hint, width));
    let filter = filter(ui.ctx(), text);
    let Some(error) = filter.error() else { return shown.inner.on_hover_text(t(k::common::FILTER_SYNTAX)) };
    let stroke = egui::Stroke::new(1.0, Palette::get(ui.ctx()).warn);
    ui.painter().rect_stroke(shown.response.rect, 7.0, stroke, egui::StrokeKind::Inside);
    shown.inner.on_hover_text(egui::RichText::new(error).monospace())
}
