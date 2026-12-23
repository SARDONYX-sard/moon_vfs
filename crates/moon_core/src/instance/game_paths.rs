//! The game's own folders outside the game directory (documents, saves), from the path
//! templates of its definition, in MO2's placeholders.
//!
//! A template may name folders by pattern (`*`, `?`): Steam keeps cloud saves under the
//! user's account number, `%STEAM%/userdata/*/<app id>/remote`, which no template can spell
//! (MO2's game plugins list those folders in code).

use std::path::{Component, Path, PathBuf};

use super::Instance;
use crate::GameDef;

/// The variables a path template may start with, in the order [`expand`] tries them. Plugin
/// types and the game editor offer them; a test keeps the plugin types in step.
pub const PATH_VARIABLES: [&str; 7] =
    ["%GAME_PATH%", "%GAME_DOCUMENTS%", "%DOCUMENTS%", "%USERPROFILE%", "%LOCALAPPDATA%", "%APPDATA%", "%STEAM%"];

/// Expand `template`, which may start with one of [`PATH_VARIABLES`]: the game folder, the
/// game's documents folder, Documents, the user's folder, `AppData/Local`, `AppData/Roaming`,
/// the Steam client's folder. `None` when it uses a folder that is unknown here, or is
/// empty. `..` is resolved, as MO2's templates use it (`%GAME_DOCUMENTS%/../../SaveGames`).
pub(crate) fn expand(template: &str, game: &Path, game_documents: Option<&Path>) -> Option<PathBuf> {
    if template.trim().is_empty() {
        return None;
    }
    let template = template.replace('\\', "/");
    let Some(at) = PATH_VARIABLES.iter().position(|var| template.starts_with(var)) else {
        if template.contains('%') {
            return None;
        }
        return Some(below(PathBuf::new(), &template));
    };
    let base = match at {
        0 => Some(game.to_path_buf()),
        1 => game_documents.map(Path::to_path_buf),
        2 => dirs::document_dir(),
        3 => dirs::home_dir(),
        4 => dirs::data_local_dir(),
        5 => dirs::data_dir(),
        _ => moon_steam::steam_roots().into_iter().next(),
    }?;
    Some(below(base, &template[PATH_VARIABLES[at].len()..]))
}

/// `rest` below `base`, with `..` resolved.
fn below(base: PathBuf, rest: &str) -> PathBuf {
    let mut out = base;
    for part in Path::new(rest.trim_start_matches('/')).components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(name) => out.push(name),
            _ => {}
        }
    }
    out
}

impl GameDef {
    /// The game's documents folder (Bethesda: `Documents/My Games/<game>`), for the game
    /// installed in `game_dir`.
    pub fn documents_dir_in(&self, game_dir: &Path) -> Option<PathBuf> {
        expand(&self.documents_dir, game_dir, None)
    }

    /// The saves template in use: the definition's, else the Steam Cloud folder of a Steam
    /// game.
    pub fn saves_template(&self) -> String {
        match (self.saves_dir.trim(), self.steam_ids.first()) {
            ("", Some(id)) => crate::game::steam_save_path(*id)
                .map_or_else(|| format!("%STEAM%/userdata/*/{id}/remote"), str::to_owned),
            (template, _) => template.to_owned(),
        }
    }

    /// Prefer the active Steam user over the most recently modified directory.
    pub fn saves_dir_in(&self, game_dir: &Path) -> Option<PathBuf> {
        let docs = self.documents_dir_in(game_dir);
        let template = self.saves_template();
        let path = expand(&template, game_dir, docs.as_deref())?;
        if !self.steam_ids.is_empty()
            && template.contains('*')
            && let Some(id) = moon_steam::active_steam_id()
        {
            return account_saves(path, &template, id);
        }
        resolve(path)
    }
}

// Steam Cloud uses the low 32 bits, while game-defined save paths may use
// either representation. Only specialize bare wildcards when a matching
// account directory exists. Other wildcards may represent character names.
fn account_saves(path: PathBuf, template: &str, id: u64) -> Option<PathBuf> {
    let account = (id as u32).to_string();
    let steam_id = id.to_string();
    if template.replace('\\', "/").starts_with("%STEAM%/userdata/*/") {
        let mut scoped = PathBuf::new();
        let mut replaced = false;
        for part in &path {
            if !replaced && part == "*" && scoped.ends_with("userdata") {
                scoped.push(&account);
                replaced = true;
            } else {
                scoped.push(part);
            }
        }
        return resolve(scoped).filter(|p| p.is_dir());
    }
    if path.ends_with("7656*") {
        return Some(path.with_file_name(steam_id));
    }
    if path.ends_with("*") {
        for name in [steam_id, account] {
            let candidate = path.with_file_name(name);
            if candidate.is_dir() {
                return Some(candidate);
            }
        }
    }
    resolve(path)
}

impl Instance {
    /// The game's documents folder (Bethesda: `Documents/My Games/<game>`).
    pub fn game_documents_dir(&self) -> Option<PathBuf> {
        self.game.documents_dir_in(&self.config.game_dir)
    }

