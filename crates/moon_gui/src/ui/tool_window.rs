//! The window of a tool plugin chosen in Tools › Tool plugins (MO2's tool plugins).

use crate::plugin_api::PanelCtx;

use crate::app::{Action, App};

impl App {
    /// Open the tool `id` (it reads what it shows now).
    pub(crate) fn open_tool(&mut self, id: &'static str) {
        let Some(session) = &self.session else { return };
        if let Some(tool) = self.registry.tools_mut().iter_mut().find(|t| t.id() == id) {
            tool.open(session);
            self.tool = Some(id);
        }
    }

    pub(super) fn tool_window(&mut self) {
        let transfers = self.transfers();
        let (Some(id), Some(session)) = (self.tool, &self.session) else { return };
        let Some(tool) = self.registry.tools_mut().iter_mut().find(|t| t.id() == id) else { return };
        let mut open = true;
        let mut requests = Vec::new();
        let lists_before = self.settings.lists.clone();
        egui_glass::GlassWindow::new("tool", tool.title().to_owned()).size(720.0, 0.0).tall().show(
            &self.ctx,
            &mut open,
            |ui| {
                let mut ctx = PanelCtx {
                    follow_origin: self.settings.follow_origin,
                    plugin_records: self.settings.plugin_records,
                    session,
                    selection: self.selection.ids(),
                    overwrite: self.overwrite_selected,
                    editor_vim: self.settings.editor_vim,
                    generation: self.rows.generation(),
                    requests: &mut requests,
                    lists: &mut self.settings.lists,
                    sorting_plugins: self.sorting,
                    transfers: &transfers,
                    downloads_finished: self.downloads.finished,
                };
                tool.ui(ui, &mut ctx);
            },
        );
        self.pending_requests.extend(requests);
        if self.settings.lists != lists_before {
            self.actions.push(Action::SaveSettings);
        }
        if !open {
            self.tool = None;
        }
    }
}
