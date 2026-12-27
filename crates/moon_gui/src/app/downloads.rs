//! Nexus downloads: `nxm://` links from the command line or passed on by another process,
//! downloaded on job threads into the open instance's downloads directory (MO2's downloads
//! tab with Nexus).

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use moon_archive::Step;
use moon_i18n::{k, t, tf};
use moon_nexus::NxmLink;

use super::{App, nxm_ipc::Inbox};
use crate::jobs::{Done, Running, Task, Unit};

/// The downloads of this window.
#[derive(Debug, Default)]
pub(crate) struct Downloads {
    /// Links from other processes; `None` when listening failed.
    pub inbox: Option<Inbox>,
    /// Links that came before the Nexus login finished, or while an instance opens.
    waiting: Vec<String>,
    /// An instance being opened for a link of its game: links wait until it is open.
    pub opening: Option<String>,
    active: Vec<Active>,
    next_id: u64,
    /// Downloads finished so far: the downloads tab reads its folder again when it changes.
    pub finished: u64,
}

#[derive(Debug)]
struct Active {
    id: u64,
    task: Arc<Task>,
    /// Ends the task when dropped.
    running: Option<Running>,
    /// Set to stop it at the next chunk.
    cancel: Arc<AtomicBool>,
    /// Failed: shown until dismissed.
    error: Option<String>,
}

impl App {
    /// Start a download for `link` (as the browser passed it).
    pub(crate) fn nxm_link(&mut self, link: String) {
        // At start the saved key is still being checked, or the instance still opening.
        let starting = self.session.is_none() && self.jobs.is_busy();
        if self.nexus.checking || starting || self.downloads.opening.is_some() {
            self.downloads.waiting.push(link);
            return;
        }
        let parsed = match NxmLink::parse(&link) {
            Ok(parsed) => parsed,
            Err(e) => return self.error(e.to_string()),
        };
        if self.nexus.client.is_none() {
            return self.error(t(k::nexus::DOWNLOAD_NEEDS_LOGIN));
        }
        let current = self.session.as_ref().map(|s| &s.instance);
        let fits = current
            .is_some_and(|i| i.game.nexus_domain.is_empty() || i.game.nexus_domain.eq_ignore_ascii_case(&parsed.game));
        if !fits {
            // MO2 downloads into the open instance only; the instance of the link's game is
            // what the user means, so open it when there is one.
            if let Some(name) = self.instance_for(&parsed.game) {
                self.info(tf(k::nexus::DOWNLOAD_OPENING, &[("instance", &name)]));
                self.downloads.waiting.push(link);
                self.downloads.opening = Some(name.clone());
                self.open_instance(&name);
                return;
            }
            return match current {
                Some(i) => {
                    let args = [("game", parsed.game.as_str()), ("instance", i.name())];
                    self.error(tf(k::nexus::DOWNLOAD_OTHER_GAME, &args));
                }
                None => self.error(t(k::nexus::DOWNLOAD_NEEDS_INSTANCE)),
            };
        }
        self.start_download(parsed);
    }

