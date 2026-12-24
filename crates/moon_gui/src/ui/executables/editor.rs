//! The Executables tab: MO2's "Modify Executables" dialog. A list of programs on the left
//! (add, remove, reorder), the selected program's settings on the right.

use std::path::{Path, PathBuf};

use crate::ui::Switch;
use egui::{ComboBox, RichText, ScrollArea, Ui};
use egui_glass::{Button, Palette, widgets};
use moon_core::game::ForceLoad;
use moon_core::instance::{
    Executable, ForcedLibraries,
    config::{GAME_DIR, ToolbarSide},
};
use moon_i18n::{k, t, tf};

use crate::ui::{
    exe_icons::{self, ExeIcons},
    icons::{self, Icon},
    settings_window::{BACKENDS, backend_hint, backend_label},
};

/// A program being edited.
#[derive(Debug, Default)]
pub(super) struct Program {
    pub(super) exe: Executable,
    /// The title it is stored under; `None` for one added in this window.
    pub(super) stored_title: Option<String>,
    /// The libraries forced into it in the active profile, the game's own included.
    pub(super) libraries: ForcedLibraries,
}

impl Program {
    /// A program not stored yet: it starts with the game's libraries.
    pub(super) fn new(exe: Executable, defaults: &[ForceLoad]) -> Self {
        Self { exe, stored_title: None, libraries: ForcedLibraries::default().merged(defaults) }
    }
}

/// What the tab needs from the open instance.
pub(super) struct Env<'a> {
    pub(super) ctx: &'a egui::Context,
    pub(super) icons: &'a mut ExeIcons,
    /// The real file of a program's path template (a mod's, when only a run shows it).
    pub(super) program_file: &'a dyn Fn(&str) -> PathBuf,
    pub(super) game_dir: &'a Path,
    /// Mod names, for "create files in mod".
    pub(super) mods: &'a [String],
    /// The libraries the game definition loads, into every program.
    pub(super) defaults: &'a [ForceLoad],
}

/// Height kept below the program list for its buttons.
const LIST_BUTTONS_H: f32 = 36.0;

struct ProgramDrag(usize);

fn move_program(exes: &mut [Program], from: usize, gap: usize) -> usize {
    // The insertion gap is measured before removing the source row.
    if gap > from {
        exes[from..gap].rotate_left(1);
        gap.saturating_sub(1)
    } else {
        exes[gap..=from].rotate_right(1);
        gap
    }
}

