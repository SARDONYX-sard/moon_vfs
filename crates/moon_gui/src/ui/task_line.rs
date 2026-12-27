//! Work in progress as every place shows it (status bar, downloads, windows over it): a bar when
//! the end is known, how much is done, and above all how long it still takes.

use std::time::Duration;

use egui::{Label, RichText, TextStyle, Ui, WidgetText};
use egui_glass::Palette;
use moon_archive::Step;
use moon_i18n::{k, t, tf};

use crate::jobs::{Task, Unit};

/// Shorter waits need no clock.
const SHOW_SECONDS_FROM: u64 = 3;
const MIB: f64 = 1_048_576.0;

/// `task` and the number of `others` running on one line, at most `width` points wide. A name
/// too long is cut, not the numbers behind it.
pub(super) fn show(ui: &mut Ui, task: &Task, others: usize, width: f32) {
    let p = Palette::get(ui.ctx());
    ui.spacing_mut().item_spacing.x = 6.0;
    let right = ui.cursor().left() + width;
    ui.add(egui::Spinner::new().size(13.0).color(p.accent));
    if let Some(fraction) = fraction(&task.step()) {
        ui.add(egui::ProgressBar::new(fraction).desired_width(80.0).desired_height(6.0));
    }

    let mut numbers = numbers(task);
    if others > 0 {
        numbers.push(tf(k::task::OTHERS, &[("n", &others.to_string())]));
    }
    let numbers = WidgetText::from(RichText::new(numbers.join(" · ")).size(12.0).color(p.text2)).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        TextStyle::Body,
    );
    let name = match task.unit {
        Unit::Download => tf(k::task::DOWNLOADING, &[("name", task.text())]),
        Unit::Files | Unit::Mods => task.text().to_owned(),
    };
    let left = (right - ui.cursor().left() - numbers.size().x - 6.0).max(60.0);
    ui.scope(|ui| {
        ui.set_max_width(left);
        ui.add(Label::new(RichText::new(name).size(12.0).color(p.text)).truncate());
    });
    ui.label(numbers);
}

/// The bar of `task` as wide as the space, its numbers below.
pub(crate) fn show_wide(ui: &mut Ui, task: &Task) {
    let p = Palette::get(ui.ctx());
    ui.add(egui::ProgressBar::new(fraction(&task.step()).unwrap_or_default()).desired_height(6.0));
    ui.label(RichText::new(numbers(task).join(" · ")).small().color(p.text2));
}

/// How much is done of how much: in bytes, or in files when only those are counted (a delete
/// takes as long for a small file as for a big one). `None` when the end is not known.
fn amount(step: &Step) -> Option<(u64, u64)> {
    let (done, total) =
        if step.total_bytes > 0 { (step.bytes, step.total_bytes) } else { (step.files, step.total_files) };
    (total > 0).then_some((done.min(total), total))
}

#[expect(clippy::cast_precision_loss, reason = "a fraction for a progress bar")]
fn fraction(step: &Step) -> Option<f32> {
    amount(step).map(|(done, total)| done as f32 / total as f32)
}

/// What is known of `task`, what matters most first.
fn numbers(task: &Task) -> Vec<String> {
    let step = task.step();
    let speed = task.speed();
    let mut parts = Vec::new();
    let mut left = None;
    if let Some((done, total)) = amount(&step) {
        parts.extend(done.saturating_mul(100).checked_div(total).map(|percent| format!("{percent}%")));
        // Files and mods differ in size: the first few say little about the rest.
        if task.unit == Unit::Download || done.saturating_mul(20) >= total {
            left = speed.and_then(|speed| seconds_left(total.saturating_sub(done), speed));
        }
    }
    let elapsed = task.started.elapsed().as_secs();
    // One clock only: two next to each other are easily mixed up.
    if let Some(left) = left {
        parts.push(tf(k::task::TIME_LEFT, &[("time", &time(round(left)))]));
    } else if elapsed >= SHOW_SECONDS_FROM {
        parts.push(tf(k::task::ELAPSED, &[("time", &time(elapsed))]));
    }

    if step.total_files > 0 {
        let count = if task.unit == Unit::Mods { k::task::MODS } else { k::task::FILES };
        parts.push(tf(count, &[("done", &step.files.to_string()), ("total", &step.total_files.to_string())]));
    }
    if step.bytes > 0 || step.total_bytes > 0 {
        parts.push(size(step.bytes, step.total_bytes));
    }
    match task.unit {
        Unit::Download if step.bytes == 0 => parts.push(t(k::task::CONNECTING).to_owned()),
        Unit::Download => parts.extend(speed.map(|speed| format!("{:.1} MB/s", speed / MIB))),
        // All is written, yet the archive is not closed: say so, or 100% looks stuck.
        Unit::Files | Unit::Mods if step.total_files > 0 && step.files == step.total_files => {
            parts.push(t(k::task::FINISHING).to_owned());
        }
        Unit::Files | Unit::Mods => {}
    }
    parts
}

