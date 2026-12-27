// SPDX-License-Identifier: GPL-3.0-or-later

//! GameBanana's mods of the open game: searched, previewed and downloaded on threads of
//! their own (see `moon_reloaded::gamebanana`), shown by `ui::gamebanana`. A finished
//! download goes to the install dialog, as a downloaded archive does.

use std::{
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use moon_archive::Step;
use moon_core::moon_reloaded::{app_config, curseforge as cf, gamebanana as gb};
use rustc_hash::FxHashMap;

use super::App;
use crate::jobs::{Running, Task, Tasks, Unit};

/// A picture: being fetched, shown, or not to be had.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Picture {
    Loading,
    Ready,
    Failed,
}

/// A download of the window.
#[derive(Debug)]
pub(crate) struct Download {
    pub task: Arc<Task>,
    /// Ends the task when dropped.
    running: Option<Running>,
    /// The archive, or why it failed; `None` while it runs.
    pub result: Option<Result<PathBuf, String>>,
    /// Handed to the install dialog already.
    pub handled: bool,
}

/// What the threads write and the window reads.
#[derive(Debug, Default)]
pub(crate) struct Shared {
    pub searching: bool,
    /// A finished search: its mods, whether they follow the ones shown (a next page), or the error.
    pub found: Option<(Result<Vec<gb::Mod>, String>, bool)>,
    pub pictures: FxHashMap<String, Picture>,
    pub downloads: Vec<Download>,
}

/// Where the window's mods come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Site {
    /// GameBanana, by the game's id.
    GameBanana(u32),
    /// CurseForge, by the game's slug, with the API key.
    CurseForge { slug: String, key: String },
}

/// The mod site window (GameBanana or CurseForge).
#[derive(Debug)]
pub(crate) struct Banana {
    pub site: Site,
    pub query: String,
    /// The last page asked for (from 1).
    pub page: u32,
    pub mods: Vec<gb::Mod>,
    pub selected: Option<usize>,
    /// The preview picture shown large.
    pub picture: usize,
    pub downloads_dir: PathBuf,
    /// Where its downloads run.
    tasks: Tasks,
    pub shared: Arc<Mutex<Shared>>,
    /// Descriptions in the UI's language (see `translate`).
    pub translator: super::translate::Translator,
    /// The Google Translate code of the UI's language, set each frame.
    pub target: String,
    /// The description's original shown under its translation.
    pub show_original: bool,
}