pub(super) fn ui(ui: &mut Ui, exes: &mut Vec<Program>, selected: &mut usize, env: &mut Env<'_>) {
    let p = Palette::get(ui.ctx());
    // Each side scrolls within the given height: a program with many options must not push the
    // window's Save button out of it.
    let height = ui.available_height();
    ui.horizontal_top(|ui| {
        // --- list --------------------------------------------------------------------------
        ui.vertical(|ui| {
            ui.set_width(200.0);
            let list = (height - LIST_BUTTONS_H).max(60.0);
            ScrollArea::vertical().id_salt("exe_list").max_height(list).auto_shrink([false, true]).show(ui, |ui| {
                let mut rows = Vec::with_capacity(exes.len());
                for (i, Program { exe, .. }) in exes.iter().enumerate() {
                    let icon = env.icons.get(env.ctx, &(env.program_file)(&exe.binary));
                    let image = exe_icons::image(icon.as_ref(), 16.0).unwrap_or_else(|| Icon::Program.image());
                    let title = if exe.hidden { RichText::new(&exe.title).color(p.text3) } else { (&exe.title).into() };
                    let image = image.fit_to_exact_size(egui::vec2(16.0, 16.0));
                    let button = egui::Button::selectable(*selected == i, (image, title, egui::Atom::grow()))
                        .min_size(egui::vec2(ui.available_width(), 28.0))
                        .truncate()
                        .sense(egui::Sense::click_and_drag());
                    let row = ui.add(button);
                    if row.clicked() {
                        *selected = i;
                    }
                    row.dnd_set_drag_payload(ProgramDrag(i));
                    rows.push(row.rect);
                }
                crate::ui::drag_scroll::for_payload::<ProgramDrag>(ui);
                if let Some(source) = egui::DragAndDrop::payload::<ProgramDrag>(ui.ctx())
                    && source.0 < rows.len()
                    && let Some(pos) = ui.ctx().pointer_interact_pos()
                    && ui.ui_contains_pointer()
                {
                    let gap = rows.partition_point(|r| r.center().y < pos.y);
                    let y = rows.get(gap).map_or_else(|| rows[gap.saturating_sub(1)].bottom(), |r| r.top());
                    ui.painter().hline(ui.min_rect().x_range(), y, egui::Stroke::new(2.0, p.accent));
                    if ui.input(|i| i.pointer.primary_released()) {
                        *selected = move_program(exes, source.0, gap);
                        egui::DragAndDrop::clear_payload(ui.ctx());
                    }
                }
            });
            ui.horizontal(|ui| {
                if ui
                    .add(Button::new(t(k::executables::ADD)).small())
                    .on_hover_text(t(k::executables::ADD_A_PROGRAM_FILE))
                    .clicked()
                    && let Some(file) = rfd::FileDialog::new().set_directory(env.game_dir).pick_file()
                {
                    let title = file.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
                    let binary = template(&file, env.game_dir);
                    exes.push(Program::new(Executable { title, binary, ..Executable::default() }, env.defaults));
                    *selected = exes.len().saturating_sub(1);
                }
                let has = *selected < exes.len();
                if ui.add_enabled(has, Button::new(t(k::executables::REMOVE)).small().ghost()).clicked() {
                    exes.remove(*selected);
                    *selected = selected.saturating_sub(1);
                }
                if ui.add_enabled(has && *selected > 0, icons::small(Icon::Up)).clicked() {
                    exes.swap(*selected, selected.saturating_sub(1));
                    *selected = selected.saturating_sub(1);
                }
                if ui.add_enabled(selected.saturating_add(1) < exes.len(), icons::small(Icon::Down)).clicked() {
                    exes.swap(*selected, selected.saturating_add(1));
                    *selected = selected.saturating_add(1);
                }
            });
        });
        ui.separator();

        // --- details -----------------------------------------------------------------------
        // In a column of its own: a scroll area lays out like its parent, here in a row.
        ui.vertical(|ui| {
            ScrollArea::vertical().id_salt("exe_details").max_height(height).auto_shrink(false).show(ui, |ui| {
                let Some(program) = exes.get_mut(*selected) else {
                    ui.label(RichText::new(t(k::executables::NO_PROGRAM_ADD_ONE_WITH_ADD)).color(p.text3));
                    return;
                };
                let exe = &mut program.exe;
                // Field widths are minimums, not desired widths: a grid's middle column keeps the
                // width of its first (narrow) sizing pass, and a desired width never grows it.
                egui::Grid::new("exe_fields").num_columns(3).spacing([8.0, 4.0]).show(ui, |ui| {
                    ui.label(t(k::executables::TITLE));
                    ui.add(egui::TextEdit::singleline(&mut exe.title).min_size(egui::vec2(300.0, 0.0)));
                    ui.end_row();
                    path_row(ui, t(k::executables::BINARY), &mut exe.binary, env, false);
                    path_row(ui, t(k::executables::START_IN), &mut exe.working_dir, env, true);
                    ui.label(t(k::executables::ARGUMENTS));
                    ui.add(egui::TextEdit::singleline(&mut exe.arguments).min_size(egui::vec2(300.0, 0.0)));
                    ui.end_row();
                    ui.label(t(k::settings::BACKEND));
                    let global = t(k::settings::BACKEND_GLOBAL);
                    ComboBox::from_id_salt("exe_backend")
                        .width(220.0)
                        .selected_text(exe.backend.map_or(global, backend_label))
                        .show_ui(
                            ui,
                            egui_glass::frost::menu_contents(|ui| {
                                ui.selectable_value(&mut exe.backend, None, global);
                                for &b in BACKENDS {
                                    ui.selectable_value(&mut exe.backend, Some(b), backend_label(b))
                                        .on_hover_text(backend_hint(b));
                                }
                            }),
                        );
                    ui.end_row();
                    ui.label(t(k::executables::STEAM_APP_ID));
                    ui.add(
                        egui::TextEdit::singleline(&mut exe.steam_app_id)
                            .hint_text(t(k::executables::GAME_DEFAULT))
                            .min_size(egui::vec2(120.0, 0.0)),
                    );
                    ui.end_row();
                });
                let resolved = (env.program_file)(&exe.binary);
                // Game-relative executables may only exist after deployment.
                if !exe.binary.is_empty() && !exe.binary.starts_with(GAME_DIR) && !resolved.is_file() {
                    ui.colored_label(
                        p.warn,
                        tf(k::executables::NOT_FOUND, &[("path", &resolved.display().to_string())]),
                    );
                }

                widgets::section_label(ui, t(k::common::OPTIONS));
                // Switched on before a mod is picked: remembered here, or the switch would read
                // the still empty mod name and turn itself off again the next frame.
                let pending = ui.scope_id().with(("output_mod_on", *selected));
                let mut to_mod = !exe.output_mod.is_empty() || ui.data(|d| d.get_temp(pending).unwrap_or(false));
                ui.horizontal(|ui| {
                    if ui
                        .add(Switch::new(&mut to_mod, t(k::executables::CREATE_FILES_IN_MOD_INSTEAD_OF_OVERWRITE)))
                        .changed()
                    {
                        ui.data_mut(|d| d.insert_temp(pending, to_mod));
                        if !to_mod {
                            exe.output_mod.clear();
                        }
                    }
                    if to_mod {
                        let shown = if exe.output_mod.is_empty() {
                            t(k::executables::CHOOSE_A_MOD)
                        } else {
                            exe.output_mod.as_str()
                        };
                        ComboBox::from_id_salt("output_mod").selected_text(shown).width(180.0).show_ui(
                            ui,
                            egui_glass::frost::menu_contents(|ui| {
                                for name in env.mods {
                                    if ui.selectable_label(exe.output_mod == *name, name.as_str()).clicked() {
                                        exe.output_mod.clone_from(name);
                                    }
                                }
                            }),
                        );
                    }
                });
                cpu_options(ui, exe);
                ui.horizontal(|ui| {
                    ui.add(Switch::new(&mut exe.toolbar, t(k::executables::SHOW_IN_THE_TOOL_BAR)));
                    if exe.toolbar {
                        ui.selectable_value(&mut exe.toolbar_side, ToolbarSide::Left, t(k::executables::TOOLBAR_LEFT));
                        ui.selectable_value(
                            &mut exe.toolbar_side,
                            ToolbarSide::Right,
                            t(k::executables::TOOLBAR_RIGHT),
                        );
                    }
                });
                ui.add(Switch::new(&mut exe.minimize_while_running, t(k::executables::MINIMIZE_WHILE_RUNNING)));
                ui.add(Switch::new(&mut exe.hidden, t(k::executables::HIDE_FROM_THE_RUN_LIST)));
                super::libraries::ui(ui, program, env);
            });
        });
    });
}

