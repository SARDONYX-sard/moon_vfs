//! Project tasks, run as `cargo xtask <task>` (an alias in `.cargo/config.toml`).
//!
//! - `dist [--release] [--usvfs-dir <dir>]`: build the executable and pack it with the usvfs
//!   files into `target/dist/moon_vfs-<version>[-dev]-<os>-<arch>.zip`. Without `--release` it
//!   is a development build (profile `release-no-lto`, `-dev` in the name): what untagged
//!   commits get.
//! - `release <version>` or `release --minor`: set the workspace version, commit, tag and push both;
//!   CI tests the commit, the Release workflow builds and publishes the tag.
//! - `dev-files [dir]`: put `usvfs/` and `reloaded/` in `<dir>` (default `target/debug`).
//! - `lua-types`: write the LuaLS definitions of the plugin API into `examples/plugins`.
//! - `test-plugin [dir]`: run one Lua plugin's tests, or all example plugins' tests.

mod dist;
mod install_bin;
mod release;
mod reloaded;
mod usvfs;

use std::{
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

type Result<T, E = String> = std::result::Result<T, E>;

const HELP: &str = "\
Usage: cargo xtask <task>

Tasks:
  install-bin [-f | --force] <dir>
                             Build release-no-lto and install the executable in <dir>.
                             On Windows, add missing binaries under usvfs/.
                             --force stops processes running that exact file first.
  dist [--release] [--usvfs-dir <dir>]
                             Build and pack target/dist/moon_vfs-<version>[-dev]-<os>-<arch>.zip.
                             --release: the release build (LTO), for tags; without it a
                             development build (profile release-no-lto, `-dev` in the name).
                             The usvfs files come from the pinned vfs release, or from <dir>.
  release <version>          Set the workspace version (e.g. 0.1.0), commit, tag v<version>
                             and push them; CI tests, the Release workflow builds and publishes.
  release --major | --minor | --patch
                             Bump the workspace version and run the same release process.
                             Shortcut: cargo release --minor
  release --current          Tag and push the current workspace version without bumping it.
  dev-files [dir]            Put the files a run needs next to the program in <dir> (default
                             target/debug): usvfs/, and reloaded/ (moon_vfs's Reloaded-II
                             bootstrapper, the pinned loader release, the hooks library).
  lua-types                  Write the plugin API's LuaLS definitions into examples/plugins.
  test-plugin [dir]          Run a Lua plugin's tests/*.lua. Omit dir to test all examples.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["dist", rest @ ..] => dist::Options::parse(rest).and_then(|o| dist::run(&o)),
        ["install-bin", rest @ ..] => install_bin::run(rest),
        ["release", "-h" | "--help"] => {
            println!("{HELP}");
            Ok(())
        }
        ["release", rest @ ..] => release::run(rest),
        ["dev-files", dir] => dev_files(Path::new(dir)),
        ["dev-files"] => dev_files(&target_dir().join("debug")),
        ["test-plugin"] => report_plugin_tests(&moon_lua::testing::run_all(&root().join("examples/plugins"))),
        ["test-plugin", dir] => report_plugin_tests(&moon_lua::testing::run(Path::new(dir))),
        ["lua-types"] => {
            let dir = root().join("examples/plugins");
            moon_lua::api::write_types(&dir).map_err(|e| format!("{}: {e}", dir.display()))
        }
        ["help" | "-h" | "--help"] | [] => {
            println!("{HELP}");
            Ok(())
        }
        _ => Err(format!("unknown task: {}\n\n{HELP}", args.join(" "))),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The files next to the program a run needs, for development builds.
fn dev_files(dir: &Path) -> Result<()> {
    usvfs::install_missing(dir, || usvfs::files(None, &target_dir().join("xtask")))?;
    reloaded::install_missing(dir, "dev")
}

fn report_plugin_tests(summary: &moon_lua::testing::Summary) -> Result<()> {
    print!("{}", summary.report);
    if summary.failed > 0 || summary.passed == 0 { Err("plugin tests failed".into()) } else { Ok(()) }
}

/// The workspace root: two levels above this crate.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// Cargo's target directory (`CARGO_TARGET_DIR` when set).
fn target_dir() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root().join("target"), PathBuf::from)
}

/// Run a program in the workspace root, failing when it fails.
fn run(program: &str, args: &[&str]) -> Result<()> {
    run_with_env(program, args, &[])
}

fn run_with_env(program: &str, args: &[&str], env: &[(&str, &str)]) -> Result<()> {
    println!("> {program} {}", args.join(" "));
    let status = Command::new(program)
        .args(args)
        .envs(env.iter().copied())
        .current_dir(root())
        .status()
        .map_err(|e| format!("{program}: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("`{program} {}` failed ({status})", args.join(" "))) }
}

/// The output of a program run in the workspace root.
fn output(program: &str, args: &[&str]) -> Result<String> {
    let out = Command::new(program).args(args).current_dir(root()).output().map_err(|e| format!("{program}: {e}"))?;
    if !out.status.success() {
        return Err(format!("`{program} {}` failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The `version` of `[workspace.package]`.
fn workspace_version() -> Result<String> {
    let text = std::fs::read_to_string(root().join("Cargo.toml")).map_err(|e| format!("Cargo.toml: {e}"))?;
    release::find_version(&text).map(|(_, v)| v.to_owned()).ok_or_else(|| "no workspace version in Cargo.toml".into())
}
