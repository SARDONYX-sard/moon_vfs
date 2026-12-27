//! Updating mods from Nexus: find the file that replaces the installed one, let the user
//! confirm the list (`ui::mod_updates`), then download and install one after another.
//!
//! Only premium accounts get download links from the API. For the others the file's page is
//! opened, one at a time; the `nxm://` link of its button then goes on here by itself.

use std::{collections::hash_map::Entry, path::PathBuf};

use moon_core::{
    ModId, ModMeta,
    install::{Guess, OnExisting, download_meta, installed_files},
};
use moon_i18n::{k, t, tf};
use moon_nexus::{Error, FileInfo, Installed, NxmLink, Plan, Reason};

use super::{Action, App};
use crate::jobs::Done;

/// What the user decides about a mod's updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpdateRule {
    /// Skip the version on Nexus now; a later one is told again.
    Ignore,
    Unignore,
    /// Keep the installed version, whatever comes.
    Pin,
    Unpin,
}

impl UpdateRule {
    /// Whether the rule changes something for a mod: what the menu offers.
    pub(crate) fn fits(self, meta: &ModMeta) -> bool {
        match self {
            Self::Ignore => meta.update_available(),
            Self::Unignore => meta.update_ignored() && !meta.pinned,
            Self::Pin => meta.nexus_id.is_some() && !meta.pinned,
            Self::Unpin => meta.pinned,
        }
    }

    pub(super) fn apply(self, meta: &mut ModMeta) {
        if !self.fits(meta) {
            return;
        }
        match self {
            Self::Ignore => meta.ignored_version.clone_from(&meta.newest_version),
            Self::Unignore => meta.ignored_version.clear(),
            Self::Pin => meta.pinned = true,
            Self::Unpin => meta.pinned = false,
        }
    }
}

/// A mod to look up.
struct Candidate {
    name: String,
    nexus_id: u64,
    version: String,
    dir: PathBuf,
    archive: Option<PathBuf>,
}

/// What was found for a mod.
#[derive(Debug)]
pub(crate) struct Planned {
    pub name: String,
    pub nexus_id: u64,
    /// The installed version.
    pub version: String,
    pub plan: Plan,
}

/// The plans of an instance's mods.
#[derive(Debug)]
pub(crate) struct Plans {
    pub instance: String,
    /// The game's name on Nexus.
    pub game: String,
    pub mods: Vec<Planned>,
}

/// An update the user confirmed.
#[derive(Debug, Clone)]
pub(crate) struct Update {
    pub name: String,
    pub nexus_id: u64,
    pub file: Box<FileInfo>,
    pub merge: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    Waiting,
    /// Its page is open in the browser: the link of its button is awaited.
    Opened,
    /// Downloading, by the id of the download.
    Downloading(u64),
    Ready(PathBuf),
}

#[derive(Debug)]
struct Queued {
    instance: String,
    game: String,
    update: Update,
    state: State,
}

/// Mod updates in progress.
#[derive(Debug, Default)]
pub(crate) struct ModUpdates {
    planning: bool,
    /// The list to confirm, when open.
    pub window: Option<crate::ui::mod_updates::UpdateWindow>,
    queue: Vec<Queued>,
}

impl ModUpdates {
    /// The queued update that download `id` (of file `file_id` of mod `mod_id`) is for: it
    /// waits for the download then.
    fn started(&mut self, game: &str, mod_id: u64, file_id: u64, id: u64) {
        let waits = |q: &&mut Queued| {
            matches!(q.state, State::Waiting | State::Opened)
                && q.game.eq_ignore_ascii_case(game)
                && (q.update.nexus_id, q.update.file.file_id) == (mod_id, file_id)
        };
        if let Some(queued) = self.queue.iter_mut().find(waits) {
            queued.state = State::Downloading(id);
        }
    }