/// A path template field with a Browse button (file or folder).
fn path_row(ui: &mut Ui, label: &str, value: &mut String, env: &Env<'_>, folder: bool) {
    let hover = if folder { t(k::executables::START_IN_HINT) } else { t(k::executables::BINARY_HINT) };
    ui.label(label).on_hover_text(hover);
    let hint = if folder { t(k::executables::PROGRAMS_FOLDER) } else { "%GAME_DIR%/game.exe" };
    ui.add(egui::TextEdit::singleline(value).hint_text(hint).min_size(egui::vec2(300.0, 0.0))).on_hover_text(hover);
    if ui.add(Button::new(t(k::common::BROWSE)).small()).clicked() {
        let dialog = rfd::FileDialog::new().set_directory(env.game_dir);
        let picked = if folder { dialog.pick_folder() } else { dialog.pick_file() };
        if let Some(path) = picked {
            *value = template(&path, env.game_dir);
        }
    }
    ui.end_row();
}

/// `path` relative to the game as `%GAME_DIR%/...`, so moving the game keeps it working.
pub(super) fn template(path: &Path, game_dir: &Path) -> String {
    match path.strip_prefix(game_dir) {
        Ok(rest) => format!("{GAME_DIR}/{}", rest.to_string_lossy().replace('\\', "/")),
        Err(_) => path.display().to_string(),
    }
}

/// Logical CPUs offered: what the machine has, at most the 64 one affinity mask holds.
fn cpu_count() -> u32 {
    std::thread::available_parallelism().map_or(1, |n| n.get().min(64) as u32)
}

