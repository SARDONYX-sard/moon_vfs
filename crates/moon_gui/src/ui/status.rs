//! The status bar: the last message with an icon (a spinner while its work runs), and a
//! pulsing dot while other jobs run. Messages stay here rather than in toasts: scans and
//! installs report often, and cards over the list would get in the way. Left of them the number
//! of problems of the profile (see `problems`).

use std::time::Duration;

use egui::{Align, Layout, Margin, RichText};
use egui_glass::{
    Palette,
    widgets::{self, ToastLevel},
};
use moon_core::session::ImportProgress;
use moon_i18n::{k, t, tf};

use crate::{
    app::{Action, App},
    settings::LogLevel,
};

/// Info and success messages stay this long, then fade; errors and work in progress stay.
const LIFE: Duration = Duration::from_secs(10);
const FADE: Duration = Duration::from_secs(2);

impl App {
    pub(super) fn status_bar(&mut self, ui: &mut egui::Ui) {
        let p = Palette::get(&self.ctx);
        egui::Panel::bottom("status")
            .exact_size(26.0)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.inner_margin(Margin::symmetric(12, 0)))
            .show(ui, |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 26.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        if !self.settings.show_menu_bar
                            && ui
                                .add(super::icons::small(super::icons::Icon::Menu))
                                .on_hover_text(t(k::menu::view::RESTORE_MENU))
                                .clicked()
                        {
                            self.settings.show_menu_bar = true;
                            self.actions.push(Action::SaveSettings);
                        }
                        self.log_controls(ui);
                        super::problems::counter(ui, &p, &mut self.problems);
                        if let Some(progress) = self.jobs.import_progress() {
                            show_import_progress(ui, &progress);
                            return;
                        }
                        let task = self.jobs.tasks.current();
                        // A message older than the work in progress is no longer news.
                        let message =
                            self.status.as_ref().filter(|s| task.as_ref().is_none_or(|(task, _)| s.at > task.started));
                        if let Some((task, others)) = &task {
                            let share = if message.is_some() { 0.6 } else { 1.0 };
                            super::task_line::show(ui, task, *others, ui.available_width() * share);
                        }
                        let busy_message = self.status.as_ref().is_some_and(|s| s.level == ToastLevel::Busy);
                        if self.jobs.is_busy() && !busy_message && task.is_none() {
                            widgets::dot(ui, p.accent, true);
                        }
                        let mut dismiss = false;
                        if let Some(status) = message {
                            let alpha = match status.level {
                                ToastLevel::Error | ToastLevel::Busy => 1.0,
                                ToastLevel::Info | ToastLevel::Success => {
                                    let left = LIFE.saturating_sub(status.at.elapsed()).as_secs_f32();
                                    (left / FADE.as_secs_f32()).min(1.0)
                                }
                            };
                            if alpha > 0.0 {
                                let (icon, text) = match status.level {
                                    ToastLevel::Error => (p.danger, p.danger),
                                    ToastLevel::Success => (p.ok, p.text),
                                    ToastLevel::Info | ToastLevel::Busy => (p.accent, p.text),
                                };
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if status.level == ToastLevel::Busy {
                                    ui.add(egui::Spinner::new().size(13.0).color(icon));
                                } else {
                                    widgets::notice_icon_sized(ui, status.level, icon.gamma_multiply(alpha), 14.0);
                                }
                                let label = egui::Label::new(
                                    RichText::new(&status.text).size(12.0).color(text.gamma_multiply(alpha)),
                                )
                                .truncate()
                                .sense(egui::Sense::click());
                                let response = ui.add(label);
                                // An error stays until read: a click clears it.
                                if status.level == ToastLevel::Error
                                    && response
                                        .on_hover_ui(egui_glass::frost::tooltip_contents(|ui| {
                                            ui.label(t(k::status::CLICK_TO_DISMISS));
                                        }))
                                        .clicked()
                                {
                                    dismiss = true;
                                }
                                if alpha < 1.0 {
                                    ui.ctx().request_repaint();
                                } else if matches!(status.level, ToastLevel::Info | ToastLevel::Success) {
                                    ui.ctx().request_repaint_after(
                                        LIFE.saturating_sub(FADE).saturating_sub(status.at.elapsed()),
                                    );
                                }
                            }
                        }
                        if dismiss {
                            self.status = None;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if let Some(session) = &self.session {
                                let enabled = session.mods().active_layers().count();
                                ui.label(
                                    RichText::new(tf(
                                        k::status::COUNTS,
                                        &[
                                            ("active", &enabled.to_string()),
                                            ("mods", &session.mods().len().to_string()),
                                            ("files", &session.overlay().len().to_string()),
                                        ],
                                    ))
                                    .size(11.5)
                                    .color(p.text3),
                                );
                                sync_status(ui, &p, &self.follows, &session.profile.name);
                            }
                            if let Some(client) = &self.nexus.client {
                                api_counter(ui, &p, client.rate_limit());
                            }
                        });
                    },
                );
            });
    }

    fn log_controls(&mut self, ui: &mut egui::Ui) {
        let level = &mut self.settings.log_level;
        let before = *level;
        let label = |value| match value {
            LogLevel::Debug => "Debug",
            LogLevel::Info => "Info",
            LogLevel::Warning => "Warning",
            LogLevel::Error => "Error",
        };
        egui::ComboBox::from_id_salt("log_level")
            .width(84.0)
            .selected_text(label(*level))
            .show_ui(
                ui,
                egui_glass::frost::menu_contents(|ui| {
                    for value in [LogLevel::Debug, LogLevel::Info, LogLevel::Warning, LogLevel::Error] {
                        ui.selectable_value(level, value, label(value));
                    }
                }),
            )
            .response
            .on_hover_text(t(k::log::LEVEL_HINT));
        if *level != before {
            self.actions.push(Action::SaveSettings);
        }
        if ui.add(egui_glass::Button::new(t(k::log::TITLE)).small()).on_hover_text(t(k::status::VIEW_LOG)).clicked() {
            self.open_log();
        }
        ui.separator();
    }
}