    /// Where the game writes its saves. A Steam game without a saves folder in its definition
    /// gets its Steam Cloud folder, when there is one.
    pub fn saves_dir(&self) -> Option<PathBuf> {
        self.game.saves_dir_in(&self.config.game_dir)
    }

    /// Whether the game has a saves folder to show, without looking for it.
    pub fn has_saves(&self) -> bool {
        !self.game.saves_dir.trim().is_empty() || !self.game.steam_ids.is_empty()
    }
}

/// `path` with its pattern parts (`*`, `?`) matched against the folders on disk: the most
/// recently changed existing match. A path without patterns is returned as it is.
fn resolve(path: PathBuf) -> Option<PathBuf> {
    let is_pattern = |s: &str| s.contains(['*', '?']);
    if !is_pattern(&path.to_string_lossy()) {
        return Some(path);
    }
    let mut found = vec![PathBuf::new()];
    for part in path.components() {
        let name = part.as_os_str().to_string_lossy();
        if !is_pattern(&name) {
            found.iter_mut().for_each(|f| f.push(part));
            continue;
        }
        found = found
            .iter()
            .filter_map(|dir| std::fs::read_dir(dir).ok())
            .flatten()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter(|e| wildcard(&name, &e.file_name().to_string_lossy()))
            .map(|e| e.path())
            .collect();
    }
    found.into_iter().filter(|p| p.is_dir()).max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
}

/// `name` matches `pattern` (`*` any run, `?` one character), ignoring case.
pub fn wildcard(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) =
        (pattern.to_lowercase().chars().collect(), name.to_lowercase().chars().collect());
    // Classic two-pointer match with backtracking to the last `*`.
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while j < n.len() {
        if i < p.len() && (p[i] == '?' || p[i] == n[j]) {
            (i, j) = (i.saturating_add(1), j.saturating_add(1));
        } else if i < p.len() && p[i] == '*' {
            (star, mark, i) = (Some(i), j, i.saturating_add(1));
        } else if let Some(s) = star {
            (i, mark, j) = (s.saturating_add(1), mark.saturating_add(1), mark.saturating_add(1));
        } else {
            return false;
        }
    }
    p[i..].iter().all(|&c| c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_and_resolves_parents() {
        let game = Path::new("/games/g");
        let docs = Path::new("/docs/My Games/G");
        assert_eq!(expand("%GAME_PATH%/Saves", game, None).unwrap(), Path::new("/games/g/Saves"));
        assert_eq!(expand("%GAME_DOCUMENTS%/../../SaveGames", game, Some(docs)).unwrap(), Path::new("/docs/SaveGames"));
        assert_eq!(expand("%GAME_DOCUMENTS%/Saves", game, None), None);
        assert_eq!(expand("%UNKNOWN%/x", game, None), None);
        assert_eq!(expand("", game, None), None);
    }

    #[test]
    fn steam_accounts_are_selected_by_template() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let id = 76_561_197_960_265_770;
        let cloud = "%STEAM%/userdata/*/77/remote";
        let pattern = root.join("userdata/*/77/remote");
        std::fs::create_dir_all(root.join("userdata/55/77/remote")).unwrap();
        assert_eq!(account_saves(pattern.clone(), cloud, id), None);
        let active = root.join("userdata/42/77/remote");
        std::fs::create_dir_all(&active).unwrap();
        assert_eq!(account_saves(pattern, cloud, id), Some(active));
        assert_eq!(account_saves(root.join("7656*"), "7656*", id), Some(root.join(id.to_string())));
        assert_eq!(account_saves(root.join("userdata/*"), "userdata/*", id), Some(root.join("userdata/42")));
        let other = root.join("characters/hero");
        std::fs::create_dir_all(&other).unwrap();
        assert_eq!(account_saves(root.join("characters/*"), "characters/*", id), Some(other));
    }

    #[test]
    fn stellar_blade_uses_account_saves_unless_configured() {
        let mut game = GameDef { steam_ids: vec![3_489_700], ..Default::default() };
        assert_eq!(game.saves_template(), "%LOCALAPPDATA%/SB/Saved/SaveGames/7656*");
        game.saves_dir = "%GAME_PATH%/custom".into();
        assert_eq!(game.saves_dir_in(Path::new("game")), Some(PathBuf::from("game/custom")));
    }

    #[test]
    fn patterns_match_folders_on_disk() {
        assert!(wildcard("*", "406621538") && wildcard("data?", "DATA1") && wildcard("a*c", "abbc"));
        assert!(!wildcard("a*c", "abd") && !wildcard("?", ""));
        let tmp = tempfile::tempdir().unwrap();
        let saves = tmp.path().join("userdata/123/2246340/remote");
        std::fs::create_dir_all(&saves).unwrap();
        std::fs::create_dir_all(tmp.path().join("userdata/456/other")).unwrap();
        assert_eq!(resolve(tmp.path().join("userdata/*/2246340/remote")), Some(saves));
        assert_eq!(resolve(tmp.path().join("userdata/*/1/remote")), None);
        assert_eq!(resolve(tmp.path().join("plain")), Some(tmp.path().join("plain")));
    }
}