/// Priority and CPU affinity, applied when the program starts.
fn cpu_options(ui: &mut Ui, exe: &mut Executable) {
    use moon_core::instance::ProcessPriority as P;
    let name = |p: Option<P>| match p {
        None => t(k::executables::PRIORITY_DEFAULT),
        Some(P::Idle) => t(k::executables::PRIORITY_IDLE),
        Some(P::BelowNormal) => t(k::executables::PRIORITY_BELOW_NORMAL),
        Some(P::Normal) => t(k::executables::PRIORITY_NORMAL),
        Some(P::AboveNormal) => t(k::executables::PRIORITY_ABOVE_NORMAL),
        Some(P::High) => t(k::executables::PRIORITY_HIGH),
    };
    ui.horizontal(|ui| {
        ui.label(t(k::executables::PRIORITY));
        ComboBox::from_id_salt("priority").selected_text(name(exe.priority)).width(140.0).show_ui(
            ui,
            egui_glass::frost::menu_contents(|ui| {
                for p in std::iter::once(None).chain(P::ALL.map(Some)) {
                    ui.selectable_value(&mut exe.priority, p, name(p));
                }
            }),
        );
    });
    let cpus = cpu_count();
    let all = if cpus >= 64 { u64::MAX } else { !(u64::MAX << cpus) };
    let mut limit = exe.cpu_affinity.is_some();
    let switch = Switch::new(&mut limit, t(k::executables::LIMIT_CPUS));
    if ui.add(switch).on_hover_text(t(k::executables::LIMIT_CPUS_HINT)).changed() {
        exe.cpu_affinity = limit.then_some(all);
    }
    let Some(mask) = &mut exe.cpu_affinity else { return };
    ui.horizontal_wrapped(|ui| {
        for cpu in 0..cpus {
            let bit = 1u64 << cpu;
            let mut on = *mask & bit != 0;
            // The last CPU stays: a process with none cannot run.
            let last = *mask & all == bit;
            if ui.add_enabled(!last, egui::Checkbox::new(&mut on, cpu.to_string())).changed() {
                *mask = if on { *mask | bit } else { *mask & !bit };
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(title: &str) -> Program {
        Program { exe: Executable { title: title.into(), ..Default::default() }, ..Default::default() }
    }

    #[test]
    fn dragging_near_the_bottom_reaches_rows_beyond_the_viewport() {
        use egui::{Event, RawInput, pos2};
        let ctx = egui::Context::default();
        let mut programs: Vec<_> = (0..30).map(|i| program(&i.to_string())).collect();
        let mut selected = 1;
        let mut env = Env {
            ctx: &ctx,
            icons: &mut ExeIcons::default(),
            program_file: &|_| PathBuf::new(),
            game_dir: Path::new(""),
            mods: &[],
            defaults: &[],
        };
        let mut frame = |events| {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(690.0, 336.0));
            ctx.run_ui(RawInput { screen_rect: Some(screen), events, ..Default::default() }, |root| {
                ui(root, &mut programs, &mut selected, &mut env);
            })
            .drop_without_applying_deltas();
        };
        let start = pos2(80.0, 14.0);
        let end = pos2(80.0, 294.0);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::default(),
        };
        frame(vec![Event::PointerMoved(start)]);
        frame(vec![button(start, true)]);
        for _ in 0..30 {
            frame(vec![Event::PointerMoved(end)]);
        }
        frame(vec![button(end, false)]);
        assert!(selected > 10, "dropped at {selected}");
        assert_eq!(programs[selected].exe.title, "0");
    }

    #[test]
    fn moving_a_program_tracks_its_new_index_and_preserves_other_rows() {
        let mut programs = ["a", "b", "c", "d"].map(program);
        assert_eq!(move_program(&mut programs, 1, 4), 3);
        assert_eq!(programs.each_ref().map(|e| e.exe.title.as_str()), ["a", "c", "d", "b"]);
        assert_eq!(move_program(&mut programs, 3, 0), 0);
        assert_eq!(move_program(&mut programs, 1, 2), 1);
        assert_eq!(move_program(&mut programs, 1, 1), 1);
        assert_eq!(programs.each_ref().map(|e| e.exe.title.as_str()), ["b", "a", "c", "d"]);
    }

    #[test]
    fn programs_in_the_game_folder_become_templates() {
        let game = Path::new("/games/skyrim");
        assert_eq!(template(Path::new("/games/skyrim/skse64_loader.exe"), game), "%GAME_DIR%/skse64_loader.exe");
        assert_eq!(template(Path::new("/tools/xedit.exe"), game), Path::new("/tools/xedit.exe").display().to_string());
    }

    #[test]
    fn library_rows_fit_the_window_and_stay_bounded() {
        use moon_core::instance::LibraryRule;
        let ctx = egui::Context::default();
        let defaults = [ForceLoad { process: "Game.exe".into(), libraries: vec!["long/".repeat(60) + "a.dll"] }];
        let height = |custom: usize| {
            let mut one = Program::new(Executable { title: "Game".into(), ..Default::default() }, &defaults);
            for i in 0..custom {
                let library = format!("{i}.dll");
                one.libraries.rules.push(LibraryRule { process: "Game.exe".into(), library, enabled: true });
            }
            let mut programs = vec![one];
            let mut env = Env {
                ctx: &ctx,
                icons: &mut ExeIcons::default(),
                program_file: &|_| PathBuf::new(),
                game_dir: Path::new(""),
                mods: &[],
                defaults: &defaults,
            };
            let mut used = egui::Rect::NOTHING;
            for _ in 0..3 {
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(690.0, 200.0));
                let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                ctx.run_ui(input, |root| {
                    used = root.scope(|root| ui(root, &mut programs, &mut 0, &mut env)).response.rect;
                })
                .drop_without_applying_deltas();
            }
            assert!(used.width() <= 691.0, "{custom} rows: {} wide", used.width());
            assert!(used.height() <= 201.0, "{custom} rows: {} high, over the buttons below", used.height());
            used.height()
        };
        let (few, many) = (height(4), height(40));
        assert!((many - few).abs() < 30.0, "the rows scroll: {few} -> {many}");
    }
}
