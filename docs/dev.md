# Development

Run Cargo commands from the workspace root. See [Cargo.toml](../Cargo.toml) for the Rust version and [CI setup](../.github/actions/setup-rust/action.yaml) for platform dependencies.

## Build and run

| Command | Result |
| --- | --- |
| `cargo run` | Run the GUI in debug mode |
| `cargo run --release` | Run the optimized GUI with LTO |
| `cargo install-bin <dir>` | Build with `release-no-lto` and install the executable in the specified directory |
| `cargo install-bin -f <dir>` | Also stop processes running that exact executable before replacing it |

`cargo install-bin -f "D:\GAME\moon_vfs"` installs `D:\GAME\moon_vfs\moon_vfs.exe` and creates the directory if needed. Both `-f` and `--force` wait until the build and staging copy succeed before stopping the running app.

`install-bin` and `cargo xtask dist` build with the `mimalloc` feature of `moon_gui`, its memory allocator. For a manual build add `--features mimalloc`.

On Windows, `install-bin` and `cargo xtask dist` put the DLLs and proxies in `usvfs/` beside `moon_vfs.exe`. The license goes in `licenses/LICENSE-vfs`. The installer preserves existing files even with `--force` and skips the download when all four binaries are present in `usvfs/`.

A custom DLL path takes precedence. Otherwise the app looks for `usvfs/usvfs_x64.dll` first, then `usvfs_x64.dll` beside the executable for older installations.

## Checks

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --features moon_gui/mimalloc --locked -- -D warnings
cargo nextest run --workspace --locked
cargo test --workspace --doc --locked
cargo xtask test-plugin
```

Use `cargo test --workspace --locked` for Rust tests if you don't have Nextest.
See [Lua plugins](plugin.md) for individual plugin tests and LuaLS type generation.

Count the heap allocations of a frame of each tab and of each edit, on a generated list of 600 mods:

```sh
cargo test -p moon_gui --profile release-no-lto alloc_profile -- --ignored --nocapture
```

Set `MOON_DHAT=<dir>` to also write the call sites, for the [DHAT viewer](https://nnethercote.github.io/dh_view/dh_view.html).

[CI](../.github/workflows/ci.yaml) checks Windows, Linux and macOS. After changing a GitHub Actions `uses:` entry, run `gh actions-lock` and commit [actions.lock](../.github/workflows/actions.lock).

## Packages

| Command | Profile | Output under `target/dist/` |
| --- | --- | --- |
| `cargo xtask dist` | `release-no-lto` | `moon_vfs-<version>-dev-<os>-<arch>.zip` |
| `cargo xtask dist --release` | `release` | `moon_vfs-<version>-<os>-<arch>.zip` |

Windows packages include the pinned usvfs DLLs and proxies. Append `--usvfs-dir <dir>` to use a local build.

## Releases

Run the checks above and start with a clean working tree. **`cargo xtask release <version>` pushes the commit and tag to origin.** It updates the workspace version and lockfile, commits any version change, and creates the annotated tag `v<version>`. The [release workflow](../.github/workflows/release.yaml) builds and publishes the packages. Windows and Linux are required. If only macOS fails, the release goes out without it; `gh run rerun <run-id> --failed` adds it later.

Use `cargo release --minor` (equivalent to `cargo xtask release --minor`) to calculate the next release from `[workspace.package].version`. This also commits, tags and pushes. Starting from `0.3.1`, `--patch` releases `0.3.2`, `--minor` releases `0.4.0` and `--major` releases `1.0.0`. A bump removes any prerelease suffix. Use `cargo release --current` to tag and push the current version unchanged.

`moon_gui` and `moon_lua` use the workspace version for the app and generated LuaLS header. Other local crates stay at `0.0.0`.

## Workspace

| Area | Main crates |
| --- | --- |
| GUI, mod list and translations | `moon_gui`, `moon_grid`, `moon_i18n` |
| Instances, profiles, MO2 import and SQLite storage | `moon_core`, `moon_store` |
| File conflicts and deployment | `moon_overlay`, `moon_deploy` |
| Lua plugin runtime and bindings | `moon_lua` |
| Build and release tasks | `xtask` |

The GUI uses `egui_glass` and `egui_code_editor` from [egui_widgets](https://github.com/SARDONYX-sard/egui_widgets). Keep their Git revisions in the root `Cargo.toml` in sync so both use the same copy of `egui_glass`.

See [crates](../crates) for all packages and [MO2 parity](mo2-parity.md) for feature coverage.