    /// Download `id` ended; a failed or cancelled one takes its update along.
    fn ended(&mut self, id: u64, archive: Option<PathBuf>) {
        let Some(at) = self.queue.iter().position(|q| q.state == State::Downloading(id)) else { return };
        match archive {
            Some(archive) => self.queue[at].state = State::Ready(archive),
            None => {
                self.queue.remove(at);
            }
        }
    }

    /// The next update of `instance` to download, unless one is under way. `premium`: a page
    /// needs no click, so the downloads themselves go one by one.
    fn next(&self, instance: &str, premium: bool) -> Option<usize> {
        let busy = self.queue.iter().any(|q| match q.state {
            State::Opened => true,
            State::Downloading(_) => premium,
            State::Waiting | State::Ready(_) => false,
        });
        if busy {
            return None;
        }
        self.queue.iter().position(|q| q.state == State::Waiting && q.instance == instance)
    }

    fn take_ready(&mut self, instance: &str) -> Option<(Update, PathBuf)> {
        let at = self.queue.iter().position(|q| matches!(q.state, State::Ready(_)) && q.instance == instance)?;
        let queued = self.queue.remove(at);
        let State::Ready(archive) = queued.state else { return None };
        Some((queued.update, archive))
    }
}

/// The page of a mod's files; with a file: its "Mod Manager Download" page.
pub(crate) fn files_url(game: &str, mod_id: u64, file_id: Option<u64>) -> String {
    let file = file_id.map(|id| format!("&file_id={id}&nmm=1")).unwrap_or_default();
    format!("https://www.nexusmods.com/{game}/mods/{mod_id}?tab=files{file}")
}

impl App {
    /// Find the updates of `only`, or of every mod the last check found one for.
    pub(crate) fn update_mods(&mut self, only: Option<&[ModId]>) {
        let Some(client) = self.nexus.client.clone() else { return self.error(t(k::nexus::DOWNLOAD_NEEDS_LOGIN)) };
        let Some(session) = &self.session else { return };
        let game = session.instance.game.nexus_domain.clone();
        if game.is_empty() || self.updates.planning {
            return;
        }
        let candidates: Vec<Candidate> = session
            .mods()
            .entries()
            .iter()
            .filter_map(|e| {
                let meta = session.meta(e.id).filter(|m| !m.pinned)?;
                let wanted = only.map_or_else(|| meta.update_available(), |ids| ids.contains(&e.id));
                let nexus_id = meta.nexus_id.filter(|_| wanted)?;
                // MO2 stores a file name (in the downloads folder) or a full path; `join` takes both.
                let archive = Some(&meta.installation_file).filter(|f| !f.is_empty());
                Some(Candidate {
                    name: e.name.clone(),
                    nexus_id,
                    version: meta.version.clone(),
                    dir: session.mod_dir(&e.dir_name()),
                    archive: archive.map(|f| session.instance.downloads_dir().join(f)),
                })
            })
            .collect();
        if candidates.is_empty() {
            return self.info(t(if only.is_some() { k::nexus::UPDATES_NO_IDS } else { k::mod_updates::CHECK_FIRST }));
        }

        let instance = session.instance.name().to_owned();
        self.info(tf(k::nexus::UPDATES_CHECKING, &[("n", &candidates.len().to_string())]));
        self.updates.planning = self.jobs.spawn_quiet("update_plans", move || {
            Done::UpdatePlans(plan_all(&client, &game, candidates).map(|mods| Plans { instance, game, mods }))
        });
    }

    pub(super) fn plans_done(&mut self, result: Result<Plans, String>) {
        self.updates.planning = false;
        let plans = match result {
            Ok(plans) => plans,
            Err(e) => return self.error(format!("Nexus: {e}")),
        };
        // Another instance was opened meanwhile: its mods are not these.
        if self.session.as_ref().is_none_or(|s| s.instance.name() != plans.instance) {
            return;
        }
        if plans.mods.iter().all(|m| m.plan == Plan::Current) {
            return self.info(t(k::mod_updates::LATEST));
        }
        let ours = std::env::current_exe().is_ok_and(|exe| moon_nexus::handler::is_registered(&exe));
        self.updates.window = Some(crate::ui::mod_updates::UpdateWindow::new(plans, self.is_premium(), ours));
    }