/// The time for the `rest` at `speed` units per second; `None` when done or stalled.
fn seconds_left(rest: u64, speed: f64) -> Option<u64> {
    if rest == 0 || speed <= 0.0 {
        return None;
    }
    #[expect(clippy::cast_precision_loss, reason = "an estimate")]
    let left = Duration::try_from_secs_f64((rest as f64 / speed).ceil()).ok()?;
    // Days: the line stalls.
    Some(left.as_secs()).filter(|s| *s < 86_400)
}

/// An estimate over a minute in steps of 5 s: more digits would only jump about.
const fn round(seconds: u64) -> u64 {
    if seconds < 60 { seconds } else { seconds.next_multiple_of(5) }
}

fn time(seconds: u64) -> String {
    let (h, m, s) =
        (seconds.div_euclid(3600), seconds.div_euclid(60).rem_euclid(60).to_string(), seconds.rem_euclid(60));
    if h > 0 {
        tf(k::task::HOURS, &[("h", &h.to_string()), ("m", &m)])
    } else if seconds >= 60 {
        tf(k::task::MINUTES, &[("m", &m), ("s", &s.to_string())])
    } else {
        tf(k::task::SECONDS, &[("n", &s.to_string())])
    }
}

/// `done` of `total` bytes, both in the unit that suits the total (0: unknown).
#[expect(clippy::cast_precision_loss, reason = "a size to show")]
fn size(done: u64, total: u64) -> String {
    let (unit, name, digits) = if done.max(total) >= 1 << 30 { (MIB * 1024.0, "GB", 2) } else { (MIB, "MB", 1) };
    let done = done as f64 / unit;
    if total == 0 {
        format!("{done:.digits$} {name}")
    } else {
        format!("{done:.digits$} / {:.digits$} {name}", total as f64 / unit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_left_follows_the_speed() {
        assert_eq!(seconds_left(75, 2.5), Some(30));
        assert_eq!(seconds_left(1, 9.9), Some(1));
        // Done, stalled, and as good as stalled.
        assert_eq!(seconds_left(0, 1.0), None);
        assert_eq!(seconds_left(10, 0.0), None);
        assert_eq!(seconds_left(u64::MAX, 1e-9), None);
        assert_eq!((round(59), round(61), round(65)), (59, 65, 65));
    }

    #[test]
    fn sizes_share_the_unit_of_the_total() {
        assert_eq!(size(512 << 10, 20 << 20), "0.5 / 20.0 MB");
        assert_eq!(size(512 << 20, 2 << 30), "0.50 / 2.00 GB");
        assert_eq!(size(3 << 20, 0), "3.0 MB");
    }

    #[test]
    fn bytes_count_before_files() {
        let step = Step { files: 1, total_files: 2, bytes: 1, total_bytes: 4 };
        assert_eq!(amount(&step), Some((1, 4)));
        assert_eq!(amount(&Step { total_bytes: 0, ..step }), Some((1, 2)));
        assert_eq!(amount(&Step { bytes: 5, ..Step::default() }), None);
    }

    /// The numbers stay in sight however long the name is.
    #[test]
    fn a_long_name_leaves_room_for_the_numbers() {
        let tasks = crate::jobs::Tasks::default();
        let running = tasks.start_counting("long name ".repeat(80), Unit::Download);
        running.task.report(Step { bytes: 5 << 20, total_bytes: 10 << 20, ..Step::default() });
        let mut right = 0.0;
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.horizontal(|ui| {
                show(ui, &running.task, 2, 500.0);
                right = ui.min_rect().right() - ui.min_rect().left();
            });
        });
        output.textures_delta.clear();
        assert!(right > 300.0 && right <= 500.0, "{right}");
    }
}
