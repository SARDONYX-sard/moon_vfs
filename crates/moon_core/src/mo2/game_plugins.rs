// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to modorganizer-basic_games (MIT,
// https://github.com/ModOrganizer2/modorganizer-basic_games):
// - basic_game.py, basic_game_ini.py (the `Game*` attributes and what they mean)

//! Game definitions read from MO2's "basic games" plugins, without running Python.
//!
//! Most MO2 game plugins only set class attributes:
//!
//! ```python
//! class StardewValleyGame(BasicGame):
//!     GameName = "Stardew Valley"
//!     GameShortName = "stardewvalley"
//!     GameSteamId = 413150            # or [id, id, ...]
//!     GameBinary = "Stardew Valley.exe"
//!     GameDataPath = "mods"           # or "%GAME_PATH%/...", "%DOCUMENTS%/..."
//! ```
//!
//! (or the same keys in the `[DEFAULT]` section of an `.ini` file). These literals are all a
//! [`GameDef`] needs, so reading them is enough; methods that compute values are ignored.
//! Games whose data path is decided by code (`_ROOT` mappings) are skipped.

use std::path::Path;

use crate::{
    GameDef,
    game::{ExecutableDef, author::slug},
    mo2::ini::Ini,
};

/// A literal value of a class attribute.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Value {
    Str(String),
    Ints(Vec<u32>),
}

/// The attributes of one class or INI file, as `(name, value)`.
type Attrs = Vec<(String, Value)>;

/// Every game definition below `dir` (`.py` and `.ini` files, a few levels deep), e.g. MO2's
/// `plugins/basic_games/games` or the MO2 folder itself.
pub fn scan(dir: &Path) -> Vec<GameDef> {
    let mut games = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), 0u8)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.filter_map(|e| e.ok()) {
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                if depth < 5 {
                    stack.push((path, depth.saturating_add(1)));
                }
                continue;
            }
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else { continue };
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            match ext {
                "py" => games.extend(parse_python(&text)),
                "ini" => games.extend(parse_ini(&text)),
                _ => {}
            }
        }
    }
    games.sort_by(|a, b| a.id.cmp(&b.id));
    games.dedup_by(|b, a| a.id == b.id);
    games
}

/// The definition of MO2 game `name` (`gameName` of an MO2 instance) in the game plugins of
/// the MO2 installations on this machine: what MO2 itself uses for it, so an imported
/// instance overlays the same folder (`%GAME_PATH%/../../..` for Kingdom Hearts III).
pub fn find_installed(name: &str) -> Option<GameDef> {
    super::instances::installation_dirs().iter().find_map(|dir| find_in(&dir.join("plugins"), name))
}

/// The definition of MO2 game `name` among the plugins below `dir`.
pub fn find_in(dir: &Path, name: &str) -> Option<GameDef> {
    scan(dir).into_iter().find(|g| g.mo2_names.iter().any(|n| n.eq_ignore_ascii_case(name)))
}

/// Game definitions of the classes in a Python file.
pub fn parse_python(text: &str) -> Vec<GameDef> {
    let mut classes: Vec<Attrs> = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if line.starts_with("class ") {
            classes.push(Vec::new());
            continue;
        }
        // Class-level attributes are indented exactly once (4 spaces): deeper lines belong to
        // methods, unindented ones to the module.
        let Some(body) = line.strip_prefix("    ") else { continue };
        let Some(attrs) = classes.last_mut() else { continue };
        if body.starts_with(char::is_whitespace) {
            continue;
        }
        let Some((name, rest)) = body.split_once('=') else { continue };
        let name = name.trim();
        if !name.starts_with("Game") || !name.chars().all(char::is_alphanumeric) {
            continue;
        }
        let mut rest = rest.trim().to_owned();
        // A list may continue over several lines.
        while rest.starts_with('[') && !rest.contains(']') {
            let Some(next) = lines.next() else { break };
            rest.push_str(next.trim());
        }
        // A parenthesized string, possibly split over lines: `X = (\n "a"\n "b"\n)`.
        if rest == "(" {
            let mut joined = String::new();
            for next in lines.by_ref() {
                let next = next.trim();
                if next.starts_with(')') {
                    break;
                }
                match literal(next) {
                    Some(Value::Str(part)) => joined.push_str(&part),
                    _ => break,
                }
            }
            attrs.push((name.to_owned(), Value::Str(joined)));
            continue;
        }
        if let Some(value) = literal(&rest) {
            attrs.push((name.to_owned(), value));
        }
    }
    classes.into_iter().filter_map(|attrs| to_game(&attrs)).collect()
}

/// A game definition from an INI file in the `BasicIniGame` format.
pub fn parse_ini(text: &str) -> Option<GameDef> {
    let ini = Ini::parse(text);
    let keys = [
        "GameName",
        "GameShortName",
        "GameSteamId",
        "GameBinary",
        "GameLauncher",
        "GameDataPath",
        "GameDocumentsDirectory",
        "GameSavesDirectory",
        "GameSaveExtension",
        "GameNexusName",
        "GameNexusId",
    ];
    let attrs: Attrs = keys
        .iter()
        .filter_map(|&key| {
            let raw = ini.get("DEFAULT", key)?;
            let value =
                if matches!(key, "GameSteamId" | "GameNexusId") { Value::Ints(ints(&raw)) } else { Value::Str(raw) };
            Some((key.to_owned(), value))
        })
        .collect();
    to_game(&attrs)
}