    fn is_premium(&self) -> bool {
        self.nexus.user.as_ref().is_some_and(|u| u.is_premium)
    }

    /// Start the confirmed updates. Ones still waiting from before are dropped: this is also
    /// the way on after a page was closed without its button pressed.
    pub(crate) fn start_updates(&mut self, instance: &str, game: &str, updates: Vec<Update>) {
        self.updates.queue.retain(|q| !matches!(q.state, State::Waiting | State::Opened));
        self.updates.queue.extend(updates.into_iter().map(|update| Queued {
            instance: instance.to_owned(),
            game: game.to_owned(),
            update,
            state: State::Waiting,
        }));
    }

    pub(super) fn update_download_started(&mut self, link: &NxmLink, id: u64) {
        self.updates.started(&link.game, link.mod_id, link.file_id, id);
    }

    pub(super) fn update_download_ended(&mut self, id: u64, archive: Option<PathBuf>) {
        self.updates.ended(id, archive);
    }

    /// Go on with the updates: install what is downloaded, download the next.
    pub(super) fn poll_updates(&mut self) {
        if self.updates.queue.is_empty() {
            return;
        }
        let Some(instance) = self.session.as_ref().map(|s| s.instance.name().to_owned()) else { return };

        // One install at a time, and none under a running game or an open question.
        let free = !self.jobs.is_busy()
            && self.running.is_none()
            && self.dialog.is_none()
            && self.fomod.is_none()
            && self.place_ask.is_none()
            && !self.mod_edit_is_running();
        if free && let Some((update, archive)) = self.updates.take_ready(&instance) {
            self.install_update(update, archive);
        }

        let premium = self.is_premium();
        let Some(at) = self.updates.next(&instance, premium) else { return };
        let queued = &mut self.updates.queue[at];
        let (game, mod_id, file_id) = (queued.game.clone(), queued.update.nexus_id, queued.update.file.file_id);
        if premium {
            let link = NxmLink { game, mod_id, file_id, key: None, expires: None, user_id: None };
            if !self.start_download(link) {
                // Not by index: a download that failed to start may be off the queue already.
                self.updates.queue.retain(|q| {
                    q.state != State::Waiting || (q.update.nexus_id, q.update.file.file_id) != (mod_id, file_id)
                });
            }
        } else {
            queued.state = State::Opened;
            let name = queued.update.name.clone();
            self.ctx.open_url(egui::OpenUrl::new_tab(files_url(&game, mod_id, Some(file_id))));
            self.info(tf(k::mod_updates::PRESS_BUTTON, &[("name", &name)]));
        }
    }

    fn install_update(&mut self, update: Update, archive: PathBuf) {
        let Some(session) = &self.session else { return };
        // Removed, renamed or pinned during the download: do not go against that.
        let same = session
            .mods()
            .find(&update.name)
            .is_some_and(|e| session.meta(e.id).is_some_and(|m| !m.pinned && m.nexus_id == Some(update.nexus_id)));
        if !same {
            return self.error(tf(k::mod_updates::MOD_GONE, &[("name", &update.name)]));
        }
        self.install_near = None;
        self.install_chain = 0;
        let guess = Guess { name: update.name, version: update.file.version, nexus_id: Some(update.nexus_id) };
        self.apply(Action::Install(archive, guess, OnExisting::Update { merge: update.merge }));
    }
}

