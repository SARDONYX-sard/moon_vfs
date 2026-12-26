//! Icons of programs: the instance's (run list, editor, tool bar) and games' own (the
//! instance lists, the game picker).
//!
//! Extracting an icon is a shell call that touches the disk (a sleeping drive takes
//! seconds), so it runs on a thread of its own: the first frames draw a skeleton, the icon
//! appears when read. Each program is read once and its texture (or the lack of one) kept in
//! memory, as MO2's `IconFetcher` does. A store on the disk would gain nothing: reading an
//! icon takes a few milliseconds, about what reading it from a cache file would.

use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
};

use egui::{Context, TextureHandle, TextureOptions};
use moon_core::{GameDef, GameRegistry, mo2::instances::FoundInstance};
use rustc_hash::FxHashMap;

/// Pixel size the icons are extracted at: crisp at the sizes shown, on high-DPI screens too.
const SIZE: u32 = 32;

/// A program's icon: being read, or read (`None`: it has none).
enum Slot {
    Reading,
    /// `stale`: to be read again when next shown; until then the old icon stays.
    Read {
        texture: Option<TextureHandle>,
        stale: bool,
    },
}

/// What the reader sends back: the program and its pixels.
type Read = (PathBuf, Option<exe_icon::Icon>);

#[derive(Default)]
pub(crate) struct ExeIcons {
    slots: FxHashMap<PathBuf, Slot>,
    /// The file of each program's path template, as of `generation` of the mod list: finding
    /// it asks every mod.
    files: FxHashMap<String, PathBuf>,
    generation: u64,
    skeleton: Option<TextureHandle>,
    /// To the reader thread, started on the first request.
    reader: Option<(Sender<PathBuf>, Receiver<Read>)>,
}

impl std::fmt::Debug for ExeIcons {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("ExeIcons").field(&self.slots.len()).finish()
    }
}

impl ExeIcons {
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

    /// Reserve the same space while reading. Only a completed miss uses the fallback glyph.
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
        let slot = if self.request(ctx, program) { Slot::Reading } else { Slot::Read { texture: None, stale: false } };
        let pending = matches!(slot, Slot::Reading);
        self.slots.insert(program.to_path_buf(), slot);
        pending.then(|| self.placeholder(ctx))
    }

    /// Have the reader read `program`; whether it is there to do so.
    fn request(&mut self, ctx: &Context, program: &Path) -> bool {
        let (to_reader, _) = self.reader.get_or_insert_with(|| spawn_reader(ctx.clone()));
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
        for (program, icon) in from_reader.try_iter() {
            let texture = icon.map(|icon| {
                let size = [icon.width as usize, icon.height as usize];
                let image = egui::ColorImage::from_rgba_unmultiplied(size, &icon.rgba);
                ctx.load_texture(program.to_string_lossy(), image, TextureOptions::LINEAR)
            });
            self.slots.insert(program, Slot::Read { texture, stale: false });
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

/// One thread reads every icon, in order: few programs, and the drive is the slow part.
fn spawn_reader(ctx: Context) -> (Sender<PathBuf>, Receiver<Read>) {
    let (to_reader, requests) = channel::<PathBuf>();
    let (done, from_reader) = channel::<Read>();
    // When no thread starts, the closure drops `requests` with it: `get` then finds the
    // channel closed and marks programs icon-less.
    let _ = std::thread::Builder::new().name("exe icons".into()).spawn(move || {
        for program in requests {
            let icon = exe_icon::load(&program, SIZE);
            if done.send((program, icon)).is_err() {
                break;
            }
            ctx.request_repaint();
        }
    });
    (to_reader, from_reader)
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
        let (path, icon) = answers.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert_eq!((path.as_path(), icon), (program, None));
        assert!(matches!(icons.slots[program], Slot::Read { stale: false, .. }));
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
