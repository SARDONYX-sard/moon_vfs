//! Nexus downloads running or failed, above the archives.

use crate::plugin_api::{PanelCtx, Request};
use egui::{RichText, Ui};
use egui_glass::{Button, Palette};
use moon_i18n::{k, t, tf};

/// Nexus downloads running or failed, above the archives (MO2 lists them in place).
pub(super) fn transfers(ui: &mut Ui, p: &Palette, ctx: &mut PanelCtx<'_>) {
    if ctx.transfers.is_empty() {
        return;
    }
    egui_glass::widgets::section_label(ui, t(k::downloads::ACTIVE));
    for transfer in ctx.transfers {
        ui.horizontal(|ui| {
            let button = if transfer.error.is_some() { t(k::downloads::DISMISS) } else { t(k::downloads::CANCEL) };
            let width = ui.available_width();
            ui.vertical(|ui| {
                ui.set_width((width - 80.0).max(120.0));
                ui.label(RichText::new(transfer.task.text()).color(p.text));
                match &transfer.error {
                    Some(error) => {
                        ui.label(RichText::new(tf(k::downloads::FAILED, &[("error", error)])).small().color(p.danger));
                    }
                    None => crate::ui::task_line::show_wide(ui, &transfer.task),
                }
            });
            if ui.add(Button::new(button).small().ghost()).clicked() {
                ctx.requests.push(Request::CancelDownload(transfer.id));
            }
        });
        ui.add_space(4.0);
    }
    ui.separator();
}
