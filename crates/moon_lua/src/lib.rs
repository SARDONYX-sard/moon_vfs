//! Lua plugins (see `docs/plugin.md`): one folder per plugin under the home's `plugins`
//! folder, each in its own sandboxed Lua state on one plugin thread.
//!
//! The GUI holds a [`Host`]: it sends calls (a tool, an event, `before_run`) with a
//! [`Snapshot`] of the open instance and gets [`Message`]s back through the callback given
//! at start. What a plugin asks for comes back as [`Effect`]s the GUI applies itself.

pub mod api;
pub mod compat;
mod ctx;
mod dialog;
mod file_version;
mod game_files;
mod host;
mod json;
mod locale;
mod manifest;
mod mod_action;
mod paths;
pub mod permission;
mod sandbox;
pub mod snapshot;
pub mod testing;
mod tree;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};

use crossbeam_channel::Sender;

use self::host::Job;
pub use self::{
    ctx::{Effect, Level},
    dialog::{Answer, Ask, AskKind},
    host::Event,
    locale::Locales,
    manifest::{Field, FieldKind, Info, Value, Values},
    mod_action::{EditBatch, FileEdit, Listing, ModEdit, ModTarget, Reach, Replacement},
    paths::PATHS,
    snapshot::{Run, Snapshot},
};

/// A plugin folder, as Settings › Plugins lists it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plugin {
    /// Folder name: what "on" is stored by.
    pub folder: String,
    pub dir: PathBuf,
    pub enabled: bool,
    /// What it says about itself; `None` while it is off (its code has not run) or broken.
    pub info: Option<Info>,
    /// Why it failed to load.
    pub error: Option<String>,
    /// Its translations (empty while it is off): for `@key` labels.
    pub locales: Locales,
}

/// What one call asked for, or why it failed.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    /// The plugin's id.
    pub plugin: String,
    pub effects: Vec<Effect>,
    pub error: Option<String>,
}

/// What the plugin thread tells the GUI.
#[derive(Debug, PartialEq)]
pub enum Message {
    /// The plugins were (re)loaded: read [`Host::plugins`] again.
    Loaded,
    /// A call ended with effects or an error.
    Done(Outcome),
    /// What a running call does (`line`, shown with a spinner until the next one), or that it
    /// ended (`None`).
    Busy { plugin: String, line: Option<(Level, String)> },
    /// A plugin waits on a dialog: show it, then answer it (or drop it to cancel).
    Ask(Box<Ask>),
    /// A context-menu action finished preparing its edit.
    ModAction { token: u64, result: Result<Option<ModEdit>, String> },
    /// An `installed` event or a tool of `plugin` asks to edit mods within `reach`. `instance`
    /// is the snapshot's folder: another one may be open by now, with mods of the same names.
    ModEdits { plugin: String, instance: String, reach: Reach, batch: EditBatch },
}

/// What the installer plugins made of an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallPlan {
    /// No installer took it: install it the built-in way.
    Builtin,
    /// Installer `plugin` took it and the user cancelled.
    Cancel { plugin: String },
    /// Installer `plugin` took it: `(archive path, path in the mod)` of each file to install.
    Moves { plugin: String, moves: Vec<(String, String)> },
}

/// The GUI's handle on the plugin thread. Cloned into job threads (`before_run` is asked
/// from the launch job).
#[derive(Debug, Clone)]
pub struct Host {
    jobs: Sender<Job>,
    list: Arc<Mutex<Vec<Plugin>>>,
}

impl Host {
    /// Start the plugin thread for the plugins in `dir` and load those in `enabled`
    /// (folder names). `notify` gets every [`Message`]; it runs on the plugin thread.
    pub fn start(
        dir: PathBuf,
        enabled: BTreeSet<String>,
        settings: BTreeMap<String, Values>,
        notify: impl Fn(Message) + Send + 'static,
    ) -> Self {
        let (jobs, rx) = crossbeam_channel::unbounded();
        let list = Arc::new(Mutex::new(Vec::new()));
        let shared = Arc::clone(&list);
        // Without a thread the calls are dropped (`before_run` passes the run through).
        let _ = std::thread::Builder::new()
            .name("lua_plugins".into())
            .spawn(move || host::run(dir, &rx, shared, Box::new(notify)));
        let host = Self { jobs, list };
        host.reload(enabled, settings);
        host
    }

