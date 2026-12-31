//! Icons of programs: the instance's (run list, editor, tool bar) and games' own (the
//! instance lists, the game picker).
//!
//! Extracting an icon is a shell call that touches the disk (a sleeping drive takes
//! seconds), so it runs on a thread of its own. The icons of the last run are in a file of the
//! home (see [`saved`]) and shown meanwhile; a program not in there gets a skeleton. Each program
//! is still read once per run, so a changed icon replaces the saved one.

mod reader;
mod saved;

use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender},
};

use egui::{Context, TextureHandle, TextureOptions};
use moon_core::{GameDef, GameRegistry, mo2::instances::FoundInstance};
use rustc_hash::FxHashMap;

use self::reader::{Read, spawn_reader};

/// A program's icon: being read, or read (`None`: it has none).
enum Slot {
    Reading,
    /// `stale`: to be read again when next shown; until then the old icon stays.
    Read {
        texture: Option<TextureHandle>,
        stale: bool,
    },
}

#[derive(Default)]
pub(crate) struct ExeIcons {
    slots: FxHashMap<PathBuf, Slot>,
    /// The file of each program's path template, as of `generation` of the mod list: finding
    /// it asks every mod.
    files: FxHashMap<String, PathBuf>,
    generation: u64,
    skeleton: Option<TextureHandle>,
    /// Icons of the last run not shown yet in this one.
    saved: saved::Icons,
    /// Where they are saved; `None`: nowhere.
    file: Option<PathBuf>,
    /// To the reader thread, started by [`Self::open`] or on the first request.
    reader: Option<(Sender<PathBuf>, Receiver<Read>)>,
}

impl std::fmt::Debug for ExeIcons {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("ExeIcons").field(&self.slots.len()).finish()
    }
}

impl ExeIcons {
    /// Icons kept in `file` from run to run. Starts to read it, to have it by the first frame.
    pub(crate) fn open(ctx: &Context, file: PathBuf) -> Self {
        let reader = Some(spawn_reader(ctx.clone(), Some(file.clone())));
        Self { file: Some(file), reader, ..Self::default() }
    }

    /// The icon of the program with the path `template`. `find` tells its file; it is asked once
    /// per `generation` of the mod list (`RowsCache::generation`).
    pub(crate) fn of_program(
        &mut self,
        ctx: &Context,
        generation: u64,
        template: &str,
        find: impl FnOnce(&str) -> PathBuf,
    ) -> Option<TextureHandle> {
        if self.generation != generation {
            self.generation = generation;
            self.files.clear();
        }
        if !self.files.contains_key(template) {
            self.files.insert(template.to_owned(), find(template));
        }

        // Taken for the call: `get` needs all of `self`.
        let files = std::mem::take(&mut self.files);
        let icon = files.get(template).and_then(|program| self.get(ctx, program));
        self.files = files;
        icon
    }

    /// The saved icon until the program is read, else a skeleton of the same size. Only a completed miss uses the fallback glyph.
    pub(crate) fn get(&mut self, ctx: &Context, program: &Path) -> Option<TextureHandle> {
        self.receive(ctx);
        match self.slots.get_mut(program) {
            Some(Slot::Read { texture, stale }) => {
                let texture = texture.clone();
                if std::mem::take(stale) {
                    self.request(ctx, program);
                }
                return texture;
            }
            Some(Slot::Reading) => return Some(self.placeholder(ctx)),
            None => {}
        }
        if let Some(icon) = self.saved.remove(program) {
            let texture = Some(texture(ctx, program, &icon));
            self.slots.insert(program.to_path_buf(), Slot::Read { texture: texture.clone(), stale: false });
            self.request(ctx, program);
            return texture;
        }
        let slot = if self.request(ctx, program) { Slot::Reading } else { Slot::Read { texture: None, stale: false } };
        let pending = matches!(slot, Slot::Reading);
        self.slots.insert(program.to_path_buf(), slot);
        pending.then(|| self.placeholder(ctx))
    }

    /// Have the reader read `program`; whether it is there to do so.
    fn request(&mut self, ctx: &Context, program: &Path) -> bool {
        let (to_reader, _) = self.reader.get_or_insert_with(|| spawn_reader(ctx.clone(), self.file.clone()));
        to_reader.send(program.to_path_buf()).is_ok()
    }

    fn placeholder(&mut self, ctx: &Context) -> TextureHandle {
        self.skeleton
            .get_or_insert_with(|| {
                let mut image = egui::ColorImage::filled([16, 16], egui::Color32::TRANSPARENT);
                for y in 2..14 {
                    for x in 2..14 {
                        if (3..13).contains(&x) || (3..13).contains(&y) {
                            image[(x, y)] = egui::Color32::from_rgba_unmultiplied(150, 150, 150, 100);
                        }
                    }
                }
                ctx.load_texture("pending exe icon", image, TextureOptions::LINEAR)
            })
            .clone()
    }

    /// Turn the icons read so far into textures.
    fn receive(&mut self, ctx: &Context) {
        let Some((_, from_reader)) = &self.reader else { return };
        for read in from_reader.try_iter() {
            match read {
                Read::Saved(mut saved) => {
                    for (program, slot) in &mut self.slots {
                        if matches!(slot, Slot::Reading)
                            && let Some(icon) = saved.remove(program)
                        {
                            *slot = Slot::Read { texture: Some(texture(ctx, program, &icon)), stale: false };
                        }
                    }
                    self.saved = saved;
                }
                Read::Program(program, icon) => {
                    let texture = icon.map(|icon| texture(ctx, &program, &icon));
                    self.slots.insert(program, Slot::Read { texture, stale: false });
                }
            }
        }
    }

