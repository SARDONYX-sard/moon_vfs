//! Prepare a draft for the winning physical file in Data. Save in the editor commits it.

use super::{
    ExecutablesWindow,
    editor::{Program, template},
};
use crate::app::App;
use moon_core::instance::Executable;
use std::path::{Path, PathBuf};

pub(crate) fn can_register(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|s| s.to_str()) else { return false };
    match ext.to_ascii_lowercase().as_str() {
        "exe" | "jar" => true,
        // cmd interprets these even when passed by a caller as a single argument.
        "bat" | "cmd" => {
            path.file_name().is_some_and(|s| !s.to_string_lossy().contains(['&', '|', '<', '>', '^', '%', '!', '"']))
        }
        _ => false,
    }
}

fn java() -> Option<PathBuf> {
    let home = std::env::var_os("JAVA_HOME").map(|p| PathBuf::from(p).join("bin"));
    let path = std::env::var_os("PATH").unwrap_or_default();
    home.into_iter()
        .chain(std::env::split_paths(&path))
        .filter(|p| p.is_absolute())
        .flat_map(|dir| ["javaw.exe", "java.exe", "java"].map(|file| dir.join(file)))
        .find(|p| p.is_file())
        .or_else(|| rfd::FileDialog::new().set_file_name("javaw.exe").pick_file())
}

fn draft(path: &Path, game: &Path) -> Option<Executable> {
    if !can_register(path) {
        return None;
    }
    let title = path.file_stem()?.to_string_lossy().into_owned();
    let working_dir = template(path.parent()?, game);
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let (binary, arguments) = match ext.as_str() {
        "jar" => (java()?.display().to_string(), format!("-jar \"{}\"", path.display())),
        "bat" | "cmd" => (
            std::env::var("COMSPEC").unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".into()),
            format!("/D /C \".\\{}\"", path.file_name()?.to_string_lossy()),
        ),
        _ => (template(path, game), String::new()),
    };
    Some(Executable { title, binary, working_dir, arguments, ..Default::default() })
}

impl App {
    pub(crate) fn add_data_executable(&mut self, path: &Path) {
        let Some(session) = &self.session else { return };
        let Some(mut exe) = draft(path, &session.instance.config.game_dir) else { return };
        let mut window = match self.executables.take().map_or_else(|| ExecutablesWindow::new(session, 0), Ok) {
            Ok(window) => window,
            Err(e) => return self.error(e.to_string()),
        };
        // Titles identify programs in the run list. Preserve custom entries and pending edits.
        let base = exe.title.clone();
        for n in 2.. {
            if !window.programs.iter().any(|p| p.exe.title.eq_ignore_ascii_case(&exe.title)) {
                break;
            }
            exe.title = format!("{base} ({n})");
        }
        window.selected = window.programs.len();
        window.programs.push(Program::new(exe, &session.instance.game.force_load));
        self.executables = Some(window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_the_winning_program_and_use_its_folder() {
        let game = Path::new("/game");
        let exe = draft(Path::new("/game/Data/tools/My Tool.EXE"), game).unwrap();
        assert_eq!(exe.title, "My Tool");
        assert_eq!(exe.binary, "%GAME_DIR%/Data/tools/My Tool.EXE");
        assert_eq!(exe.working_dir, "%GAME_DIR%/Data/tools");
        let batch = draft(Path::new("/mods/a/My Tool.bat"), game).unwrap();
        assert_eq!(batch.working_dir, "/mods/a");
        assert_eq!(batch.arguments, r#"/D /C ".\My Tool.bat""#);
        assert!(!can_register(Path::new("a&b.cmd")));
        assert!(!can_register(Path::new("Tool.exe.txt")));
        assert!(can_register(Path::new("Tool.jar")));
    }
}