    /// The plugin folders found at the last (re)load.
    pub fn plugins(&self) -> Vec<Plugin> {
        self.list.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Load the plugins again (their files changed, or one was turned on or off).
    pub fn reload(&self, enabled: BTreeSet<String>, settings: BTreeMap<String, Values>) {
        let _ = self.jobs.send(Job::Reload { enabled, settings });
    }

    /// New settings of plugin `id`, used from the next call.
    pub fn set_settings(&self, id: String, values: Values) {
        let _ = self.jobs.send(Job::Settings { id, values });
    }

    /// The permissions the user allowed plugin `id` (of those it asks for), from the next call.
    pub fn set_granted(&self, id: String, permissions: BTreeSet<String>) {
        let _ = self.jobs.send(Job::Granted { id, permissions });
    }

    /// Run plugin `id`'s tool. `mods` lists what [`Reach::All`] covers.
    pub fn run_tool(&self, id: String, mods: Listing, snap: Snapshot) {
        let _ = self.jobs.send(Job::Tool { id, mods, snap: Box::new(snap) });
    }

    /// Run a plugin's action on the MOD selected by the host.
    pub fn run_mod_action(&self, id: String, token: u64, target: ModTarget, snap: Snapshot) -> bool {
        self.jobs.send(Job::ModAction { id, token, target, snap: Box::new(snap) }).is_ok()
    }

    /// Tell every plugin of the snapshot's game about `event`.
    pub fn event(&self, event: Event, snap: Snapshot) {
        let _ = self.jobs.send(Job::Event { event, snap: Box::new(snap) });
    }

    /// Let the plugins change a launch; blocks until they have. `None`: a plugin cancelled
    /// it. Without a plugin thread the run is returned unchanged.
    pub fn before_run(&self, run: Run, snap: Snapshot) -> Option<Run> {
        let (reply, answer) = crossbeam_channel::bounded(1);
        let job = Job::BeforeRun { run: run.clone(), snap: Box::new(snap), reply };
        if self.jobs.send(job).is_err() {
            return Some(run);
        }
        answer.recv().unwrap_or(Some(run))
    }

    /// Ask the installer plugins about an archive of `files` (paths with `/`); blocks until
    /// they have. `fomod`: the archive has a FOMOD installer. Without a plugin thread the
    /// archive is installed the built-in way.
    pub fn install(&self, files: Vec<String>, fomod: bool, snap: Snapshot) -> InstallPlan {
        let (reply, answer) = crossbeam_channel::bounded(1);
        if self.jobs.send(Job::Install { files, fomod, snap: Box::new(snap), reply }).is_err() {
            return InstallPlan::Builtin;
        }
        answer.recv().unwrap_or(InstallPlan::Builtin)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::permission::{READ_TARGET_MOD, WRITE_TARGET_MOD};

    fn write(dir: &std::path::Path, folder: &str, init: &str) {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
        std::fs::write(dir.join(folder).join("init.lua"), compat::declare(init)).unwrap();
    }

    #[test]
    fn path_redirect_requires_permission_and_matching_game() {
        let tmp = tempfile::tempdir().unwrap();
        let id = "skyrim_ini_redirect";
        write(tmp.path(), id, include_str!("../../../examples/plugins/skyrim_ini_redirect/init.lua"));
        let host = Host::start(tmp.path().to_owned(), [id.to_owned()].into(), BTreeMap::new(), |_| {});
        let mut snap = Snapshot::default();
        snap.game.id = "skyrimse".into();
        assert!(host.before_run(Run::default(), snap.clone()).unwrap().path_redirects.is_empty());
        host.set_granted(id.into(), host.plugins()[0].info.as_ref().unwrap().permissions.iter().cloned().collect());
        let run = host.before_run(Run::default(), snap.clone()).unwrap();
        assert_eq!(run.path_redirects["%DOCUMENTS%/My Games/Skyrim.INI/"], "%GAME_DOCUMENTS%/");
        snap.game.id = "skyrimvr".into();
        assert!(host.before_run(Run::default(), snap).unwrap().path_redirects.is_empty());
    }

    #[test]
    fn loads_only_enabled_plugins_and_runs_their_hooks() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "skip_intro",
            r#"return {
                name = "Skip intro",
                permissions = { launch = { "args" } },
                on = {
                    before_run = function(ctx, run) run.args[#run.args + 1] = "-skipintro" end,
                    started = function(ctx, run, pid)
                        assert(not ctx.unsafe or not ctx.unsafe.process)
                        ctx.log.info(run.program .. " " .. pid)
                    end,
                    installed = function(ctx, name) ctx.log.info("installed " .. name) end,
                },
                tool = { title = "Say", run = function(ctx) ctx.ui.notify("hello " .. ctx.game.id) end },
            }"#,
        );
        write(tmp.path(), "off", "error('never runs')");
        write(tmp.path(), "broken", "return 1 +");
        let (tx, rx) = crossbeam_channel::unbounded();
        let enabled = BTreeSet::from(["skip_intro".to_owned(), "broken".to_owned()]);
        let host = Host::start(tmp.path().to_path_buf(), enabled, BTreeMap::new(), move |m| {
            let _ = tx.send(m);
        });
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Message::Loaded);

