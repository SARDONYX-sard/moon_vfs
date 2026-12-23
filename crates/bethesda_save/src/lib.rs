// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to the UESP wiki (https://en.uesp.net/), CC BY-SA 2.5:
// - Skyrim Mod:Save File Format
// - Fallout 4 Mod:Save File Format

//! The header of a Bethesda save: who, where, when, and the screenshot. What a save list
//! shows, read without touching the (compressed) game state that follows; on request also
//! the plugins the save was made with, from the start of that state.
//!
//! Supported: Skyrim (LE, SE, VR, Enderal: `TESV_SAVEGAME`) and Fallout 4 (`FO4_SAVEGAME`).
//! Other games' saves are reported as [`Error::Unknown`], so a list can still show the file.

use std::{
    fmt,
    io::{self, Read},
    path::Path,
};

mod plugins;

pub use self::plugins::SavePlugins;

/// The game a save is from, by its magic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveGame {
    Skyrim,
    Fallout4,
}

/// A screenshot, as RGBA pixels.
#[derive(Clone, PartialEq, Eq)]
pub struct Screenshot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl fmt::Debug for Screenshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Screenshot({}x{})", self.width, self.height)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SaveHeader {
    pub game: SaveGame,
    pub version: u32,
    pub save_number: u32,
    pub player: String,
    pub level: u32,
    pub location: String,
    /// In-game date (Skyrim) or play time (Fallout 4), as the game writes it.
    pub game_time: String,
    /// Race editor id (`NordRace`).
    pub race: String,
    /// Windows FILETIME (100 ns since 1601) of the save.
    pub filetime: u64,
    /// Only when asked for: it is most of the header's size.
    pub screenshot: Option<Screenshot>,
    /// Only when asked for, with the screenshot; `None` also when they do not parse.
    pub plugins: Option<SavePlugins>,
}

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// Not a save of a supported game.
    Unknown,
    /// A supported save with a header that does not parse.
    Invalid(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => e.fmt(f),
            Self::Unknown => f.write_str("not a Skyrim or Fallout 4 save"),
            Self::Invalid(what) => write!(f, "invalid save header: {what}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        if e.kind() == io::ErrorKind::UnexpectedEof { Self::Invalid("truncated") } else { Self::Io(e) }
    }
}

/// Screenshots larger than this are rejected as corrupt (the games write at most ~1920x1080).
const MAX_PIXELS: u64 = 4096 * 4096;

/// Read the header of the save at `path`; with `details` also the screenshot and plugins
/// (the whole save is read: for one save at a time, not a list).
///
/// # Errors
/// On I/O errors, saves of other games, or a damaged header.
pub fn read_file(path: &Path, details: bool) -> Result<SaveHeader, Error> {
    let file = std::fs::File::open(path)?;
    read(&mut io::BufReader::new(file), details)
}

/// Read a save header from the start of a save.
///
/// # Errors
/// See [`read_file`].
pub fn read(r: &mut impl Read, details: bool) -> Result<SaveHeader, Error> {
    let mut magic = [0u8; 12];
    r.read_exact(&mut magic)?;
    let game = match &magic {
        b"TESV_SAVEGAM" => {
            let mut e = [0u8; 1];
            r.read_exact(&mut e)?;
            if e[0] != b'E' {
                return Err(Error::Unknown);
            }
            SaveGame::Skyrim
        }
        b"FO4_SAVEGAME" => SaveGame::Fallout4,
        _ => return Err(Error::Unknown),
    };
    let _header_size = u32(r)?;
    let version = u32(r)?;
    let save_number = u32(r)?;
    let player = wstring(r)?;
    let level = u32(r)?;
    let location = wstring(r)?;
    let game_time = wstring(r)?;
    let race = wstring(r)?;
    let _sex = u16(r)?;
    let _exp = u32(r)?;
    let _level_up_exp = u32(r)?;
    let filetime = u64(r)?;
    let width = u32(r)?;
    let height = u32(r)?;
    // Skyrim SE (version 12) adds the compression of the body here.
    let compression = if game == SaveGame::Skyrim && version >= 12 { Some(u16(r)?) } else { None };
    let screenshot = if details {
        // Skyrim LE writes RGB; Skyrim SE and Fallout 4 write RGBA.
        let channels: u64 = if game == SaveGame::Skyrim && version < 12 { 3 } else { 4 };
        let pixels = u64::from(width).saturating_mul(u64::from(height));
        if pixels > MAX_PIXELS {
            return Err(Error::Invalid("screenshot size"));
        }
        let mut data =
            vec![0u8; usize::try_from(pixels.saturating_mul(channels)).map_err(|_| Error::Invalid("screenshot size"))?];
        r.read_exact(&mut data)?;
        let rgba = if channels == 3 {
            data.as_chunks::<3>().0.iter().flat_map(|&[r, g, b]| [r, g, b, 255]).collect()
        } else {
            data
        };
        Some(Screenshot { width, height, rgba })
    } else {
        None
    };
    let plugins = if details { plugins::read(r, game, compression).ok() } else { None };
    Ok(SaveHeader {
        game,
        version,
        save_number,
        player,
        level,
        location,
        game_time,
        race,
        filetime,
        screenshot,
        plugins,
    })
}