/// Whom the open profile follows (`<profile>に順序同期`, green) and how many follow it
/// (accent): out of the list's way, still always in sight.
fn sync_status(ui: &mut egui::Ui, p: &Palette, follows: &crate::app::follows::Follows, open: &str) {
    let followers: Vec<&str> = follows.followers_of(open).collect();
    if !followers.is_empty() {
        ui.separator();
        let n = followers.len().to_string();
        ui.label(RichText::new(tf(k::status::SYNC_FOLLOWERS, &[("n", &n)])).size(11.5).color(p.accent)).on_hover_ui(
            egui_glass::frost::tooltip_contents(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(tf(k::status::SYNC_FOLLOWERS, &[("n", &n)])).strong().color(p.accent));
                    ui.separator();

                    ui.spacing_mut().item_spacing.y = 5.0;
                    for name in &followers {
                        ui.horizontal_top(|ui| {
                            ui.label(RichText::new("•").color(p.text3));
                            ui.add(egui::Label::new(*name).wrap());
                        });
                    }
                });
            }),
        );
    }
    if let Some(source) = follows.source_of(open) {
        ui.separator();
        ui.label(RichText::new(tf(k::status::SYNCED_TO, &[("name", source)])).size(11.5).color(p.ok)).on_hover_ui(
            egui_glass::frost::tooltip_contents(|ui| {
                ui.label(t(k::profiles::SYNC_ORDER_HINT));
            }),
        );
    }
}

/// MO2's "API: D: 19995 | H: 499": Nexus requests left today and this hour, turning to a
/// warning color when few are left (update checks of a large list use hundreds).
fn api_counter(ui: &mut egui::Ui, p: &Palette, limit: moon_nexus::RateLimit) {
    let left = |n: Option<u32>| n.map_or_else(|| "—".to_owned(), |n| n.to_string());
    let low = limit.daily.zip(limit.hourly).is_some_and(|(d, h)| d.min(h) < 50);
    let color = if low { p.warn } else { p.text3 };
    ui.separator();
    ui.label(
        RichText::new(format!("API  D: {}  H: {}", left(limit.daily), left(limit.hourly))).size(11.5).color(color),
    )
    .on_hover_ui(egui_glass::frost::tooltip_contents(|ui| {
        ui.label(t(k::status::NEXUS_MODS_REQUESTS_LEFT_TODAY_D_AND_THIS_HOUR_H));
    }));
}

fn show_import_progress(ui: &mut egui::Ui, progress: &ImportProgress) {
    ui.add(egui::Spinner::new().size(13.0));
    let (done, total, name) = match progress {
        ImportProgress::Planning => {
            ui.label(t(k::status::IMPORT_PLANNING));
            return;
        }
        ImportProgress::Linking { done, total, name } => (*done, *total, name.as_str()),
        ImportProgress::Rescanning { done, total } => (*done, *total, t(k::status::IMPORT_RESCAN)),
    };
    #[expect(clippy::cast_precision_loss, reason = "A fraction of the mod count for a progress bar")]
    let fraction = done as f32 / total as f32;
    ui.add(egui::ProgressBar::new(fraction).desired_width(100.0).desired_height(8.0));
    let text = tf(
        k::status::IMPORT_PROGRESS,
        &[
            ("done", &done.to_string()),
            ("total", &total.to_string()),
            ("left", &total.saturating_sub(done).to_string()),
            ("name", name),
        ],
    );
    ui.add(egui::Label::new(RichText::new(text).size(12.0)).truncate());
}
