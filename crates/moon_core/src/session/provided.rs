//! Which mod file a run shows at a path of the game: a program registered as
//! `%GAME_DIR%/Data/tool.exe` exists only in its mod's folder until the game folder is mounted,
//! so looking for it on the disk alone says it is missing.

use std::path::{Path, PathBuf};

use moon_overlay::path::{fold, join};

use super::{Session, root};

impl Session {
    /// The real file of a program's path template: the mod's file a run shows there, else the
    /// path itself (which may not exist).
    pub fn program_file(&self, template: &str) -> PathBuf {
        let path = self.instance.expand(template);
        self.provided_file(&path).unwrap_or(path)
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
}
