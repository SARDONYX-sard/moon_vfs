//! The problems of the open profile, kept for the status bar and the problems panel, and the
//! way from a problem to the plugin or mod it is about.

use moon_core::{ModId, Problem, Session};

use super::App;

/// The side panel tab with the load order.
const PLUGINS_TAB: &str = "plugins";

#[derive(Debug, Default)]
pub(crate) struct Problems {
    /// The panel above the status bar is open.
    pub open: bool,
    /// The list's generation and load order `items` was found for; `None` to look again.
    key: Option<(u64, u64)>,
    items: Vec<Problem>,
}

impl Problems {
    pub(crate) fn items(&self) -> &[Problem] {
        &self.items
    }

    /// How many (errors, warnings).
    pub(crate) fn counts(&self) -> (usize, usize) {
        // Errors come first in the list.
        let errors = self.items.partition_point(Problem::is_error);
        (errors, self.items.len().saturating_sub(errors))
    }

    /// Look for problems again if the mods or the load order changed since the last frame.
    /// Hashing the load order (100-2000 names) is what the Plugins tab does each frame too.
    fn refresh(&mut self, session: &Session, generation: u64) {
        let key = Some((generation, crate::builtin::order_hash(session)));
        if self.key != key {
            self.items = session.problems();
            self.key = key;
        }
    }
}

impl App {
    pub(crate) fn refresh_problems(&mut self) {
        match &self.session {
            Some(session) => self.problems.refresh(session, self.rows.generation()),
            None => self.problems = Problems::default(),
        }
    }

    /// Open the Plugins tab at a plugin, and select the mod it comes from.
    pub(super) fn show_plugin(&mut self, name: &str) {
        // The user may have hidden the tab.
        self.settings.hidden_tabs.retain(|tab| tab != PLUGINS_TAB);
        PLUGINS_TAB.clone_into(&mut self.settings.side_tab);
        self.actions.push(super::Action::SaveSettings);

        if let Some(panel) = self.registry.panels_mut().iter_mut().find(|p| p.id() == PLUGINS_TAB) {
            panel.show_item(name);
        }
        let origin = self.session.as_ref().and_then(|session| {
            let plugins = session.plugins().plugins();
            plugins.iter().find(|p| p.name.eq_ignore_ascii_case(name))?.origin
        });
        if let Some(id) = origin {
            self.show_mod(id);
        }
    }

    /// Select a mod and bring its row into view, whatever hides it: a filter or a folded
    /// separator.
    pub(super) fn show_mod(&mut self, id: ModId) {
        let Some(session) = &self.session else { return };
        let view = &mut self.settings.view;
        if view.is_filtered() && !self.rows.visible_ids().contains(&id) {
            view.filter.clear();
            view.clear_details();
        }
        if view.unfold_to(id, session.mods()) {
            self.save_collapsed();
        }
        self.selection.click(id, false, false, &[]);
        self.rows.reveal(id);
    }

    pub(super) fn forget_plugins(&mut self, names: &[String]) {
        let Some(session) = &mut self.session else { return };
        let result = session.forget_plugins(names);
        self.problems.key = None;
        if let Err(e) = result {
            self.error(e.to_string());
        }
    }
}