pub(crate) fn u16(r: &mut impl Read) -> io::Result<u16> {
    let mut b = [0u8; 2];
    r.read_exact(&mut b)?;
    Ok(u16::from_le_bytes(b))
}

pub(crate) fn u32(r: &mut impl Read) -> io::Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn u64(r: &mut impl Read) -> io::Result<u64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}

/// A length-prefixed string. The games write the system code page; names are mostly ASCII,
/// and anything else is kept as Latin-1 (each byte one character) rather than failing.
pub(crate) fn wstring(r: &mut impl Read) -> io::Result<String> {
    let len = u16(r)?;
    let mut bytes = vec![0u8; usize::from(len)];
    r.read_exact(&mut bytes)?;
    Ok(match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(e) => e.into_bytes().iter().map(|&b| char::from(b)).collect(),
    })
}

/// Seconds since the Unix epoch of a Windows FILETIME.
pub const fn unix_time(filetime: u64) -> i64 {
    // 100 ns ticks between 1601-01-01 and 1970-01-01.
    const EPOCH_DIFF: u64 = 116_444_736_000_000_000;
    filetime.saturating_sub(EPOCH_DIFF).div_euclid(10_000_000) as i64
}

#[cfg(test)]
#[expect(clippy::arithmetic_side_effects, reason = "an overflow fails the test")]
mod tests {
    use super::*;

    fn wstr(out: &mut Vec<u8>, s: &str) {
        out.extend((s.len() as u16).to_le_bytes());
        out.extend(s.as_bytes());
    }

    fn sample(magic: &[u8], version: u32, compression: bool, channels: usize) -> Vec<u8> {
        let mut v = magic.to_vec();
        v.extend(0u32.to_le_bytes());
        v.extend(version.to_le_bytes());
        v.extend(7u32.to_le_bytes());
        wstr(&mut v, "Lydia");
        v.extend(12u32.to_le_bytes());
        wstr(&mut v, "Whiterun");
        wstr(&mut v, "4.12.201");
        wstr(&mut v, "NordRace");
        v.extend(1u16.to_le_bytes());
        v.extend(0f32.to_le_bytes());
        v.extend(1f32.to_le_bytes());
        v.extend(133_000_000_000_000_000u64.to_le_bytes());
        v.extend(2u32.to_le_bytes());
        v.extend(1u32.to_le_bytes());
        if compression {
            v.extend(2u16.to_le_bytes());
        }
        v.extend(std::iter::repeat_n(9u8, 2 * channels));
        v.extend(b"compressed body");
        v
    }

    #[test]
    fn reads_skyrim_se_header_and_screenshot() {
        let data = sample(b"TESV_SAVEGAME", 12, true, 4);
        let h = read(&mut data.as_slice(), true).unwrap();
        assert_eq!((h.game, h.save_number, h.level), (SaveGame::Skyrim, 7, 12));
        assert_eq!((h.player.as_str(), h.location.as_str(), h.race.as_str()), ("Lydia", "Whiterun", "NordRace"));
        assert_eq!(h.screenshot.unwrap().rgba, [9; 8]);
    }

    #[test]
    fn skyrim_le_rgb_becomes_rgba_and_fallout4_reads() {
        let data = sample(b"TESV_SAVEGAME", 9, false, 3);
        let shot = read(&mut data.as_slice(), true).unwrap().screenshot.unwrap();
        assert_eq!(shot.rgba, [9, 9, 9, 255, 9, 9, 9, 255]);
        let data = sample(b"FO4_SAVEGAME", 15, false, 4);
        let h = read(&mut data.as_slice(), false).unwrap();
        assert_eq!((h.game, h.screenshot), (SaveGame::Fallout4, None));
    }

    #[test]
    fn other_files_are_unknown_and_short_ones_invalid() {
        assert!(matches!(read(&mut &b"FO3SAVEGAME_xx"[..], false), Err(Error::Unknown)));
        assert!(matches!(read(&mut &b"TESV_SAVEGAME\x01"[..], false), Err(Error::Invalid(_))));
        assert_eq!(unix_time(116_444_736_000_000_000), 0);
    }
}