    /// Read every icon again when next shown (the programs were edited or another profile
    /// opened: a file may have been replaced). The old ones stay meanwhile, so nothing flickers.
    pub(crate) fn refresh(&mut self) {
        self.files.clear();
        for slot in self.slots.values_mut() {
            if let Slot::Read { stale, .. } = slot {
                *stale = true;
            }
        }
    }
}

fn texture(ctx: &Context, program: &Path, icon: &exe_icon::Icon) -> TextureHandle {
    let size = [icon.width as usize, icon.height as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, &icon.rgba);
    ctx.load_texture(program.to_string_lossy(), image, TextureOptions::LINEAR)
}

/// An icon image of `size` points, or `None` to let the caller draw a glyph.
pub(crate) fn image(texture: Option<&TextureHandle>, size: f32) -> Option<egui::Image<'static>> {
    texture.map(|t| egui::Image::new((t.id(), egui::vec2(size, size))))
}

/// The program of a game in `dir`: the known game's own, or a guess named like it.
pub(crate) fn game_program(known: Option<&GameDef>, dir: &Path, name: &str) -> Option<PathBuf> {
    known.and_then(|g| g.program(dir)).filter(|p| p.is_file()).or_else(|| guess_program(dir, name))
}

/// The game program of an MO2 instance (its `gamePath`).
pub(crate) fn mo2_program(games: &GameRegistry, found: &FoundInstance) -> Option<PathBuf> {
    game_program(games.by_mo2_name(&found.game), found.game_dir.as_deref()?, &found.game)
}

/// The program in `dir` named like the game (`MonsterHunterWilds.exe` for "Monster Hunter
/// Wilds"), else the shallowest one: a folder often holds tools and launchers too.
fn guess_program(dir: &Path, game: &str) -> Option<PathBuf> {
    let programs = moon_core::game::author::find_programs(dir);
    let named = programs.iter().find(|rel| moon_core::game::named_like(rel, game));
    named.or(programs.first()).map(|rel| dir.join(rel))
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc::channel, time::Duration};

    use super::*;

    #[test]
    fn a_refresh_keeps_the_old_icon_until_the_new_one_is_read() {
        let ctx = Context::default();
        let program = Path::new("no such program.exe");
        let mut icons = ExeIcons::default();
        let old = icons.placeholder(&ctx);
        icons.slots.insert(program.into(), Slot::Read { texture: Some(old.clone()), stale: false });
        icons.refresh();
        assert_eq!(icons.get(&ctx, program).map(|t| t.id()), Some(old.id()));
        // Asked once; the answer (it has none) then replaces the old icon.
        let (_, answers) = icons.reader.as_ref().unwrap();
        let answer = answers.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(matches!(&answer, Read::Program(path, None) if path == program), "{answer:?}");
        assert!(matches!(icons.slots[program], Slot::Read { stale: false, .. }));
    }

    fn dot(n: u8) -> exe_icon::Icon {
        exe_icon::Icon { width: 1, height: 1, rgba: vec![n; 4] }
    }

    #[test]
    fn a_saved_icon_shows_until_the_program_is_read() {
        let ctx = Context::default();
        let (early, late) = (Path::new("early.exe"), Path::new("late.exe"));
        let ((to_reader, requests), (answer, from_reader)) = (channel(), channel());
        let mut icons = ExeIcons { reader: Some((to_reader, from_reader)), ..ExeIcons::default() };

        // Asked for before the file was read: a skeleton, then the saved icon.
        let skeleton = icons.get(&ctx, early).unwrap().id();
        let saved = [(early.into(), dot(1)), (late.into(), dot(2))].into_iter().collect();
        answer.send(Read::Saved(saved)).unwrap();
        let first = icons.get(&ctx, early).unwrap().id();
        assert_ne!(first, skeleton);
        assert_ne!(icons.get(&ctx, late).unwrap().id(), skeleton);
        // Both are read all the same, once.
        icons.get(&ctx, late);
        assert_eq!(requests.try_iter().collect::<Vec<_>>(), [early, late]);

        answer.send(Read::Program(early.into(), Some(dot(3)))).unwrap();
        answer.send(Read::Program(late.into(), None)).unwrap();
        assert_ne!(icons.get(&ctx, early).unwrap().id(), first);
        assert!(icons.get(&ctx, late).is_none());
    }

    #[test]
    fn a_program_is_looked_for_once_until_the_mods_change() {
        let ctx = Context::default();
        let (mut icons, mut asked) = (ExeIcons::default(), 0);
        let mut show = |icons: &mut ExeIcons, generation| {
            icons.of_program(&ctx, generation, "%GAME_DIR%/Data/tool.exe", |_| {
                asked += 1;
                PathBuf::from("no such program.exe")
            });
            asked
        };
        assert_eq!([show(&mut icons, 1), show(&mut icons, 1), show(&mut icons, 2)], [1, 1, 2]);
        icons.refresh();
        assert_eq!(show(&mut icons, 2), 3);
    }

    #[test]
    fn guesses_the_program_named_like_the_game() {
        let tmp = tempfile::tempdir().unwrap();
        for file in ["Capcom.exe", "MonsterHunterWilds.exe"] {
            std::fs::write(tmp.path().join(file), b"").unwrap();
        }
        let found = guess_program(tmp.path(), "Monster Hunter Wilds").unwrap();
        assert!(found.ends_with("MonsterHunterWilds.exe"), "{}", found.display());
        assert!(guess_program(tmp.path(), "Other").is_some());
    }
}
