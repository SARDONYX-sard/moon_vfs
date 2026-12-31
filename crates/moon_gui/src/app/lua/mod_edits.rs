//! Edits an `installed` event or a tool asked for: applied one batch after the other, once no
//! job or game uses the mods (the next install of a queue may have started meanwhile).

use std::{collections::VecDeque, path::PathBuf};

use moon_core::{ModId, ModKind, Session};
use moon_lua::{EditBatch, FileEdit, Listing, ModTarget, Reach};

use super::{
    super::App,
    mod_action::{apply, permits_mod_edit},
    path,
};
use crate::jobs::Done;

#[derive(Debug, Default)]
pub(crate) struct ModEdits {
    waiting: VecDeque<Waiting>,
    pub(super) applying: bool,
}

#[derive(Debug)]
struct Waiting {
    plugin: String,
    /// `snapshot::Instance::dir` of the call.
    instance: String,
    reach: Reach,
    batch: EditBatch,
}

/// How a batch went.
#[derive(Debug)]
pub(crate) struct Edited {
    plugin: String,
    success: String,
    changed: Vec<ModId>,
    /// `mod: reason` of each mod left as it was.
    errors: Vec<String>,
}

/// One mod of a batch, with all the job needs.
struct Target {
    id: ModId,
    name: String,
    root: PathBuf,
    files: Vec<String>,
    edits: Vec<FileEdit>,
}

pub(super) fn file_list(session: &Session, id: ModId) -> Vec<String> {
    session.files(id).into_iter().flat_map(|files| files.iter()).map(|file| file.rel.to_string()).collect()
}

/// The regular mods for a tool; their paths are copied on the plugin thread.
pub(super) fn listing(session: &Session) -> Listing {
    let regular = session.mods().entries().iter().filter(|e| e.kind == ModKind::Regular);
    let mods: Vec<_> = regular.filter_map(|e| Some((e.name.clone(), session.shared_files(e.id)?))).collect();
    Box::new(move || {
        let files = |files: &moon_overlay::ModFiles| files.iter().map(|file| file.rel.to_string()).collect();
        mods.into_iter().map(|(name, scan)| ModTarget { name, files: files(&scan) }).collect()
    })
}

/// The mods of `batch` in the open session, and an error for each that is gone.
fn targets(session: &Session, batch: Vec<(String, Vec<FileEdit>)>) -> (Vec<Target>, Vec<String>) {
    let (mut found, mut errors) = (Vec::new(), Vec::new());
    for (name, edits) in batch {
        match session.mods().find(&name).filter(|e| e.kind == ModKind::Regular) {
            Some(entry) => found.push(Target {
                id: entry.id,
                root: session.mod_dir(&entry.dir_name()),
                files: file_list(session, entry.id),
                name,
                edits,
            }),
            None => errors.push(format!("{name}: no such mod")),
        }
    }
    (found, errors)
}

fn run(targets: Vec<Target>, mut errors: Vec<String>, plugin: String, success: String) -> Edited {
    let mut changed = Vec::new();
    for Target { id, name, root, files, edits } in targets {
        match apply(&root, &files, edits) {
            Ok(()) => changed.push(id),
            Err(e) => errors.push(format!("{name}: {e}")),
        }
    }
    Edited { plugin, success, changed, errors }
}

impl App {
    pub(super) fn queue_lua_edits(&mut self, plugin: String, instance: String, reach: Reach, batch: EditBatch) {
        if let Some(lua) = &mut self.lua {
            lua.edits.waiting.push_back(Waiting { plugin, instance, reach, batch });
        }
    }

    /// Start the next batch when nothing else uses the mods.
    pub(in crate::app) fn poll_lua_edits(&mut self) {
        if self.lua.as_ref().is_none_or(|lua| lua.edits.waiting.is_empty())
            || self.jobs.is_busy()
            || self.running.is_some()
            || self.mod_edit_is_running()
        {
            return;
        }
        let Some(lua) = &mut self.lua else { return };
        let Some(Waiting { plugin, instance, reach, batch }) = lua.edits.waiting.pop_front() else { return };
        // The user may have opened another instance or taken the permission back since.
        let allowed = permits_mod_edit(&lua.plugins, &lua.stored, &plugin, reach);
        let open = self.session.as_ref().filter(|s| path(s.instance.config.base(s.instance.dir())) == instance);
        let Some(session) = open.filter(|_| allowed) else {
            self.error(format!("Plugin {plugin}: the instance or the permission changed; no mod was edited"));
            return;
        };

        let (targets, errors) = targets(session, batch.mods);
        let success = batch.success;
        lua.edits.applying =
            self.jobs.spawn_quiet("mod file edits", move || Done::LuaModsEdited(run(targets, errors, plugin, success)));
        if !lua.edits.applying {
            self.error("Could not start the mod edit job");
        }
    }

    pub(in crate::app) fn lua_mods_edited(&mut self, edited: Edited) {
        if let Some(lua) = &mut self.lua {
            lua.edits.applying = false;
        }
        // Opening another instance waits while a batch is applied: the ids are of this session.
        if let Some(session) = self.session.as_mut().filter(|_| !edited.changed.is_empty()) {
            session.rescan_mods(&edited.changed);
            self.rows.invalidate();
        }
        if edited.errors.is_empty() {
            self.info(edited.success);
        }
        for error in edited.errors {
            self.error(format!("Plugin {}: {error}", edited.plugin));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mod_that_fails_does_not_stop_the_others() {
        let tmp = tempfile::tempdir().unwrap();
        let target = |id: u32, name: &str, to: &str| {
            let root = tmp.path().join(name);
            std::fs::create_dir(&root).unwrap();
            std::fs::write(root.join("a_KID.ini"), name).unwrap();
            let edits = vec![FileEdit { from: "a_KID.ini".into(), to: to.into(), replace: Vec::new() }];
            Target { id: ModId(id), name: name.into(), root, files: vec!["a_KID.ini".into()], edits }
        };
        let targets = vec![target(1, "bad", "../a.ini"), target(2, "good", "KID/a_KID.ini")];
        let edited = run(targets, Vec::new(), "p".into(), "moved".into());
        assert_eq!(edited.changed, [ModId(2)]);
        assert!(edited.errors.len() == 1 && edited.errors[0].starts_with("bad: "), "{:?}", edited.errors);
        assert_eq!(std::fs::read(tmp.path().join("good/KID/a_KID.ini")).unwrap(), b"good");
        assert!(tmp.path().join("bad/a_KID.ini").exists());
    }
}
