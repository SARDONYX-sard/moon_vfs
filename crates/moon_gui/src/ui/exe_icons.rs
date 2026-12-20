//! Icons of programs: the instance's (run list, editor, tool bar) and games' own (the
//! instance lists, the game picker).
//!
//! Extracting an icon is a shell call that touches the disk (a sleeping drive takes
//! seconds), so it runs on a thread of its own: the first frames draw a skeleton, the icon
//! appears when read. Each program is read once and its texture (or the lack of one) kept
//! until the executables change.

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
    Read(Option<TextureHandle>),
}

/// What the reader sends back: the program and its pixels.
type Read = (PathBuf, Option<exe_icon::Icon>);

#[derive(Default)]
pub(crate) struct ExeIcons {
    slots: FxHashMap<PathBuf, Slot>,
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
    /// Reserve the same space while reading. Only a completed miss uses the fallback glyph.
    pub(crate) fn get(&mut self, ctx: &Context, program: &Path) -> Option<TextureHandle> {
        self.receive(ctx);
        if let Some(slot) = self.slots.get(program) {
            return match slot {
                Slot::Read(texture) => texture.clone(),
                Slot::Reading => Some(self.placeholder(ctx)),
            };
        }
        let (to_reader, _) = self.reader.get_or_insert_with(|| spawn_reader(ctx.clone()));
        let slot = if to_reader.send(program.to_path_buf()).is_ok() { Slot::Reading } else { Slot::Read(None) };
        let pending = matches!(slot, Slot::Reading);
        self.slots.insert(program.to_path_buf(), slot);
        pending.then(|| self.placeholder(ctx))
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
            self.slots.insert(program, Slot::Read(texture));
        }
    }

    /// Forget every icon (the programs were edited or another instance opened). Reads under
    /// way still arrive and fill their slots again: the same programs, so no harm.
    pub(crate) fn clear(&mut self) {
        self.slots.clear();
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
