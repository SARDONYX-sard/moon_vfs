//! Storing the executables window's edits without a Save button.
//!
//! A switch, a choice or a moved row is stored at once. Text is stored when its field loses the
//! focus, so half a title or path never is; closing the window or the app stores it too.

use moon_core::instance::{Executable, ProgramLibraries};

use super::ExecutablesWindow;
use crate::app::App;

impl ExecutablesWindow {
    /// Whether to store the programs now. `typing`: a text field has the focus.
    fn due(&self, typing: bool, closing: bool) -> bool {
        self.programs != self.saved && (closing || (!typing && self.failed.as_ref() != Some(&self.programs)))
    }

    /// Back to the programs the window opened with.
    pub(super) fn revert(&mut self) {
        self.programs.clone_from(&self.opened);
        self.selected = self.selected.min(self.programs.len().saturating_sub(1));
    }

    fn libraries(&self) -> Vec<ProgramLibraries> {
        self.programs
            .iter()
            .map(|p| ProgramLibraries {
                stored_title: p.stored_title.clone(),
                title: p.exe.title.clone(),
                libraries: p.libraries.clone(),
            })
            .collect()
    }
}

impl App {
    /// Store the window's edits when it is time to. Returns whether edits are still unsaved
    /// while `closing`: the window then stays open for another try.
    pub(super) fn autosave_executables(&mut self, state: &mut ExecutablesWindow, closing: bool) -> bool {
        if !state.due(self.ctx.text_edit_focused(), closing) {
            return false;
        }
        // As every change of the instance: not while a plugin edits a mod. Tried again after it.
        if self.mod_edit_is_running() {
            return closing;
        }

        match self.store_executables(state) {
            Ok(()) => {
                state.saved.clone_from(&state.programs);
                state.failed = None;
                false
            }
            Err(e) => {
                state.failed = Some(state.programs.clone());
                self.error(e.to_string());
                closing
            }
        }
    }

    /// The app ends: keep what is still being typed.
    pub(crate) fn save_open_executables(&mut self) {
        if let Some(mut state) = self.executables.take() {
            self.autosave_executables(&mut state, true);
        }
    }

    fn store_executables(&mut self, state: &ExecutablesWindow) -> moon_core::Result<()> {
        let Some(session) = &mut self.session else { return Ok(()) };
        let instance = &mut session.instance;
        instance.save_forced_libraries(&state.profile, &state.libraries(), &state.forced)?;

        let mut config = instance.config.clone();
        config.executables = state.programs.iter().map(|p| p.exe.clone()).collect();
        config.selected_program =
            follow_rename(config.selected_program, &instance.config.executables, &config.executables);
        let previous = std::mem::replace(&mut instance.config, config);
        if let Err(e) = instance.save() {
            instance.config = previous;
            return Err(e);
        }

        self.run_index = instance.config.selected_program_index();
        self.exe_icons.refresh();
        Ok(())
    }
}

/// The run list's selection is stored by title: the new title when that program was renamed.
/// A rename is stored by itself, so the program is still in its row.
fn follow_rename(selected: Option<String>, old: &[Executable], new: &[Executable]) -> Option<String> {
    let title = selected?;
    if old.len() != new.len() || new.iter().any(|e| e.title == title) {
        return Some(title);
    }
    let row = old.iter().position(|e| e.title == title);
    Some(row.map_or(title, |row| new[row].title.clone()))
}

#[cfg(test)]
mod tests {
    use super::{super::editor::Program, *};

    fn window(titles: &[&str]) -> ExecutablesWindow {
        let programs: Vec<_> =
            executables(titles).into_iter().map(|exe| Program { exe, ..Program::default() }).collect();
        ExecutablesWindow {
            saved: programs.clone(),
            opened: programs.clone(),
            programs,
            forced: Default::default(),
            failed: None,
            instance: String::new(),
            profile: String::new(),
            selected: 0,
            output_mod: Default::default(),
        }
    }

    fn executables(titles: &[&str]) -> Vec<Executable> {
        titles.iter().map(|t| Executable { title: (*t).into(), ..Executable::default() }).collect()
    }

    #[test]
    fn text_waits_for_the_end_of_typing_and_a_failure_for_a_change() {
        let mut w = window(&["A"]);
        assert!(!w.due(false, false) && !w.due(false, true));

        w.programs[0].exe.title.push('b');
        assert!(!w.due(true, false), "still typing");
        assert!(w.due(false, false) && w.due(true, true));

        w.failed = Some(w.programs.clone());
        assert!(!w.due(false, false), "would repeat the error every frame");
        assert!(w.due(false, true), "closing tries once more");
        w.programs[0].exe.title.push('c');
        assert!(w.due(false, false));
    }

    #[test]
    fn reverting_is_stored_like_any_change() {
        let mut w = window(&["A", "B"]);
        w.programs.push(Program::default());
        w.saved.clone_from(&w.programs);
        w.selected = 2;

        w.revert();
        assert_eq!((w.programs.len(), w.selected), (2, 1));
        assert!(w.due(false, false));
    }

    #[test]
    fn the_selection_follows_a_renamed_program() {
        let old = executables(&["A", "B"]);
        let follow = |new: &[&str]| follow_rename(Some("B".into()), &old, &executables(new)).unwrap();
        assert_eq!(follow(&["A", "C"]), "C");
        assert_eq!(follow(&["B", "A"]), "B", "moved");
        assert_eq!(follow(&["A"]), "B", "removed: the run list falls back by itself");
    }
}