/// Ask for the files of every page once.
fn plan_all(client: &moon_nexus::Client, game: &str, candidates: Vec<Candidate>) -> Result<Vec<Planned>, String> {
    let mut pages = rustc_hash::FxHashMap::default();
    let mut planned = Vec::with_capacity(candidates.len());
    for c in candidates {
        if let Entry::Vacant(entry) = pages.entry(c.nexus_id) {
            let page = match client.files(game, c.nexus_id) {
                Ok(files) => Some(files),
                Err(Error::NotFound | Error::Forbidden(_)) => None,
                Err(e) => return Err(e.to_string()),
            };
            entry.insert(page);
        }
        let plan = match pages.get(&c.nexus_id) {
            Some(Some(files)) => files.plan(&installed(&c)),
            _ => Plan::Manual(Reason::NoPage),
        };
        planned.push(Planned { name: c.name, nexus_id: c.nexus_id, version: c.version, plan });
    }
    Ok(planned)
}

/// What the mod folder, else the archive it came from, tells of the installed files.
fn installed(c: &Candidate) -> Installed {
    let recorded: Vec<u64> = installed_files::read(&c.dir).into_iter().map(|(_, file)| file).collect();
    let complete = !recorded.is_empty();
    let from_archive = || c.archive.as_deref().and_then(download_meta::nexus_file).map(|(_, file)| file);
    let files = if complete { recorded } else { from_archive().into_iter().collect() };
    let archive = c.archive.as_deref().and_then(|p| p.file_name());
    Installed { files, complete, archive: archive.map_or_else(String::new, |n| n.to_string_lossy().into_owned()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue(files: &[u64]) -> ModUpdates {
        let queued = |&id: &u64| Queued {
            instance: "I".into(),
            game: "skyrim".into(),
            update: Update {
                name: format!("M{id}"),
                nexus_id: 1,
                file: Box::new(FileInfo { file_id: id, ..FileInfo::default() }),
                merge: false,
            },
            state: State::Waiting,
        };
        ModUpdates { queue: files.iter().map(queued).collect(), ..ModUpdates::default() }
    }

    #[test]
    fn a_link_from_the_site_goes_on_with_its_update() {
        let mut updates = queue(&[10, 11]);
        assert_eq!(updates.next("other", false), None);
        assert_eq!(updates.next("I", false), Some(0));
        updates.queue[0].state = State::Opened;
        assert_eq!(updates.next("I", false), None);

        // Another file of the page is no update of this mod.
        updates.started("skyrim", 1, 99, 4);
        assert_eq!(updates.queue[0].state, State::Opened);
        updates.started("Skyrim", 1, 10, 5);
        // The next page can open while this file downloads; API downloads go one by one.
        assert_eq!((updates.next("I", false), updates.next("I", true)), (Some(1), None));

        updates.ended(5, Some("a.7z".into()));
        assert!(updates.take_ready("other").is_none());
        let (update, archive) = updates.take_ready("I").unwrap();
        assert_eq!((update.name.as_str(), archive), ("M10", PathBuf::from("a.7z")));
    }

    #[test]
    fn rules_change_only_the_mods_they_fit() {
        let mut meta =
            ModMeta { nexus_id: Some(1), version: "1".into(), newest_version: "2".into(), ..ModMeta::default() };
        UpdateRule::Unignore.apply(&mut meta);
        UpdateRule::Ignore.apply(&mut meta);
        assert!(meta.update_ignored() && !UpdateRule::Ignore.fits(&meta));
        UpdateRule::Pin.apply(&mut meta);
        assert!(meta.pinned && !UpdateRule::Unignore.fits(&meta) && !UpdateRule::Pin.fits(&meta));
        UpdateRule::Unpin.apply(&mut meta);
        UpdateRule::Unignore.apply(&mut meta);
        assert!(meta.update_available());

        let mut latest = ModMeta { newest_version: "1".into(), ..meta };
        UpdateRule::Ignore.apply(&mut latest);
        assert_eq!(latest.ignored_version, "");
    }

    #[test]
    fn a_failed_download_does_not_stop_the_rest() {
        let mut updates = queue(&[10, 11]);
        updates.started("skyrim", 1, 10, 5);
        updates.ended(5, None);
        assert_eq!(updates.queue.len(), 1);
        assert_eq!(updates.next("I", true), Some(0));
    }
}
