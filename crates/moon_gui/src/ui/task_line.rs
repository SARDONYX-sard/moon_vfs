//! What runs now, in the status bar: a spinner, a bar when the end is known, and the numbers
//! that say why it takes long (thousands of small files, or gigabytes).

use egui::{Label, RichText, Ui};
use egui_glass::Palette;
use moon_archive::Step;
use moon_i18n::{k, t, tf};

use crate::jobs::Task;

/// Shorter waits need no clock.
const SHOW_SECONDS_FROM: u64 = 3;

/// `task` and the number of `others` running, at most `width` points wide.
pub(super) fn show(ui: &mut Ui, task: &Task, others: usize, width: f32) {
    let p = Palette::get(ui.ctx());
    ui.spacing_mut().item_spacing.x = 6.0;
    ui.add(egui::Spinner::new().size(13.0).color(p.accent));
    let right = ui.cursor().left() + width;
    let step = task.step();
    let (done, total) = amount(&step);
    if total > 0 {
        #[expect(clippy::cast_precision_loss, reason = "a fraction for a progress bar")]
        let done = done as f32 / total as f32;
        ui.add(egui::ProgressBar::new(done).desired_width(80.0).desired_height(6.0));
    }
    let text = RichText::new(line(task, others)).size(12.0).color(p.text);
    ui.scope(|ui| {
        ui.set_max_width((right - ui.cursor().left()).max(0.0));
        ui.add(Label::new(text).truncate());
    });
}

/// How much is done of how much: in bytes, or in files when only those are counted (a delete
/// takes as long for a small file as for a big one). The total is 0 when nothing is known.
const fn amount(step: &Step) -> (u64, u64) {
    if step.total_bytes > 0 { (step.bytes, step.total_bytes) } else { (step.files, step.total_files) }
}

fn line(task: &Task, others: usize) -> String {
    let mut parts = vec![task.text.clone()];
    let step = task.step();
    let (done, total) = amount(&step);
    if let Some(percent) = done.min(total).saturating_mul(100).checked_div(total) {
        parts.push(format!("{percent}%"));
        let files = [("done", step.files.to_string()), ("total", step.total_files.to_string())];
        parts.push(tf(k::task::FILES, &files.each_ref().map(|(k, v)| (*k, v.as_str()))));
        if step.total_bytes > 0 {
            parts.push(format!("{} / {} MB", step.bytes >> 20, step.total_bytes >> 20));
        }
        // All is written, yet the archive is not closed: say so, or 100% looks stuck.
        if step.files == step.total_files {
            parts.push(t(k::task::FINISHING).to_owned());
        }
    }
    let seconds = task.started.elapsed().as_secs();
    if seconds >= SHOW_SECONDS_FROM {
        parts.push(tf(k::task::SECONDS, &[("n", &seconds.to_string())]));
    }
    if others > 0 {
        parts.push(tf(k::task::OTHERS, &[("n", &others.to_string())]));
    }
    parts.join(" · ")
}
