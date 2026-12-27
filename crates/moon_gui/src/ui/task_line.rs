//! What runs now, in the status bar: a spinner, a bar when the end is known, and the numbers
//! that say why it takes long (thousands of small files, or gigabytes).

use std::time::Duration;

use egui::{Label, RichText, Ui};
use egui_glass::Palette;
use moon_archive::Step;
use moon_i18n::{k, t, tf};

use crate::jobs::{Task, Unit};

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

/// The time left at the present speed; `None` while too little is done to tell.
fn seconds_left(done: u64, total: u64, elapsed: Duration) -> Option<u64> {
    if done >= total || done.saturating_mul(20) < total || elapsed < Duration::from_secs(1) {
        return None;
    }
    let left =
        u128::from(total.saturating_sub(done)).saturating_mul(elapsed.as_millis()).checked_div(u128::from(done))?;
    u64::try_from(left.div_ceil(1000)).ok()
}

fn line(task: &Task, others: usize) -> String {
    let mut parts = vec![task.text.clone()];
    let step = task.step();
    let (done, total) = amount(&step);
    if let Some(percent) = done.min(total).saturating_mul(100).checked_div(total) {
        parts.push(format!("{percent}%"));
        let files = [("done", step.files.to_string()), ("total", step.total_files.to_string())];
        let count = match task.unit {
            Unit::Files => k::task::FILES,
            Unit::Mods => k::task::MODS,
        };
        parts.push(tf(count, &files.each_ref().map(|(k, v)| (*k, v.as_str()))));
        if step.total_bytes > 0 {
            parts.push(format!("{} / {} MB", step.bytes >> 20, step.total_bytes >> 20));
        }
        // All is written, yet the archive is not closed: say so, or 100% looks stuck.
        if step.files == step.total_files {
            parts.push(t(k::task::FINISHING).to_owned());
        }
    }
    if let Some(left) = seconds_left(done, total, task.started.elapsed()) {
        parts.push(tf(k::task::SECONDS_LEFT, &[("n", &left.to_string())]));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_left_follows_the_speed_so_far() {
        let s = Duration::from_secs;
        assert_eq!(seconds_left(25, 100, s(10)), Some(30));
        assert_eq!(seconds_left(99, 100, s(10)), Some(1));
        // Too early to tell, and nothing left.
        assert_eq!(seconds_left(4, 100, s(10)), None);
        assert_eq!(seconds_left(50, 100, Duration::from_millis(500)), None);
        assert_eq!(seconds_left(100, 100, s(10)), None);
        assert_eq!(seconds_left(0, 0, s(10)), None);
    }
}
