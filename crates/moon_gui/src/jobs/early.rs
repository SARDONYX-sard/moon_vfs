//! The DLLs a run loads before the game's own code (see `moon_deploy::early`): the proxies
//! found in the programs' import tables, and the game definition's `force_load`.

use std::{
    ffi::OsString,
    path::{MAIN_SEPARATOR_STR, Path, PathBuf},
};

use moon_core::game::ForceLoad;
use moon_deploy::{Backend, early};
use moon_overlay::{MountPlan, Overlay, PlannedFile};

/// Files needed before the initial process can see the hooked overlay.
pub(super) fn launch_files(plan: &MountPlan, overlay: &Overlay, spec: &moon_deploy::LaunchSpec) -> Vec<PlannedFile> {
    let cwd = spec.working_dir();
    let files = plan.files(overlay);
    let program = files.iter().find(|f| same_path(&plan.target.join(&f.rel), &spec.program)).cloned();
    // A virtual-only working directory needs a real directory. Placing one of its files
    // creates it through the same tracked deployment, without leaving empty folders behind.
    let anchor = cwd.as_ref().filter(|dir| !dir.is_dir()).and_then(|dir| {
        files.iter().find(|f| plan.target.join(&f.rel).ancestors().skip(1).any(|p| same_path(p, dir))).cloned()
    });
    program.into_iter().chain(anchor).collect()
}

/// Ask `backend` to load every proxy into its program once hooked. Returns the files to make
/// real for the run instead, when the backend cannot (a usvfs DLL without force loads).
pub(super) fn load(
    backend: &mut dyn Backend,
    (plan, overlay): (&MountPlan, &Overlay),
    program: &Path,
    rules: &[ForceLoad],
    game_dir: &Path,
) -> Vec<PlannedFile> {
    // The program and those it starts hooked that import proxies too (an Unreal bootstrap's
    // game executable).
    let programs = early::programs(program);
    let mut files = Vec::new();
    for program in &programs {
        let proxies = early::proxies(plan, overlay, program);
        if proxies.is_empty() {
            continue;
        }
        // Native separators: usvfs matches the paths as given.
        let paths: Vec<_> = proxies.iter().map(|f| plan.target.join(f.rel.replace('/', MAIN_SEPARATOR_STR))).collect();
        if !backend.force_load(&process_name(program), &paths) {
            files.extend(early::early_files(plan, overlay, program));
        }
    }
    if !rules.is_empty() {
        let planned = plan.files(overlay);
        for rule in rules {
            let libraries: Vec<PathBuf> = rule.libraries.iter().map(|l| library_path(l, game_dir)).collect();
            for process in processes(rule, &programs) {
                if !backend.force_load(&process, &libraries) {
                    let wanted = |f: &&PlannedFile| libraries.iter().any(|l| same_path(&plan.target.join(&f.rel), l));
                    files.extend(planned.iter().filter(wanted).cloned());
                }
            }
        }
    }
    files.sort_by(|a, b| a.rel.cmp(&b.rel));
    files.dedup_by(|a, b| a.rel == b.rel);
    files
}

/// The program's file name in its own spelling on disk: usvfs compares it as given.
fn process_name(program: &Path) -> OsString {
    let real = std::fs::canonicalize(program).unwrap_or_else(|_| program.to_path_buf());
    real.file_name().unwrap_or_default().to_owned()
}

/// The programs of the run `rule` names; a plain name that is none of them (a launcher's
/// child found nowhere on disk) is taken as it is.
fn processes(rule: &ForceLoad, programs: &[PathBuf]) -> Vec<OsString> {
    let pattern = rule.process.trim();
    if pattern.is_empty() {
        return Vec::new();
    }
    let matched: Vec<OsString> = programs
        .iter()
        .map(|p| process_name(p))
        .filter(|n| moon_core::instance::wildcard(pattern, &n.to_string_lossy()))
        .collect();
    if matched.is_empty() && !pattern.contains(['*', '?']) { vec![pattern.into()] } else { matched }
}

/// A library of a rule: absolute, or relative to the game folder.
fn library_path(library: &str, game_dir: &Path) -> PathBuf {
    let native = library.trim().replace(['/', '\\'], MAIN_SEPARATOR_STR);
    let path = Path::new(&native);
    if path.is_absolute() { path.to_path_buf() } else { game_dir.join(path) }
}

/// Same file, whatever the separators and case (Windows paths).
fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('\\', "/").to_lowercase();
    norm(a) == norm(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_name_the_run_s_programs_by_pattern() {
        let programs = [PathBuf::from("/g/Game.exe"), PathBuf::from("/g/Game/Binaries/Win64/Game-Win64-Shipping.exe")];
        let rule = |p: &str| ForceLoad { process: p.into(), libraries: Vec::new() };
        assert_eq!(processes(&rule("*-Win64-Shipping.exe"), &programs), ["Game-Win64-Shipping.exe"]);
        assert_eq!(processes(&rule("game.exe"), &programs), ["Game.exe"], "any case");
        assert_eq!(processes(&rule("Child.exe"), &programs), ["Child.exe"], "a plain name is kept");
        assert!(processes(&rule("*-WinGDK-*.exe"), &programs).is_empty());
        assert!(processes(&rule(" "), &programs).is_empty());
    }

    #[test]
    fn a_program_and_folder_only_mods_have_are_made_real() {
        let tmp = tempfile::tempdir().unwrap();
        let (target, layer) = (tmp.path().join("Data"), tmp.path().join("mod"));
        std::fs::create_dir_all(layer.join("tools")).unwrap();
        for file in ["d_merge.exe", "tools/a.txt", "other.txt"] {
            std::fs::write(layer.join(file), "").unwrap();
        }
        let overlay = Overlay::resolve(&[moon_overlay::scan_dir(&layer).unwrap()]);
        let plan = MountPlan { target: target.clone(), layers: vec![layer], ..MountPlan::default() };
        let spec = moon_deploy::LaunchSpec {
            program: target.join("D_Merge.exe"),
            cwd: Some(target.join("tools")),
            ..Default::default()
        };
        let rels: Vec<_> = launch_files(&plan, &overlay, &spec).into_iter().map(|f| f.rel).collect();
        assert_eq!(rels, ["d_merge.exe", "tools/a.txt"]);
    }

    #[test]
    fn libraries_are_below_the_game_folder_unless_absolute() {
        let game = Path::new("/g");
        assert!(same_path(
            &library_path("Game/Binaries/Win64/dinput8.dll", game),
            &game.join("game/binaries/win64/DINPUT8.dll")
        ));
        assert!(same_path(&library_path("Game\\x.dll", game), &game.join("Game/x.dll")));
    }
}
