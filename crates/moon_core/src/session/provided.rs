//! Which mod file a run shows at a path of the game: a program registered as
//! `%GAME_DIR%/Data/tool.exe` exists only in its mod's folder until the game folder is mounted,
//! so looking for it on the disk alone says it is missing.

use std::path::{Path, PathBuf};

use moon_overlay::path::{fold, join};

use super::{Session, root};
use crate::ModKind;

impl Session {
    /// The real file of a program's path template: the mod's file a run shows there, else the
    /// path itself (which may not exist).
    pub fn program_file(&self, template: &str) -> PathBuf {
        let path = self.instance.expand(template);
        self.provided_file(&path).unwrap_or(path)
    }

    /// The file to take a program's icon from: as [`Self::program_file`], else that of a disabled
    /// mod, so that a program keeps its icon in the profiles that do not use its mod.
    ///
    /// Asks every disabled mod: keep the answer instead of calling this each frame.
    pub fn program_icon_file(&self, template: &str) -> PathBuf {
        let path = self.instance.expand(template);
        self.provided_file(&path)
            // The game's own file of that name is what would run.
            .or_else(|| self.disabled_file(&path).filter(|_| !path.is_file()))
            .unwrap_or(path)
    }

    /// The file the disabled mods would show at `path`; the last mod wins, as if enabled.
    fn disabled_file(&self, path: &Path) -> Option<PathBuf> {
        let data_key = key_below(path, &self.instance.target_dir());
        let root_key = key_below(path, &self.instance.config.game_dir).map(|key| format!("{}/{key}", root::DIR));

        let mods = self.profile.mods.entries().iter().rev();
        mods.filter(|entry| entry.kind == ModKind::Regular && !entry.enabled).find_map(|entry| {
            let in_data = || self.scans.get(&entry.id)?.get(data_key.as_deref()?);
            let in_root = || {
                let key = root_key.as_deref()?;
                self.roots.get(&entry.id)?.iter().find(|f| *f.key == *key)
            };
            let file = in_data().or_else(in_root)?;
            Some(join(&self.mod_dir(&entry.name), &file.rel))
        })
    }

    /// The active mods' (or overwrite's) file shown at `path` during a run, in the data folder
    /// or in the game folder.
    pub fn provided_file(&self, path: &Path) -> Option<PathBuf> {
        self.data_file(path).or_else(|| self.root_file(path))
    }

    fn data_file(&self, path: &Path) -> Option<PathBuf> {
        let slot = self.overlay.get(&key_below(path, &self.instance.target_dir())?)?;
        // A Flagrum mod's folder is built into archives, not shown.
        if self.instance.game.flagrum && slot.dir.is_some() {
            return None;
        }
        Some(match self.mod_of_layer(slot.winner) {
            Some(id) => join(&self.mod_dir(&self.profile.mods.get(id)?.name), &slot.rel),
            None => join(&self.instance.overwrite_dir(), &slot.path()),
        })
    }

    /// From a mod's `%GAME_DIR%/` folder (see [`root`]); the last mod wins.
    fn root_file(&self, path: &Path) -> Option<PathBuf> {
        if self.roots.values().all(Vec::is_empty) {
            return None;
        }
        let key = format!("{}/{}", root::DIR, key_below(path, &self.instance.config.game_dir)?);
        let mods: Vec<_> = self.profile.mods.active_layers().collect();
        mods.into_iter().rev().find_map(|entry| {
            let file = self.roots.get(&entry.id)?.iter().find(|f| *f.key == *key)?;
            Some(join(&self.mod_dir(&entry.name), &file.rel))
        })
    }

    /// Whether a run shows mod files below the folder `path` of the data folder. Walks every
    /// file: for a launch, not for each frame.
    pub fn provides_dir(&self, path: &Path) -> bool {
        let Some(mut key) = key_below(path, &self.instance.target_dir()) else { return false };
        key.push('/');
        self.overlay.slots().any(|slot| fold(&slot.path()).starts_with(&key))
    }
}

impl Session {
    /// The folder a program starts in. One in a mod is that of the data folder it is shown as, with
    /// the files of all mods: Nemesis reads the patches in the `mod` folder below the one it starts
    /// in, and in its own mod finds only those it came with. MO2 starts programs of mods so too.
    ///
    /// `chosen`: the folder the user set. `None`: the program's own, which needs no change.
    pub fn start_dir(&self, program: &Path, chosen: Option<PathBuf>) -> Option<PathBuf> {
        let shown = self.shown_dir(chosen.as_deref().or_else(|| program.parent())?);
        shown.or(chosen)
    }

    /// Where a run shows `dir` of an active mod or of the overwrite. `None`: it does not.
    fn shown_dir(&self, dir: &Path) -> Option<PathBuf> {
        let (mods, overwrite) = (self.instance.mods_dir(), self.instance.overwrite_dir());
        let is_below = |base: &Path| dir == base || key_below(dir, base).is_some();
        let below = |base: &Path| dir.components().skip(base.components().count());
        let rest: PathBuf = if is_below(&overwrite) {
            below(&overwrite).collect()
        } else if is_below(&mods) {
            let mut parts = below(&mods);
            let name = fold(&parts.next()?.as_os_str().to_string_lossy());
            if !self.profile.mods.active_layers().any(|entry| fold(&entry.name) == name) {
                return None;
            }
            parts.collect()
        } else {
            return None;
        };
        let target = self.instance.target_dir();
        if rest.as_os_str().is_empty() {
            return Some(target);
        }
        let shown = target.join(rest);
        self.provides_dir(&shown).then_some(shown)
    }
}