    /// Download the file of `link` into the open instance; whether it started.
    pub(super) fn start_download(&mut self, link: NxmLink) -> bool {
        let (Some(session), Some(client)) = (&self.session, self.nexus.client.clone()) else { return false };
        let dir = session.instance.downloads_dir();
        let id = self.downloads.next_id;
        self.downloads.next_id = self.downloads.next_id.saturating_add(1);
        // The name comes with the first report.
        let ids = format!("{} {}/{}", link.game, link.mod_id, link.file_id);
        let running = self.jobs.tasks.start_counting(ids, Unit::Download);
        let task = Arc::clone(&running.task);
        let cancel = Arc::<AtomicBool>::default();
        self.downloads.active.push(Active {
            id,
            task: Arc::clone(&task),
            running: Some(running),
            cancel: Arc::clone(&cancel),
            error: None,
        });
        self.info(tf(k::nexus::DOWNLOAD_STARTED, &[("mod", &link.mod_id.to_string())]));
        self.update_download_started(&link, id);
        let started = self.jobs.spawn_quiet("download", move || {
            let report = |progress: moon_nexus::Progress<'_>| {
                task.rename(progress.name);
                task.report(Step { bytes: progress.received, total_bytes: progress.total, ..Step::default() });
                !cancel.load(Ordering::Relaxed)
            };
            let result = client.download(&link, &dir, &report).map_err(|e| e.to_string());
            Done::Downloaded { id, result: result.map(|d| d.archive) }
        });
        if !started {
            self.downloads.active.retain(|a| a.id != id);
            self.update_download_ended(id, None);
        }
        started
    }

    /// The instance whose game Nexus calls `domain`; the last used one first.
    fn instance_for(&self, domain: &str) -> Option<String> {
        let last = self.settings.last_instance.iter();
        last.chain(&self.instances)
            .find(|name| {
                moon_core::Instance::nexus_domain_of(&self.home, &self.games, name)
                    .is_some_and(|d| d.eq_ignore_ascii_case(domain))
            })
            .cloned()
    }

    /// Links that waited for the login or for an instance to open.
    pub(super) fn nxm_after_login(&mut self) {
        for link in std::mem::take(&mut self.downloads.waiting) {
            self.nxm_link(link);
        }
    }

    /// Links passed on by other processes since the last frame.
    pub(super) fn poll_links(&mut self) {
        let links = self.downloads.inbox.as_ref().map(Inbox::take).unwrap_or_default();
        for link in links {
            self.nxm_link(link);
        }
    }

    pub(super) fn downloaded(&mut self, id: u64, result: Result<std::path::PathBuf, String>) {
        self.update_download_ended(id, result.as_ref().ok().cloned());
        match result {
            Ok(archive) => {
                self.downloads.active.retain(|a| a.id != id);
                self.downloads.finished = self.downloads.finished.saturating_add(1);
                let name = archive.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                self.info(tf(k::nexus::DOWNLOADED, &[("name", &name)]));
            }
            Err(e) => {
                let cancelled = self.downloads.active.iter().any(|a| a.id == id && a.cancel.load(Ordering::Relaxed));
                if cancelled {
                    self.downloads.active.retain(|a| a.id != id);
                } else if let Some(active) = self.downloads.active.iter_mut().find(|a| a.id == id) {
                    active.error = Some(e.clone());
                    active.running = None;
                    let text = format!("{}: {e}", active.task.text());
                    self.error(text);
                }
            }
        }
    }

    /// Stop a running download, or forget a failed one.
    pub(crate) fn cancel_download(&mut self, id: u64) {
        if let Some(active) = self.downloads.active.iter().find(|a| a.id == id) {
            if active.error.is_some() {
                self.downloads.active.retain(|a| a.id != id);
            } else {
                active.cancel.store(true, Ordering::Relaxed);
            }
        }
    }

    /// What the downloads tab shows of the running and failed downloads.
    pub(crate) fn transfers(&self) -> Vec<crate::plugin_api::Transfer> {
        self.downloads
            .active
            .iter()
            .map(|a| crate::plugin_api::Transfer { id: a.id, task: Arc::clone(&a.task), error: a.error.clone() })
            .collect()
    }

    /// Whether a download runs: the window redraws for its progress.
    pub(super) fn downloading(&self) -> bool {
        self.downloads.active.iter().any(|a| a.error.is_none())
    }

    /// Make this program open `nxm://` links (Settings → Nexus).
    pub(crate) fn register_nxm_handler(&mut self) {
        let result = std::env::current_exe()
            .map_err(|e| e.to_string())
            .and_then(|exe| moon_nexus::handler::register(&exe).map_err(|e| e.to_string()));
        match result {
            Ok(()) => self.info(tf(k::nexus::HANDLER_REGISTERED, &[("app", crate::APP_NAME)])),
            Err(e) => self.error(e),
        }
    }
}
