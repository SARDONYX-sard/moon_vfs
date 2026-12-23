//! Install jobs: extract an archive (with progress), then place it as a mod, or hand it to
//! the FOMOD wizard or to the "where do these files go" question first.

use std::path::PathBuf;

use moon_core::install::{Extracted, Guess, OnExisting, layout::PlaceRule};
use moon_i18n::{k, tf};
use moon_lua::InstallPlan;

use super::{Done, Jobs};

/// An extracted archive waiting for its installer's wizard.
#[derive(Debug)]
pub(crate) struct FomodReady {
    pub extracted: Extracted,
    pub guess: Guess,
    pub on: OnExisting,
}

/// Where the game's files go: its placement rules, and its data folder.
#[derive(Debug, Clone)]
pub(crate) struct InstallLayout {
    pub rules: Vec<PlaceRule>,
    pub data_dir: PathBuf,
    /// Ask about loose files no rule places: only where the data folder is the game folder
    /// (a `Data/` folder explains any file at a mod's top).
    pub ask: bool,
}

/// An extracted archive with loose files of extensions `exts` that no rule places.
#[derive(Debug)]
pub(crate) struct PlaceAsk {
    pub extracted: Extracted,
    pub guess: Guess,
    pub on: OnExisting,
    pub layout: InstallLayout,
    pub exts: Vec<String>,
}

/// The last stage. Moving is quick, but deleting the extracted files not chosen is part of it.
fn placing(guess: &Guess) -> String {
    tf(k::task::PLACING, &[("name", &guess.name)])
}

impl Jobs {
    /// Install a mod from an archive: extraction can take minutes for large texture packs.
    /// An archive with a FOMOD installer comes back extracted, for the wizard; one with
    /// loose files nobody knows the place of, for the question.
    pub(crate) fn install(
        &mut self,
        archive: PathBuf,
        mods_dir: PathBuf,
        guess: Guess,
        on: OnExisting,
        layout: InstallLayout,
        lua: Option<(moon_lua::Host, moon_lua::Snapshot)>,
    ) {
        let mut stages = self.stages();
        let copy = archive.is_dir();
        stages.next(tf(if copy { k::task::COPYING } else { k::task::EXTRACTING }, &[("name", &guess.name)]));
        self.spawn("install", move || {
            let fail = |e: moon_core::Error| format!("{}: {e}", archive.display());
            let extracted = match moon_core::install::extract_with(&archive, &mods_dir, &stages.progress()) {
                Ok(extracted) => extracted,
                Err(e) => return Done::Installed(Err(fail(e))),
            };
            // Installer plugins come first: they are there for layouts the built-in install
            // gets wrong.
            if let Some((host, snap)) = lua {
                stages.next(tf(k::task::ASKING_INSTALLERS, &[("name", &guess.name)]));
                match host.install(extracted.files(), extracted.fomod.is_some(), snap) {
                    InstallPlan::Builtin => {}
                    InstallPlan::Cancel { plugin } => {
                        return Done::Installed(Err(format!("{}: cancelled by plugin {plugin}", guess.name)));
                    }
                    InstallPlan::Moves { moves, .. } => {
                        stages.next(placing(&guess));
                        return Done::Installed(extracted.place_moves(&moves, &guess, on).map_err(fail));
                    }
                }
            }
            if extracted.fomod.is_some() {
                return Done::Fomod(Box::new(FomodReady { extracted, guess, on }));
            }
            let exts = if layout.ask { extracted.unplaced(&layout.rules, &layout.data_dir) } else { Vec::new() };
            if exts.is_empty() {
                stages.next(placing(&guess));
                Done::Installed(extracted.place_with(&guess, on, &layout.rules, &layout.data_dir).map_err(fail))
            } else {
                Done::AskPlace(Box::new(PlaceAsk { extracted, guess, on, layout, exts }))
            }
        });
    }

    /// Place an archive the user has answered for (`ask.layout.rules` holds the answers).
    pub(crate) fn place_asked(&mut self, ask: PlaceAsk) {
        let mut stages = self.stages();
        stages.next(placing(&ask.guess));
        self.spawn("install", move || {
            let _stages = stages;
            let PlaceAsk { extracted, guess, on, layout, .. } = ask;
            let placed = extracted.place_with(&guess, on, &layout.rules, &layout.data_dir);
            Done::Installed(placed.map_err(|e| format!("{}: {e}", guess.name)))
        });
    }

    /// Copy a mod's directory to a new mod (MO2's "Create backup"); done as an install.
    pub(crate) fn copy_mod(&mut self, source: PathBuf, target: PathBuf, name: String) {
        let mut stages = self.stages();
        stages.next(tf(k::status::COPYING_TO, &[("name", &name)]));
        self.spawn("copy", move || {
            let _stages = stages;
            let copied = moon_core::copy_dir(&source, &target);
            let installed = || moon_core::install::Installed { name, dir: target.clone(), archive: None };
            Done::Installed(copied.map(|()| installed()).map_err(|e| e.to_string()))
        });
    }

    /// Install the files a FOMOD wizard chose.
    pub(crate) fn place_fomod(&mut self, ready: FomodReady, plan: Vec<moon_fomod::FileEntry>) {
        let mut stages = self.stages();
        stages.next(placing(&ready.guess));
        self.spawn("install", move || {
            let _stages = stages;
            let FomodReady { extracted, guess, on } = ready;
            Done::Installed(extracted.place_fomod(&plan, &guess, on).map_err(|e| format!("{}: {e}", guess.name)))
        });
    }
}
