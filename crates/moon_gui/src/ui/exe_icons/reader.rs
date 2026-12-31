//! The thread that reads icons from programs, and keeps the file of saved ones.

use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    time::Duration,
};

use egui::Context;
use rustc_hash::FxHashSet;

use super::saved;

/// Pixel size the icons are extracted at: crisp at the sizes shown, on high-DPI screens too.
const SIZE: u32 = 32;

/// The icons are saved when none was asked for this long.
const SAVE_AFTER: Duration = Duration::from_secs(1);
/// With more icons saved than this (4 KiB each), those not shown in this run are dropped:
/// programs that were moved or removed.
const KEEP: usize = 512;

/// What the reader sends back.
#[derive(Debug)]
pub(super) enum Read {
    /// The icons of the last run, sent first.
    Saved(saved::Icons),
    /// A program and its pixels now.
    Program(PathBuf, Option<exe_icon::Icon>),
}

/// One thread reads every icon, in order: few programs, and the drive is the slow part. It also
/// keeps the file of saved icons.
pub(super) fn spawn_reader(ctx: Context, file: Option<PathBuf>) -> (Sender<PathBuf>, Receiver<Read>) {
    let (to_reader, requests) = channel::<PathBuf>();
    let (done, from_reader) = channel::<Read>();
    // When no thread starts, the closure drops `requests` with it: `get` then finds the
    // channel closed and marks programs icon-less.
    let _ = std::thread::Builder::new().name("exe icons".into()).spawn(move || {
        read_icons(&requests, file.as_deref(), |read| {
            let sent = done.send(read).is_ok();
            ctx.request_repaint();
            sent
        });
    });
    (to_reader, from_reader)
}

/// Send the icons saved in `file`, then each requested one if it is not the same as before.
fn read_icons(requests: &Receiver<PathBuf>, file: Option<&Path>, send: impl Fn(Read) -> bool) {
    let mut known = file.map(saved::load).unwrap_or_default();
    if !known.is_empty() && !send(Read::Saved(known.clone())) {
        return;
    }
    let mut asked = FxHashSet::default();
    let mut changed = false;
    loop {
        // Written once a list of them is read, not after each.
        let program = match requests.recv_timeout(if changed { SAVE_AFTER } else { Duration::MAX }) {
            Ok(program) => program,
            Err(e) => {
                if let Some(file) = file.filter(|_| changed) {
                    if known.len() > KEEP {
                        known.retain(|program, _| asked.contains(program));
                    }
                    // Not worth a message: the next start reads the programs again.
                    let _ = saved::save(file, &known);
                }
                changed = false;
                if e == RecvTimeoutError::Disconnected {
                    return;
                }
                continue;
            }
        };
        let icon = exe_icon::load(&program, SIZE);
        asked.insert(program.clone());
        let before = known.get(&program);
        // What is shown already needs no new texture. (No icon is always told: the window waits.)
        if icon.is_some() && before == icon.as_ref() {
            continue;
        }
        changed |= before != icon.as_ref();
        match &icon {
            Some(icon) => known.insert(program.clone(), icon.clone()),
            None => known.remove(&program),
        };
        if !send(Read::Program(program, icon)) {
            return;
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn dot(n: u8) -> exe_icon::Icon {
        exe_icon::Icon { width: 1, height: 1, rgba: vec![n; 4] }
    }

    #[test]
    fn only_what_changed_is_told_and_saved() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("cache").join("icons.bin");
        let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
        let notepad = Path::new(&windir).join("notepad.exe");
        saved::save(&file, &[(notepad.clone(), dot(1)), ("gone.exe".into(), dot(2))].into_iter().collect()).unwrap();
        let run = || {
            let (to_reader, requests) = channel();
            for program in [notepad.clone(), "gone.exe".into()] {
                to_reader.send(program).unwrap();
            }
            drop(to_reader);
            let told = std::cell::RefCell::new(Vec::new());
            read_icons(&requests, Some(&file), |read| {
                if let Read::Program(program, icon) = read {
                    told.borrow_mut().push((program, icon.is_some()));
                }
                true
            });
            told.into_inner()
        };
        assert_eq!(run(), [(notepad.clone(), true), ("gone.exe".into(), false)]);
        let icons = saved::load(&file);
        assert_eq!(icons.len(), 1);
        assert_ne!(icons[&notepad], dot(1));
        assert_eq!(run(), [("gone.exe".into(), false)]);
    }
}
