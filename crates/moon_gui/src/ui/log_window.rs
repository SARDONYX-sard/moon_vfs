//! The log: every status message of this run, newest last (MO2's log dock). The status bar
//! shows one message for a few seconds; what scrolled by is here.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError},
    time::Instant,
};

use egui::{RichText, ScrollArea};
use egui_glass::{Backdrop, Button, Palette, chrome, widgets::ToastLevel};
use moon_i18n::{k, t};

use crate::app::App;
use crate::jobs::Task;
use crate::settings::LogLevel;

mod writer;

pub(crate) type LogSink = Box<dyn Fn(&str) + Send>;

#[derive(Debug, Clone, Copy)]
pub(crate) enum Kind {
    Debug,
    Info,
    Busy,
    Success,
    Warning,
    Error,
    Usvfs,
}

impl Kind {
    fn usvfs(line: &str) -> Self {
        // The shared ring prefixes each message with its severity and PID.
        let tag = line.trim_start().split_once(']').map(|(tag, _)| tag.trim_start_matches('['));
        match tag.unwrap_or_default().to_ascii_lowercase().as_str() {
            "d" | "debug" | "trace" => Self::Debug,
            "w" | "warn" | "warning" => Self::Warning,
            "e" | "error" | "critical" => Self::Error,
            _ => Self::Info,
        }
    }

    fn severity(self) -> LogLevel {
        match self {
            Self::Debug => LogLevel::Debug,
            Self::Warning => LogLevel::Warning,
            Self::Error => LogLevel::Error,
            Self::Busy | Self::Info | Self::Success | Self::Usvfs => LogLevel::Info,
        }
    }
}

impl From<ToastLevel> for Kind {
    fn from(level: ToastLevel) -> Self {
        match level {
            ToastLevel::Info => Self::Info,
            ToastLevel::Success => Self::Success,
            ToastLevel::Busy => Self::Busy,
            ToastLevel::Error => Self::Error,
        }
    }
}

/// Lines kept: a long session with many installs stays small.
const KEEP: usize = 2000;

#[derive(Debug)]
pub(crate) struct LogLine {
    pub level: Kind,
    pub text: String,
    pub at: Instant,
    /// The work the line tells about: a spinner while it runs, then the time it took.
    pub task: Option<Arc<Task>>,
}

/// The messages of this run.
#[derive(Debug)]
pub(crate) struct Log {
    lines: VecDeque<LogLine>,
    pending: Arc<Mutex<VecDeque<LogLine>>>,
    start: Instant,
    open: bool,
    scroll_latest: bool,
    writer: Option<writer::Writer>,
}

impl Log {
    pub(crate) fn new(home: &moon_core::AppHome) -> Self {
        Self::with_writer(writer::Writer::start(home.root().join("logs")))
    }

    fn with_writer(writer: Option<writer::Writer>) -> Self {
        Self {
            lines: VecDeque::new(),
            pending: Arc::default(),
            start: Instant::now(),
            open: false,
            scroll_latest: false,
            writer,
        }
    }

    pub(crate) fn usvfs_sink(&self) -> LogSink {
        let file = self.writer.as_ref().map(writer::Writer::usvfs_sink);
        let pending = Arc::clone(&self.pending);
        Box::new(move |text| {
            if let Some(write) = &file {
                write(text);
            }
            let line =
                LogLine { at: Instant::now(), level: Kind::usvfs(text), text: format!("[USVFS] {text}"), task: None };
            let mut queue = pending.lock().unwrap_or_else(PoisonError::into_inner);
            if queue.len() == KEEP {
                queue.pop_front();
            }
            queue.push_back(line);
        })
    }

    /// The launch job requests regular repaints, even with the log window closed.
    /// The file sink already ran on the reader thread, so only update history here.
    pub(crate) fn poll_usvfs(&mut self) {
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        if !pending.is_empty() {
            let discard = self.lines.len().saturating_add(pending.len()).saturating_sub(KEEP);
            self.lines.drain(..discard);
            self.lines.append(&mut pending);
        }
    }

    pub(crate) fn push(&mut self, level: Kind, text: &str, threshold: LogLevel) {
        self.push_line(level, text, None, threshold);
    }

    /// A line for work that just started.
    pub(crate) fn push_task(&mut self, level: Kind, task: Arc<Task>, threshold: LogLevel) {
        let text = task.text().to_owned();
        self.push_line(level, &text, Some(task), threshold);
    }

    fn push_line(&mut self, level: Kind, text: &str, task: Option<Arc<Task>>, threshold: LogLevel) {
        if text.is_empty() {
            return;
        }
        if level.severity() >= threshold
            && let Some(writer) = &self.writer
        {
            writer.push(level, text);
        }
        if self.lines.len() == KEEP {
            self.lines.pop_front();
        }
        self.lines.push_back(LogLine { level, text: text.to_owned(), at: Instant::now(), task });
    }