/// `path` below `base` as an overlay key; `None` outside of it or for `base` itself.
fn key_below(path: &Path, base: &Path) -> Option<String> {
    // Through components: a template's `/` after a folder that ends with one doubles it.
    let folded = |p: &Path| fold(&p.components().collect::<PathBuf>().to_string_lossy());
    let (path, base) = (folded(path), folded(base));
    let rest = path.strip_prefix(base.trim_end_matches('/'))?.strip_prefix('/')?;
    (!rest.is_empty()).then(|| rest.to_owned())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::{AppHome, GameRegistry, Instance, InstanceConfig};

    #[test]
    fn programs_only_mods_provide_are_found_where_a_run_shows_them() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
        let game = tmp.path().join("game");
        let instance =
            Instance::create(&home, &GameRegistry::default(), "I", InstanceConfig::new("skyrimse", &game)).unwrap();
        let mods = instance.mods_dir();
        for file in ["D/D_Merge.exe", "D/tools/x/a.exe", "S/%GAME_DIR%/skse64_loader.exe"] {
            fs::create_dir_all(mods.join(file).parent().unwrap()).unwrap();
            fs::write(mods.join(file), "").unwrap();
        }
        let mut session = Session::open(instance, "Default").unwrap();
        let (merge, tools) = ("%GAME_DIR%/Data/d_merge.exe", game.join("data").join("Tools"));

        // Disabled mods give nothing: the path stays the game's.
        assert_eq!(session.program_file(merge), session.instance.expand(merge));
        assert!(!session.provides_dir(&tools));
        // Their icons are still found, unless the game has a file of that name itself.
        let loader = "%GAME_DIR%/skse64_loader.exe";
        assert_eq!(session.program_icon_file(merge), mods.join("D").join("D_Merge.exe"));
        assert_eq!(session.program_icon_file(loader), join(&mods.join("S"), loader));
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join("skse64_loader.exe"), "").unwrap();
        assert_eq!(session.program_icon_file(loader), session.instance.expand(loader));
        let none = "%GAME_DIR%/Data/none.exe";
        assert_eq!(session.program_icon_file(none), session.instance.expand(none));

        let ids: Vec<_> = session.mods().entries().iter().map(|e| e.id).collect();
        session.edit(|m| m.set_enabled(&ids, true));
        assert_eq!(session.program_file(merge), mods.join("D").join("D_Merge.exe"));
        assert_eq!(session.program_file("%GAME_DIR%//Data/tools/x/a.exe"), join(&mods.join("D"), "tools/x/a.exe"));
        assert_eq!(
            session.program_file("%GAME_DIR%/skse64_loader.exe"),
            join(&mods.join("S"), "%GAME_DIR%/skse64_loader.exe")
        );
        assert_eq!(session.provided_file(&game.join("Data/none.exe")), None);
        assert_eq!(session.provided_file(&game.join("Database/d_merge.exe")), None);
        assert!(session.provides_dir(&tools));
        assert!(!session.provides_dir(&game.join("Data").join("too")));
    }

    #[test]
    fn a_program_of_a_mod_starts_among_the_files_of_all_mods() {
        let tmp = tempfile::tempdir().unwrap();
        let home = AppHome::open(tmp.path().join(".moon_vfs")).unwrap();
        let game = tmp.path().join("game");
        let instance =
            Instance::create(&home, &GameRegistry::default(), "I", InstanceConfig::new("skyrimse", &game)).unwrap();
        let (mods, overwrite, data) = (instance.mods_dir(), instance.overwrite_dir(), instance.target_dir());
        let nemesis = mods.join("Nemesis").join("Nemesis_Engine");
        for file in [nemesis.join("Nemesis.exe"), mods.join("Pandora/Pandora.exe"), overwrite.join("tools/a.exe")] {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "").unwrap();
        }
        let mut session = Session::open(instance, "Default").unwrap();
        let program = nemesis.join("Nemesis.exe");
        assert_eq!(session.start_dir(&program, None), None, "a disabled mod is not shown");

        let ids: Vec<_> = session.mods().entries().iter().map(|e| e.id).collect();
        session.edit(|m| m.set_enabled(&ids, true));
        let engine = data.join("Nemesis_Engine");
        assert_eq!(session.start_dir(&program, None), Some(engine.clone()));
        assert_eq!(session.start_dir(&program, Some(nemesis)), Some(engine));
        assert_eq!(session.start_dir(&mods.join("Pandora/Pandora.exe"), None), Some(data.clone()));
        assert_eq!(session.start_dir(&overwrite.join("tools/a.exe"), None), Some(data.join("tools")));
        // Outside of the mods, and what the user chose, nothing changes.
        assert_eq!(session.start_dir(&game.join("SkyrimSE.exe"), None), None);
        assert_eq!(session.start_dir(&program, Some(game.clone())), Some(game));
    }
}
