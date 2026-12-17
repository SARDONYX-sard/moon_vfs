//! MO2's INI Editor tool: the game INIs the open profile uses (its own, or the documents
//! folder's), edited as text.
//!
//! The games write INIs in the system code page; a file that is not UTF-8 is edited as one
//! character per byte and written back the same way, so no byte changes unless edited.
//!
//! The text area is `egui_code_editor`'s: INI highlighting, line numbers, find; `Ctrl+S` saves.

mod language;
pub(crate) use language::Ini;

use std::path::PathBuf;

use crate::plugin_api::{PanelCtx, Request, Tool};
use egui::{RichText, Ui};
use egui_code_editor::{CodeEditor, CodeEditorState, EditorCommand, Keymap};
use egui_glass::{Button, Palette};
use moon_i18n::{k, t};

#[derive(Debug, Default)]
pub(super) struct IniEditor {
    files: Vec<PathBuf>,
    selected: usize,
    text: String,
    /// The file was UTF-8; otherwise one char per byte.
    utf8: bool,
    /// The text differs from the file.
    dirty: bool,
    error: Option<String>,
    /// The editor's cursor, undo and search; one per open file.
    state: CodeEditorState,
}

impl IniEditor {
    fn load(&mut self) {
        self.dirty = false;
        self.state = CodeEditorState::default();
        self.error = None;
        let Some(path) = self.files.get(self.selected) else {
            self.text.clear();
            return;
        };
        match std::fs::read(path) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(text) => (self.text, self.utf8) = (text, true),
                Err(e) => (self.text, self.utf8) = (e.into_bytes().iter().map(|&b| char::from(b)).collect(), false),
            },
            Err(e) => self.error = Some(format!("{}: {e}", path.display())),
        }
    }

    fn bytes(&self) -> Vec<u8> {
        if self.utf8 {
            self.text.clone().into_bytes()
        } else {
            // A char the code page cannot hold (typed in) becomes `?`, as the game would read it.
            self.text.chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).collect()
        }
    }
}

impl Tool for IniEditor {
    fn id(&self) -> &'static str {
        "ini_editor"
    }

    fn title(&self) -> &str {
        "INI Editor"
    }

    fn applies(&self, session: &moon_core::Session) -> bool {
        !session.instance.game.documents_dir.is_empty()
    }

    fn open(&mut self, session: &moon_core::Session) {
        self.files = session.game_inis();
        self.selected = 0;
        self.load();
    }

    fn ui(&mut self, ui: &mut Ui, ctx: &mut PanelCtx<'_>) {
        let p = Palette::get(ui.ctx());
        if self.files.is_empty() {
            ui.label(RichText::new(t(k::ini_editor::NO_GAME_INIS_FOR_THIS_PROFILE_YET_THE_GAME_WRITE)).color(p.text3));
            return;
        }
        ui.horizontal(|ui| {
            let name = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let mut picked = self.selected;
            egui::ComboBox::from_id_salt("ini_file").selected_text(name(&self.files[self.selected])).show_ui(
                ui,
                egui_glass::frost::menu_contents(|ui| {
                    for (i, file) in self.files.iter().enumerate() {
                        ui.selectable_value(&mut picked, i, name(file));
                    }
                }),
            );
            // Switching files drops unsaved edits, as MO2's editor asks first; here the Save
            // button stays highlighted while there are edits.
            if picked != self.selected {
                self.selected = picked;
                self.load();
            }
            let save =
                Button::new(if self.dirty { t(k::ini_editor::SAVE_DIRTY) } else { t(k::common::SAVE) }).primary();
            if ui.add_enabled(self.dirty, save).clicked() {
                self.save(ctx);
            }
            if ui.add(Button::new(t(k::ini_editor::RELOAD)).ghost()).clicked() {
                self.load();
            }
            // Kept in the settings: the same keys in every editor and every session.
            let mut vim = ctx.editor_vim;
            egui::ComboBox::from_id_salt("ini_keymap")
                .selected_text(if vim { "Vim" } else { "Normal" })
                .width(80.0)
                .show_ui(
                    ui,
                    egui_glass::frost::menu_contents(|ui| {
                        ui.selectable_value(&mut vim, false, "Normal");
                        ui.selectable_value(&mut vim, true, "Vim");
                    }),
                )
                .response
                .on_hover_text(t(k::ini_editor::KEYMAP));
            if vim != ctx.editor_vim {
                ctx.requests.push(Request::EditorVim(vim));
            }
            let path = self.files[self.selected].display().to_string();
            ui.add(egui::Label::new(RichText::new(&path).small().color(p.text3)).truncate()).on_hover_text(path);
        });
        if let Some(error) = &self.error {
            ui.colored_label(p.danger, error);
        }
        let keymap = if ctx.editor_vim { Keymap::Vim } else { Keymap::Normal };
        // Measure the status line first instead of guessing its height.
        let output = ui
            .with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                if ctx.editor_vim {
                    egui_code_editor::status_line(ui, &self.state, keymap, &self.text);
                }

                let rect = ui.available_rect_before_wrap().intersect(ui.clip_rect());
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)),
                    |ui| {
                        ui.set_clip_rect(rect);
                        egui::ScrollArea::both()
                            .id_salt("ini_editor_scroll")
                            .auto_shrink(false)
                            .max_height(rect.height())
                            .max_width(rect.width())
                            .show(ui, |ui| {
                                CodeEditor::new("ini_editor", &mut self.text)
                                    .language(&Ini)
                                    .keymap(keymap)
                                    .minimap(true)
                                    .show(ui, &mut self.state)
                            })
                            .inner
                    },
                )
                .inner
            })
            .inner;

        self.dirty |= output.changed;
        // The plain keymap leaves Ctrl+S to the host; Vim's `:w` comes as a command.
        let ctrl_s = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::S);
        let shortcut = output.response.has_focus() && ui.input_mut(|i| i.consume_shortcut(&ctrl_s));
        let save = (shortcut || output.command == Some(EditorCommand::Save)) && self.dirty;
        if save {
            self.save(ctx);
        }
    }
}

impl IniEditor {
    fn save(&mut self, ctx: &mut PanelCtx<'_>) {
        ctx.requests.push(Request::WriteFile(self.files[self.selected].clone(), self.bytes()));
        self.dirty = false;
    }
}