/// Lock, ignoring a panicked thread (the data stays usable).
pub(crate) fn lock(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl App {
    /// Open the window on CurseForge for the open game (see `GameDef::curseforge`).
    pub(crate) fn open_curseforge(&mut self) {
        let Some(session) = &self.session else { return };
        let slug = session.instance.game.curseforge.clone();
        let key = self.settings.curseforge_key.trim().to_owned();
        if key.is_empty() {
            self.error("CurseForge needs an API key (free, from console.curseforge.com): set it in Settings");
            return;
        }
        let downloads_dir = session.instance.downloads_dir();
        self.open_site(Site::CurseForge { slug, key }, downloads_dir);
    }

    fn open_site(&mut self, site: Site, downloads_dir: PathBuf) {
        let mut banana = Banana {
            site,
            query: String::new(),
            page: 1,
            mods: Vec::new(),
            selected: None,
            picture: 0,
            downloads_dir,
            tasks: self.jobs.tasks.clone(),
            shared: Arc::default(),
            translator: super::translate::Translator::default(),
            target: String::new(),
            show_original: false,
        };
        banana.search(&self.ctx, false);
        self.gamebanana = Some(Box::new(banana));
    }

    /// Open the window for the open game (see `GameDef::gamebanana`).
    pub(crate) fn open_gamebanana(&mut self) {
        let Some(session) = &self.session else { return };
        let Some(exe) = session.instance.game.executables.first() else { return };
        let program = session.instance.config.game_dir.join(&exe.binary);
        let config = (session.instance.game.reloaded)
            .then(|| session.instance.reloaded_loader())
            .flatten()
            .and_then(|loader| app_config::find(&loader.apps_dir, &program))
            .and_then(|path| std::fs::read(path).ok());
        let known = Some(session.instance.game.gamebanana).filter(|&id| id != 0);
        let Some(game) = config.as_deref().and_then(gb::game_id).or(known) else {
            let name = session.instance.game.name.clone();
            self.error(format!("{name}: this game's GameBanana page is not known"));
            return;
        };
        let downloads_dir = session.instance.downloads_dir();
        self.open_site(Site::GameBanana(game), downloads_dir);
    }

    /// Finished downloads go to the install dialog, one at a time.
    pub(crate) fn poll_gamebanana(&mut self) {
        let Some(banana) = &self.gamebanana else { return };
        if self.dialog.is_some() {
            return;
        }
        let archive = {
            let mut shared = lock(&banana.shared);
            shared.downloads.iter_mut().find(|d| !d.handled && matches!(d.result, Some(Ok(_)))).and_then(|d| {
                d.handled = true;
                d.result.as_ref()?.as_ref().ok().cloned()
            })
        };
        if let Some(archive) = archive {
            self.downloads.finished = self.downloads.finished.saturating_add(1);
            self.ask_install(archive);
        }
    }
}

impl Banana {
    /// Search (the first page, or the next one when `more`).
    pub(crate) fn search(&mut self, ctx: &egui::Context, more: bool) {
        self.page = if more { self.page.saturating_add(1) } else { 1 };
        let (site, page, query) = (self.site.clone(), self.page, self.query.clone());
        let (shared, ctx) = (self.shared.clone(), ctx.clone());
        lock(&shared).searching = true;
        let _ = std::thread::Builder::new().name("gamebanana-search".into()).spawn(move || {
            let mut found: Vec<gb::Mod> = Vec::new();
            let mut error = None;
            match &site {
                Site::GameBanana(game) => {
                    for category in gb::CATEGORIES {
                        match get(&gb::search_url(*game, category, page, &query)) {
                            Ok(bytes) => found.extend(gb::parse(&bytes)),
                            Err(e) => error = Some(e),
                        }
                    }
                    found.sort_by_key(|m| std::cmp::Reverse(m.id));
                    found.dedup_by_key(|m| m.id);
                }
                Site::CurseForge { slug, key } => match curseforge_search(slug, key, page, &query) {
                    Ok(mods) => found = mods,
                    Err(e) => error = Some(e),
                },
            }
            let result = match error {
                Some(e) if found.is_empty() => Err(e),
                _ => Ok(found),
            };
            let mut shared = lock(&shared);
            shared.searching = false;
            shared.found = Some((result, more));
            ctx.request_repaint();
        });
    }

    /// Take a finished search into the list.
    pub(crate) fn take_found(&mut self) -> Option<String> {
        let (result, more) = lock(&self.shared).found.take()?;
        match result {
            Ok(mods) => {
                if !more {
                    self.mods.clear();
                    self.selected = None;
                }
                let known: rustc_hash::FxHashSet<u64> = self.mods.iter().map(|m| m.id).collect();
                self.mods.extend(mods.into_iter().filter(|m| !known.contains(&m.id)));
                if self.selected.is_none() && !self.mods.is_empty() {
                    self.selected = Some(0);
                    self.picture = 0;
                }
                None
            }
            Err(e) => Some(e),
        }
    }

    /// The picture at `url` for `egui::Image`, fetched once.
    pub(crate) fn picture(&self, ctx: &egui::Context, url: &str) -> Picture {
        let mut shared = lock(&self.shared);
        if let Some(&state) = shared.pictures.get(url) {
            return state;
        }
        shared.pictures.insert(url.to_owned(), Picture::Loading);
        drop(shared);
        let (shared, ctx, url) = (self.shared.clone(), ctx.clone(), url.to_owned());
        let _ = std::thread::Builder::new().name("gamebanana-picture".into()).spawn(move || {
            let state = match get(&url) {
                Ok(bytes) => {
                    ctx.include_bytes(url.clone(), bytes);
                    Picture::Ready
                }
                Err(_) => Picture::Failed,
            };
            lock(&shared).pictures.insert(url, state);
            ctx.request_repaint();
        });
        Picture::Loading
    }

    /// Download `file` into the downloads folder.
    pub(crate) fn download(&self, ctx: &egui::Context, file: &gb::File) {
        let running = self.tasks.start_counting(file.name.clone(), Unit::Download);
        let task = Arc::clone(&running.task);
        let index = {
            let mut shared = lock(&self.shared);
            shared.downloads.push(Download {
                task: Arc::clone(&task),
                running: Some(running),
                result: None,
                handled: false,
            });
            shared.downloads.len().saturating_sub(1)
        };
        let (shared, ctx) = (self.shared.clone(), ctx.clone());
        let total = file.size;
        let (url, dest) = (file.url.clone(), self.downloads_dir.join(safe_name(&file.name)));
        let _ = std::thread::Builder::new().name("gamebanana-download".into()).spawn(move || {
            let progress = |done: u64| {
                task.report(Step { bytes: done, total_bytes: total, ..Step::default() });
                ctx.request_repaint();
            };
            let result = fetch_to(&url, &dest, progress);
            {
                let download = &mut lock(&shared).downloads[index];
                download.running = None;
                download.result = Some(result.map(|()| dest));
            }
            ctx.request_repaint();
        });
    }
}

/// A file name from the site, kept to its last part (no folders).
fn safe_name(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name).trim();
    if name.is_empty() || name == "." || name == ".." { "download".to_owned() } else { name.to_owned() }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().user_agent(crate::APP_NAME).build().into()
}