        let plugins = host.plugins();
        let by = |f: &str| plugins.iter().find(|p| p.folder == f).unwrap().clone();
        assert_eq!(by("skip_intro").info.unwrap().name, "Skip intro");
        assert!(by("broken").error.is_some());
        assert!(!by("off").enabled && by("off").error.is_none(), "an off plugin's code never runs");

        let mut snap = Snapshot::default();
        "example_game".clone_into(&mut snap.game.id);
        let program = Run { program: "g.exe".into(), ..Run::default() };
        // Asked for is not allowed: the launch goes on unchanged, and the log says why.
        assert_eq!(host.before_run(program.clone(), snap.clone()).unwrap(), program);
        let Message::Done(outcome) = rx.recv_timeout(Duration::from_secs(5)).unwrap() else { panic!() };
        assert!(matches!(&outcome.effects[..], [Effect::Log(Level::Warn, _)]));
        host.set_granted("skip_intro".into(), ["launch:args".to_owned()].into());
        let run = host.before_run(program, snap.clone()).unwrap();
        assert_eq!(run.args, ["-skipintro"]);

        host.event(Event::Started { run, pid: 42 }, snap.clone());
        let Message::Done(outcome) = rx.recv_timeout(Duration::from_secs(5)).unwrap() else { panic!() };
        assert_eq!(outcome.effects, [Effect::Log(Level::Info, "g.exe 42".into())]);

        host.run_tool("skip_intro".into(), Box::new(Vec::new), snap.clone());
        let Message::Done(outcome) = rx.recv_timeout(Duration::from_secs(5)).unwrap() else { panic!() };
        assert_eq!(outcome.effects, [Effect::Notify("hello example_game".into())]);