/// Parse a Python literal: a (raw) string, an integer or a list of integers. Anything after
/// the literal (a `# comment`) is ignored; an expression gives `None`.
fn literal(text: &str) -> Option<Value> {
    let (raw, rest) = match text.strip_prefix(['r', 'R']) {
        Some(rest) if rest.starts_with(['"', '\'']) => (true, rest),
        _ => (false, text),
    };
    if let Some(quote) = rest.chars().next().filter(|c| matches!(c, '"' | '\'')) {
        let mut out = String::new();
        let mut chars = rest[1..].chars();
        while let Some(c) = chars.next() {
            match c {
                c if c == quote => return Some(Value::Str(out)),
                '\\' if !raw => out.push(chars.next()?),
                c => out.push(c),
            }
        }
        return None; // unterminated (or a triple-quoted string)
    }
    if let Some(list) = rest.strip_prefix('[') {
        return Some(Value::Ints(ints(list.split(']').next()?)));
    }
    let number: String = rest.chars().take_while(char::is_ascii_digit).collect();
    number.parse().ok().map(|n| Value::Ints(vec![n]))
}

fn ints(text: &str) -> Vec<u32> {
    text.split(',').filter_map(|n| n.trim().parse().ok()).collect()
}

fn to_game(attrs: &Attrs) -> Option<GameDef> {
    let get = |key: &str| attrs.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v);
    let text = |key: &str| match get(key) {
        Some(Value::Str(s)) if !s.is_empty() => Some(s.as_str()),
        _ => None,
    };
    let name = text("GameName")?;
    let data_dir = data_dir(text("GameDataPath").unwrap_or(""))?;
    let id = text("GameShortName").map_or_else(|| slug(name), str::to_ascii_lowercase);
    let steam_ids = match get("GameSteamId") {
        Some(Value::Ints(ids)) => ids.clone(),
        _ => Vec::new(),
    };
    let mut executables = Vec::new();
    for (key, title) in [("GameBinary", name), ("GameLauncher", "Launcher")] {
        if let Some(binary) = text(key) {
            executables.push(ExecutableDef { title: title.to_owned(), binary: binary.replace('\\', "/") });
        }
    }
    let mut mo2_names = vec![name.to_owned()];
    if let Some(short) = text("GameShortName").filter(|s| !s.eq_ignore_ascii_case(name)) {
        mo2_names.push(short.to_owned());
    }
    let path = |key: &str| text(key).map(|p| p.replace('\\', "/")).unwrap_or_default();
    // MO2's default: the short name (our id).
    let nexus_domain = text("GameNexusName").map_or_else(|| id.clone(), str::to_owned);
    Some(GameDef {
        id,
        name: name.to_owned(),
        steam_ids,
        data_dir,
        mo2_names,
        executables,
        documents_dir: path("GameDocumentsDirectory"),
        saves_dir: path("GameSavesDirectory"),
        save_ext: text("GameSaveExtension").unwrap_or_default().to_owned(),
        nexus_domain,
        nexus_id: match get("GameNexusId") {
            Some(Value::Ints(ids)) => ids.first().copied().unwrap_or_default(),
            _ => 0,
        },
        ..GameDef::default()
    })
}

/// MO2's data path as ours: relative to the game directory, `/` separated. Other
/// placeholders (`%DOCUMENTS%`) are kept; `_ROOT` (mapped by code) is not supported.
fn data_dir(path: &str) -> Option<String> {
    if path.starts_with('_') {
        return None;
    }
    let path = path.replace('\\', "/");
    let path = path.strip_prefix("%GAME_PATH%").unwrap_or(&path);
    Some(path.trim_matches('/').to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_class_attributes() {
        let py = r#"
class Checker(mobase.ModDataChecker):
    def x(self):
        GameName = "not me"

class MyGame(BasicGame):
    Name = "My Game Support Plugin"
    GameName = "My Game"
    GameShortName = "MyGame"  # comment
    GameSteamId = [
        10, 20,
    ]
    GameBinary = r"bin\x64\game.exe"
    GameDataPath = "%GAME_PATH%/Content/Paks/~mods"
    GameSavesDirectory = (
        r"%USERPROFILE%\AppData\LocalLow\"
        "My Game/Saves"
    )
    GameSaveExtension = "sav"
    GameNexusName = "mygame"
    GameNexusId = 1234
"#;
        let games = parse_python(py);
        assert_eq!(games.len(), 1);
        let g = &games[0];
        assert_eq!((g.id.as_str(), g.name.as_str()), ("mygame", "My Game"));
        assert_eq!(g.steam_ids, [10, 20]);
        assert_eq!(g.data_dir, "Content/Paks/~mods");
        assert_eq!(g.executables[0].binary, "bin/x64/game.exe");
        assert_eq!(g.mo2_names, ["My Game", "MyGame"]);
        assert_eq!(g.saves_dir, "%USERPROFILE%/AppData/LocalLow/My Game/Saves");
        assert_eq!(g.save_ext, "sav");
        assert_eq!((g.nexus_domain.as_str(), g.nexus_id), ("mygame", 1234));
    }

    #[test]
    fn skips_code_mapped_roots_and_reads_ini() {
        let py = "class G(BasicGame):\n    GameName = \"G\"\n    GameDataPath = \"_ROOT\"\n";
        assert!(parse_python(py).is_empty());

        let ini = "[DEFAULT]\nGameName=Ini Game\nGameSteamId=5\nGameBinary=g.exe\nGameDataPath=%DOCUMENTS%/G/Mods\n";
        let g = parse_ini(ini).unwrap();
        assert_eq!((g.steam_ids.as_slice(), g.data_dir.as_str()), (&[5][..], "%DOCUMENTS%/G/Mods"));
    }
}