/// A CurseForge search: the game's id looked up by its slug first.
fn curseforge_search(slug: &str, key: &str, page: u32, query: &str) -> Result<Vec<gb::Mod>, String> {
    let get = |url: &str| get_with(url, Some((cf::KEY_HEADER, key)));
    let mut game = None;
    for index in 0..20 {
        let (id, more) = cf::game_id(&get(&cf::games_url(index))?, slug);
        game = id;
        if game.is_some() || !more {
            break;
        }
    }
    let game = game.ok_or_else(|| format!("CurseForge does not list the game {slug}"))?;
    Ok(cf::parse(&get(&cf::search_url(game, page, query))?))
}

fn get(url: &str) -> Result<Vec<u8>, String> {
    get_with(url, None)
}

fn get_with(url: &str, header: Option<(&str, &str)>) -> Result<Vec<u8>, String> {
    let request = agent().get(url);
    let request = match header {
        Some((name, value)) => request.header(name, value),
        None => request,
    };
    request
        .call()
        .map_err(|e| format!("{url}: {e}"))?
        .body_mut()
        .with_config()
        .limit(64 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| format!("{url}: {e}"))
}

/// Stream `url` into `dest` (written aside first, so a broken download leaves nothing).
fn fetch_to(url: &str, dest: &Path, progress: impl Fn(u64)) -> Result<(), String> {
    let fail = |e: &dyn std::fmt::Display| format!("{url}: {e}");
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir).map_err(|e| fail(&e))?;
    }
    let mut response = agent().get(url).call().map_err(|e| fail(&e))?;
    let mut reader = response.body_mut().as_reader();
    let part = dest.with_extension("part");
    let mut file = std::fs::File::create(&part).map_err(|e| fail(&e))?;
    let mut buffer = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    progress(done);
    loop {
        let n = reader.read(&mut buffer).map_err(|e| fail(&e))?;
        if n == 0 {
            break;
        }
        file.write_all(&buffer[..n]).map_err(|e| fail(&e))?;
        done = done.saturating_add(n as u64);
        progress(done);
    }
    drop(file);
    std::fs::rename(&part, dest).map_err(|e| fail(&e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_in_the_downloads_folder() {
        assert_eq!(safe_name("mod1_0.7z"), "mod1_0.7z");
        assert_eq!(safe_name("../../evil.7z"), "evil.7z");
        assert_eq!(safe_name(".."), "download");
    }
}