        host.event(Event::Installed { name: "M".into(), files: Vec::new() }, snap);
        let Message::Done(outcome) = rx.recv_timeout(Duration::from_secs(5)).unwrap() else { panic!() };
        assert_eq!(outcome.effects, [Effect::Log(Level::Info, "installed M".into())]);
    }

    #[test]
    fn a_spinner_line_shows_during_the_call_and_ends_with_it() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "slow",
            r#"return { tool = { title = "Slow", run = function(ctx)
                ctx.log.info("before")
                ctx.log.info("reading", { spinner = true })
                ctx.log.info("after", { spinner = false })
                error("stopped")
            end } }"#,
        );
        let (tx, rx) = crossbeam_channel::unbounded();
        let host = Host::start(tmp.path().to_path_buf(), ["slow".to_owned()].into(), BTreeMap::new(), move |m| {
            let _ = tx.send(m);
        });
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(next(), Message::Loaded);
        host.run_tool("slow".into(), Box::new(Vec::new), Snapshot::default());
        let log = |text: &str| vec![Effect::Log(Level::Info, text.into())];
        let plugin = || "slow".to_owned();
        assert_eq!(next(), Message::Done(Outcome { plugin: plugin(), effects: log("before"), error: None }));
        assert_eq!(next(), Message::Busy { plugin: plugin(), line: Some((Level::Info, "reading".into())) });
        // A failing call ends its spinner too.
        assert_eq!(next(), Message::Busy { plugin: plugin(), line: None });
        let Message::Done(outcome) = next() else { panic!() };
        assert_eq!(outcome.effects, log("after"));
        assert!(outcome.error.is_some());
    }

    #[test]
    fn installers_go_by_priority_and_a_failing_one_is_skipped() {
        let tmp = tempfile::tempdir().unwrap();
        write(tmp.path(), "broken", "return { installer = { priority = 90, install = function() error('x') end } }");
        write(
            tmp.path(),
            "paks",
            r#"return { installer = {
                priority = 60,
                supported = function(tree) return #tree:glob("**/*.pak") > 0 end,
                install = function(tree)
                    for _, pak in ipairs(tree:glob("**/*.pak")) do pak:move_to("paks/" .. pak:name()) end
                    return tree
                end,
            } }"#,
        );
        write(tmp.path(), "cancel", "return { installer = { priority = 10, install = function() return nil end } }");
        let (tx, rx) = crossbeam_channel::unbounded();
        let enabled = ["broken", "paks", "cancel"].map(str::to_owned).into();
        let host = Host::start(tmp.path().to_path_buf(), enabled, BTreeMap::new(), move |m| {
            let _ = tx.send(m);
        });
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Message::Loaded);

        let plan = host.install(vec!["W/a.pak".into()], false, Snapshot::default());
        let moves = vec![("W/a.pak".to_owned(), "paks/a.pak".to_owned())];
        assert_eq!(plan, InstallPlan::Moves { plugin: "paks".into(), moves });
        let plan = host.install(vec!["a.esp".into()], false, Snapshot::default());
        assert_eq!(plan, InstallPlan::Cancel { plugin: "cancel".into() });
        assert_eq!(host.install(vec!["a.pak".into()], true, Snapshot::default()), InstallPlan::Builtin);
    }

    #[test]
    fn the_example_plugins_load() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins");
        let enabled: BTreeSet<String> = host::folders(&dir).into_iter().map(|(f, _)| f).collect();
        assert!(enabled.len() >= 3);
        let (tx, rx) = crossbeam_channel::unbounded();
        let host = Host::start(dir, enabled, BTreeMap::new(), move |m| {
            let _ = tx.send(m);
        });
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Message::Loaded);
        for plugin in host.plugins() {
            assert!(plugin.error.is_none() && plugin.info.is_some(), "{}: {:?}", plugin.folder, plugin.error);
        }
        host.run_tool("hello_tool".into(), Box::new(Vec::new), Snapshot::default());
        let Message::Done(outcome) = rx.recv_timeout(Duration::from_secs(5)).unwrap() else { panic!() };
        assert!(matches!(&outcome.effects[..], [Effect::Notify(t)] if t.starts_with("Hello! ")), "{outcome:?}");
        let run = host.before_run(Run::default(), Snapshot::default()).unwrap();
        assert!(run.args.is_empty(), "empty arguments change nothing");
    }

    #[test]
    fn a_tool_waits_on_its_dialogs() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "asks",
            r#"return { tool = { title = "Ask", run = function(ctx)
                local a = ctx.ui.ask { title = "T", fields = { { id = "n", kind = "number", default = 1 } } }
                local i, choice = ctx.ui.choose { choices = { "x", "y" } }
                local yes = ctx.ui.confirm("sure?")
                ctx.ui.notify(("%s %s %s %s"):format(a.n, i, choice, tostring(yes)))
            end } }"#,
        );
        let (tx, rx) = crossbeam_channel::unbounded();
        let host = Host::start(tmp.path().to_path_buf(), ["asks".to_owned()].into(), BTreeMap::new(), move |m| {
            let _ = tx.send(m);
        });
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Message::Loaded);
        host.run_tool("asks".into(), Box::new(Vec::new), Snapshot::default());
        let next = || match rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            Message::Ask(ask) => ask,
            other => panic!("{other:?}"),
        };
        let ask = next();
        assert!(matches!(&ask.kind, AskKind::Fields(f) if f[0].id == "n") && ask.title == "T");
        ask.answer(Some(Answer::Values(Values::from([("n".into(), Value::Number(7.0))]))));
        next().answer(Some(Answer::Choice(1)));
        drop(next()); // a dialog closed without an answer is a cancel
        let Message::Done(outcome) = rx.recv_timeout(Duration::from_secs(5)).unwrap() else { panic!() };
        assert_eq!(outcome.effects, [Effect::Notify("7.0 2 y false".into())]);
    }

    #[test]
    fn mod_edit_requires_a_grant_and_the_current_menu_call() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "edit",
            r#"local previous
            return {
                permissions = { read = { moon.path.TARGET_MOD }, write = { moon.path.TARGET_MOD } },
                games = { "example_game" },
                mod_action = { run = function(ctx, target)
                    if not target.files then
                        assert(not ctx.unsafe or ctx.unsafe.mod_files)
                        return
                    end
                    if not ctx.unsafe or not ctx.unsafe.mod_files then
                        ctx.log.info(target.files[1])
                        return
                    end
                    if previous then assert(not pcall(previous, {}, "stale")) end
                    previous = ctx.unsafe.mod_files.edit
                    previous({{from = target.files[1], to = "renamed.txt"}}, target.name)
                end },
                tool = { run = function(ctx)
                    assert(not (ctx.unsafe and ctx.unsafe.mod_files))
                    assert(not pcall(previous, {{from = "other.txt"}}, "stale"))
                    ctx.log.info("scoped")
                end },
            }
        "#,
        );
        write(tmp.path(), "spoof", r#"return { id = "edit", permissions = { write = { moon.path.TARGET_MOD } } }"#);
        let (tx, rx) = crossbeam_channel::unbounded();
        let host =
            Host::start(tmp.path().to_path_buf(), ["edit".into(), "spoof".into()].into(), BTreeMap::new(), move |m| {
                let _ = tx.send(m);
            });
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(next(), Message::Loaded);
        assert!(host.plugins().iter().any(|p| p.folder == "spoof" && p.error.is_some()));
        let mut snap = Snapshot::default();
        snap.game.id = "example_game".into();
        let invoke = |token| {
            assert!(host.run_mod_action(
                "edit".into(),
                token,
                ModTarget { name: "Example Mod".into(), files: vec!["source.txt".into()] },
                snap.clone()
            ));
        };
        invoke(1);
        assert_eq!(next(), Message::ModAction { token: 1, result: Ok(None) });
        host.set_granted("edit".into(), [READ_TARGET_MOD.into()].into());
        invoke(5);
        let Message::Done(outcome) = next() else { panic!() };
        assert_eq!(outcome.effects, [Effect::Log(Level::Info, "source.txt".into())]);
        assert_eq!(next(), Message::ModAction { token: 5, result: Ok(None) });
        host.set_granted("edit".into(), [WRITE_TARGET_MOD.into()].into());
        invoke(6);
        assert_eq!(next(), Message::ModAction { token: 6, result: Ok(None) });
        host.set_granted("edit".into(), [READ_TARGET_MOD.into(), WRITE_TARGET_MOD.into()].into());
        for token in 2..=3 {
            invoke(token);
            let Message::ModAction { token: got, result: Ok(Some(edit)) } = next() else { panic!() };
            assert_eq!(got, token);
            assert_eq!(edit.files[0].from, "source.txt");
            assert_eq!(edit.success, "Example Mod");
        }
        host.run_tool("edit".into(), Box::new(Vec::new), snap.clone());
        let Message::Done(outcome) = next() else { panic!() };
        assert_eq!(outcome.effects, [Effect::Log(Level::Info, "scoped".into())]);
        host.set_granted("edit".into(), BTreeSet::new());
        invoke(4);
        assert_eq!(next(), Message::ModAction { token: 4, result: Ok(None) });
    }

    #[test]
    fn an_event_edits_the_installed_mod_and_a_tool_any_mod_when_allowed() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "edit",
            r#"local MODS <const> = { moon.path.INSTALLED_MOD, moon.path.ALL_MODS }
            local kept
            local function run(ctx)
                -- One kept from an earlier call reaches nothing.
                local ok, files = pcall(kept or error, "*")
                assert(not ok or files == nil)
                kept = ctx.mods.find_files
                local plan = {}
                for _, file in ipairs(ctx.mods.find_files("*.ini") or {}) do
                    plan[#plan + 1] = { mod = file.mod, from = file.path, to = "sub/" .. file.path }
                end
                if #plan > 0 and ctx.unsafe then
                    assert(not pcall(ctx.unsafe.mod_files.edit, {{ mod = "Other", from = "a" }}, ""))
                    ctx.unsafe.mod_files.edit(plan, "done")
                else
                    ctx.log.info(#plan .. " found")
                end
            end
            return {
                permissions = { read = MODS, write = MODS },
                on = { installed = run, mod_toggled = run },
                tool = { run = run },
            }"#,
        );
        let (tx, rx) = crossbeam_channel::unbounded();
        let host = Host::start(tmp.path().to_path_buf(), ["edit".into()].into(), BTreeMap::new(), move |m| {
            let _ = tx.send(m);
        });
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let logged = |text: &str| {
            let Message::Done(outcome) = next() else { panic!() };
            assert_eq!(outcome.effects, [Effect::Log(Level::Info, text.into())], "{:?}", outcome.error);
        };
        assert_eq!(next(), Message::Loaded);
        let mut snap = Snapshot::default();
        snap.instance.dir = "here".into();
        let target = |name: &str| ModTarget { name: name.into(), files: vec!["a.ini".into(), "x/b.ini".into()] };
        let installed = || Event::Installed { name: "A".into(), files: target("A").files };
        let tool = || host.run_tool("edit".into(), Box::new(move || vec![target("A"), target("B")]), snap.clone());
        let batch = |names: &[&str]| {
            let edit = || vec![FileEdit { from: "a.ini".into(), to: "sub/a.ini".into(), replace: Vec::new() }];
            EditBatch { mods: names.iter().map(|n| ((*n).into(), edit())).collect(), success: "done".into() }
        };
        let edits = |reach, names: &[&str]| Message::ModEdits {
            plugin: "edit".into(),
            instance: "here".into(),
            reach,
            batch: batch(names),
        };

        host.event(installed(), snap.clone());
        logged("0 found");
        // Each reach is allowed on its own.
        host.set_granted("edit".into(), [Reach::Installed.read(), Reach::Installed.write()].into());
        host.event(installed(), snap.clone());
        assert_eq!(next(), edits(Reach::Installed, &["A"]));
        tool();
        logged("0 found");
        host.set_granted("edit".into(), [Reach::All.read()].into());
        tool();
        logged("2 found");
        host.set_granted("edit".into(), [Reach::All.read(), Reach::All.write()].into());
        tool();
        assert_eq!(next(), edits(Reach::All, &["A", "B"]));
        // Other events reach no mod.
        host.event(Event::ModToggled { names: Vec::new(), enabled: true }, snap.clone());
        logged("0 found");
    }

    #[test]
    fn the_example_plugins_pass_their_tests() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins");
        let summary = testing::run_all(&dir);
        assert!(summary.failed == 0 && summary.passed > 0, "{}", summary.report);
    }

    #[test]
    fn a_plugin_without_cases_fails_the_batch() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "with_tests", "return {}");
        write(dir.path(), "without_tests", "return {}");
        let tests = dir.path().join("with_tests/tests");
        std::fs::create_dir(&tests).unwrap();
        std::fs::write(tests.join("test.lua"), "require('moon.test').case('passes', function() end)").unwrap();

        let summary = testing::run_all(dir.path());
        assert_eq!((summary.passed, summary.failed), (1, 1), "{}", summary.report);
        assert!(summary.report.contains("FAILED  without_tests: no test cases"), "{}", summary.report);
    }
}