    /// `mm:ss` (or `h:mm:ss`) since the program started.
    fn stamp(&self, at: Instant) -> String {
        let s = at.duration_since(self.start).as_secs();
        let (h, m, s) = (s.div_euclid(3600), s.div_euclid(60).rem_euclid(60), s.rem_euclid(60));
        if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m:02}:{s:02}") }
    }

    fn visible(&self, threshold: LogLevel) -> impl Iterator<Item = &LogLine> {
        self.lines.iter().filter(move |line| line.level.severity() >= threshold)
    }

    fn contents(&mut self, ui: &mut egui::Ui, threshold: LogLevel) {
        let p = Palette::get(ui.ctx());
        ui.horizontal(|ui| {
            if ui.add(Button::new(t(k::log::COPY)).small()).clicked() {
                ui.ctx().copy_text(
                    self.visible(threshold)
                        .map(|l| format!("{} {:?} {}\n", self.stamp(l.at), l.level, l.text))
                        .collect(),
                );
            }
            if ui.add(Button::new(t(k::log::CLEAR)).small().ghost()).clicked() {
                self.lines.clear();
            }
        });
        ui.add_space(4.0);
        if self.visible(threshold).next().is_none() {
            ui.label(RichText::new(t(k::log::EMPTY)).color(p.text3));
            return;
        }
        let latest = std::mem::take(&mut self.scroll_latest);
        ScrollArea::vertical().auto_shrink(false).stick_to_bottom(true).show(ui, |ui| {
            for line in self.visible(threshold) {
                let color = match line.level {
                    Kind::Error => p.danger,
                    Kind::Warning => p.warn,
                    Kind::Debug | Kind::Busy => p.text2,
                    _ => p.text,
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(self.stamp(line.at)).monospace().small().color(p.text3));
                    let took = line.task.as_ref().map(|task| task.took());
                    if took == Some(None) {
                        ui.add(egui::Spinner::new().size(12.0).color(p.accent));
                    }
                    ui.label(RichText::new(&line.text).color(color));
                    // Instant steps need no time.
                    if let Some(took) = took.flatten().filter(|took| took.as_millis() >= 100) {
                        ui.label(RichText::new(format!("{:.1} s", took.as_secs_f32())).small().color(p.text3));
                    }
                });
            }
            if latest {
                ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
            }
        });
    }
}

fn viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("log_window")
}

impl App {
    pub(super) fn open_log(&mut self) {
        if self.log.open {
            self.ctx.send_viewport_cmd_to(viewport_id(), egui::ViewportCommand::Minimized(false));
            self.ctx.send_viewport_cmd_to(viewport_id(), egui::ViewportCommand::Focus);
        } else {
            self.log.open = true;
            self.log.scroll_latest = true;
        }
    }

    pub(super) fn log_window(&mut self, image: Option<(&egui::TextureHandle, f32)>) {
        if !self.log.open {
            return;
        }
        let builder = egui::ViewportBuilder::default()
            .with_title(format!("{} — {}", crate::APP_NAME, t(k::log::TITLE)))
            .with_inner_size([720.0, 400.0])
            .with_min_inner_size([320.0, 160.0])
            .with_transparent(self.settings.transparent)
            .with_resizable(true);
        let surface = chrome::Surface {
            backdrop: if self.settings.backdrop.is_os() { Backdrop::Wallpaper } else { self.settings.backdrop },
            transparent: self.settings.transparent,
            custom_frame: false,
            image,
        };
        self.ctx.show_viewport_immediate(viewport_id(), builder, |ui, _class| {
            if ui.input(|i| i.viewport().close_requested()) {
                self.log.open = false;
                return;
            }
            chrome::paint_window(ui.ctx(), &surface);
            egui::CentralPanel::no_frame().show(ui, |ui| {
                egui::Frame::NONE.inner_margin(12).show(ui, |ui| self.log.contents(ui, self.settings.log_level));
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_changes_refilter_history_and_only_affect_future_file_entries() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = Log::with_writer(writer::Writer::start(dir.path().to_owned()));
        log.push(Kind::Info, "before", LogLevel::Warning);
        log.push(Kind::Warning, "warning", LogLevel::Warning);
        assert_eq!(log.visible(LogLevel::Warning).count(), 1);
        log.push(Kind::Info, "after", LogLevel::Info);
        log.push(Kind::Debug, "details", LogLevel::Info);
        assert_eq!(log.visible(LogLevel::Info).count(), 3);
        assert_eq!(log.visible(LogLevel::Debug).count(), 4);
        drop(log);

        let saved: String = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| std::fs::read_to_string(entry.unwrap().path()).unwrap())
            .collect();
        assert!(saved.contains("[WARN] warning"));
        assert!(saved.contains("[INFO] after"));
        assert!(!saved.contains("before"));
        assert!(!saved.contains("details"));
    }

    #[test]
    fn live_usvfs_is_filterable_without_a_file_writer() {
        let mut log = Log::with_writer(None);
        let sink = log.usvfs_sink();
        for text in ["[D] <12> debug", "[I] <12> info", "[W] <12> warning", "[E] <12> error"] {
            sink(text);
        }
        log.poll_usvfs();
        log.poll_usvfs();
        assert_eq!(log.visible(LogLevel::Debug).count(), 4);
        assert_eq!(log.visible(LogLevel::Info).count(), 3);
        assert_eq!(log.visible(LogLevel::Warning).count(), 2);
        assert_eq!(log.visible(LogLevel::Error).next().unwrap().text, "[USVFS] [E] <12> error");
    }

    #[test]
    fn bursts_keep_the_newest_messages() {
        let mut log = Log::with_writer(None);
        log.push(Kind::Info, "old", LogLevel::Info);
        let sink = log.usvfs_sink();
        for _ in 0..KEEP {
            sink("[D] repeated");
        }
        sink("[E] final");
        log.poll_usvfs();
        assert_eq!(log.lines.len(), KEEP);
        assert_eq!(log.lines.back().unwrap().text, "[USVFS] [E] final");
    }
}
