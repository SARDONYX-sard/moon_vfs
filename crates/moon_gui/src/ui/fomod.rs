//! The FOMOD installer wizard: MO2's layout, a page of option groups on the left and the
//! option under the mouse (description and picture) on the right; Back, Next or Install.

use std::borrow::Cow;

use egui::{Align, Color32, Frame, Layout, RichText, ScrollArea, Ui};
use egui_glass::{Button, Palette, widgets};
use moon_fomod::{ChoiceType, GroupKind, Wizard};
use moon_i18n::{k, t, tf};

use crate::{
    app::{
        App,
        translate::{Translation, Translator, target_of},
    },
    jobs::FomodReady,
};

/// The wizard of an archive being installed.
pub(crate) struct FomodWindow {
    ready: FomodReady,
    wizard: Wizard,
    /// The option whose description shows: (group, option) on the current page.
    focus: Option<(usize, usize)>,
    translator: Translator,
    /// The language to translate into.
    target: String,
    /// Shows the translation instead of the original. Nothing is sent anywhere without it.
    translated: bool,
}

/// What the buttons asked for this frame.
enum Step {
    Stay,
    Install,
    Cancel,
}

impl App {
    /// Open the wizard for an extracted archive.
    pub(crate) fn fomod_opened(&mut self, ready: FomodReady) {
        let Some(fomod) = &ready.extracted.fomod else { return };
        let plugins = self
            .session
            .as_ref()
            .map_or_else(Vec::new, |s| s.plugins().plugins().iter().map(|p| (p.name.clone(), p.enabled)).collect());
        let wizard = Wizard::new(fomod.config.clone(), plugins);

        self.info(tf(k::fomod::CHOOSE_OPTIONS_OF, &[("name", &ready.guess.name)]));
        self.fomod = Some(Box::new(FomodWindow {
            ready,
            wizard,
            focus: None,
            translator: self.translator.clone(),
            target: target_of(&self.ui_lang()),
            translated: self.settings.auto_translate,
        }));
    }

    pub(super) fn fomod_window(&mut self) {
        let Some(window) = &mut self.fomod else { return };
        let fomod = window.ready.extracted.fomod.as_ref();
        let name = fomod.map(|f| f.config.name.as_str()).filter(|n| !n.is_empty());
        let title = format!("Install {}", name.unwrap_or(&window.ready.guess.name));
        let mut open = true;
        let step = egui_glass::GlassWindow::new("fomod", title)
            .size(900.0, 0.0)
            .tall()
            .overlay()
            .show(&self.ctx, &mut open, |ui| window.ui(ui))
            .unwrap_or(Step::Stay);

        match (step, open) {
            (Step::Install, _) => {
                let Some(window) = self.fomod.take() else { return };
                let plan = window.wizard.plan();
                self.jobs.place_fomod(window.ready, plan);
            }
            (Step::Cancel, _) | (Step::Stay, false) => {
                // The extracted copy can be gigabytes: delete it off the UI thread.
                if let Some(window) = self.fomod.take() {
                    std::thread::spawn(move || drop(window));
                }
            }
            (Step::Stay, true) => {}
        }
    }
}

impl FomodWindow {
    /// Asks for the labels of the current page.
    fn request_labels(&self, ctx: &egui::Context) {
        let Some(step) = self.wizard.page().filter(|_| self.translated) else { return };
        let step = &self.wizard.config().steps[step];
        let groups = step.groups.iter().flat_map(|group| {
            std::iter::once(group.name.as_str()).chain(group.choices.iter().map(|choice| choice.name.as_str()))
        });
        self.translator.request_labels(std::iter::once(step.name.as_str()).chain(groups), &self.target, ctx);
    }

    /// A label of the page as it is shown: the original until its translation is there.
    fn label<'a>(&self, text: &'a str) -> Cow<'a, str> {
        match self.translated.then(|| self.translator.get(text, &self.target)).flatten() {
            Some(Translation::Done(translated)) => Cow::Owned(translated),
            _ => Cow::Borrowed(text),
        }
    }

    fn ui(&mut self, ui: &mut Ui) -> Step {
        let p = Palette::get(ui.ctx());
        ui.spacing_mut().item_spacing = egui::vec2(10.0, 8.0);
        self.request_labels(ui.ctx());
        self.header(ui, &p);
        ui.add_space(8.0);

        if !self.wizard.requirements_met() {
            ui.label(RichText::new(t(k::fomod::THIS_INSTALLER_S_REQUIREMENTS_ARE_NOT_MET_IT_MAY)).color(p.warn));
        }

        // Anchor the footer to the visible body, not the parent's expandable layout.
        let rect = ui.available_rect_before_wrap().intersect(ui.clip_rect());
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect).layout(Layout::bottom_up(Align::Min)), |ui| {
            ui.set_clip_rect(rect);
            ui.add_space(ui.spacing().item_spacing.y);
            let step = self.buttons(ui);
            ui.separator();

            let page = ui.available_rect_before_wrap().intersect(rect);
            if page.is_positive() {
                self.page_columns(ui, page, &p);
            }

            step
        })
        .inner
    }

    fn page_columns(&mut self, ui: &mut Ui, rect: egui::Rect, p: &Palette) {
        let gap = ui.spacing().item_spacing.x;
        let width = ((rect.width() - gap) * 0.5).max(0.0);
        let left = egui::Rect::from_min_size(rect.min, egui::vec2(width, rect.height()));
        let right = egui::Rect::from_min_max(egui::pos2(rect.right() - width, rect.top()), rect.max);

        for (index, column) in [left, right].into_iter().enumerate() {
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(("fomod_column", index))
                    .max_rect(column)
                    .layout(Layout::top_down(Align::Min)),
            );
            child.set_clip_rect(column);

            if index == 0 {
                ScrollArea::vertical()
                    .id_salt("fomod_groups")
                    .max_height(column.height())
                    .max_width(column.width())
                    .auto_shrink(false)
                    .show(&mut child, |ui| self.page(ui, p));
            } else {
                self.details(&mut child, p);
            }
        }
    }

    /// Cancel on the left; Back and Next (or Install) on the right.
    fn buttons(&mut self, ui: &mut Ui) -> Step {
        ui.horizontal(|ui| {
            let mut step = Step::Stay;
            if ui.add(Button::new(t(k::common::CANCEL)).ghost()).clicked() {
                step = Step::Cancel;
            }
            let label = if self.translated { k::gamebanana::SHOW_ORIGINAL } else { k::fomod::TRANSLATE };
            if ui.add(Button::new(t(label)).ghost()).clicked() {
                self.translated = !self.translated;
                self.translator.forget_failures();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ready = self.wizard.page_complete();
                if self.wizard.has_next() {
                    if ui.add_enabled(ready, Button::new(t(k::fomod::NEXT)).primary()).clicked() {
                        self.wizard.next();
                        self.focus = None;
                    }
                } else if ui.add_enabled(ready, Button::new(t(k::common::INSTALL)).primary()).clicked() {
                    step = Step::Install;
                }
                if ui.add_enabled(self.wizard.has_back(), Button::new(t(k::fomod::BACK))).clicked() {
                    self.wizard.back();
                    self.focus = None;
                }
            });
            step
        })
        .inner
    }

    fn header(&self, ui: &mut Ui, p: &Palette) {
        let Some(fomod) = &self.ready.extracted.fomod else { return };
        ui.horizontal(|ui| {
            if let Some(path) = fomod.config.image.as_deref().and_then(|i| fomod.file(i)) {
                ui.add(egui::Image::from_uri(uri(&path)).max_height(64.0).max_width(200.0));
            }
            ui.vertical(|ui| {
                let info = fomod.info.as_ref();
                let version = info.map(|i| i.version.as_str()).filter(|v| !v.is_empty());
                let author = info.map(|i| i.author.as_str()).filter(|a| !a.is_empty());
                let line = [version.map(|v| format!("v{v}")), author.map(|a| format!("by {a}"))];
                let line: Vec<String> = line.into_iter().flatten().collect();
                ui.label(RichText::new(line.join(" · ")).color(p.text2));
                if let Some(step) = self.wizard.page() {
                    ui.label(RichText::new(self.label(&self.wizard.config().steps[step].name)).size(22.0).strong());
                }
            });
        });
    }

    /// The groups of the current page.
    fn page(&mut self, ui: &mut Ui, p: &Palette) {
        let Some(step) = self.wizard.page() else {
            ui.label(RichText::new(t(k::fomod::NOTHING_TO_CHOOSE_INSTALL_COPIES_THE_INSTALLER_S)).color(p.text2));
            return;
        };
        let groups = self.wizard.config().steps[step].groups.clone();
        for (g, group) in groups.iter().enumerate() {
            ui.horizontal(|ui| {
                widgets::section_label(ui, &self.label(&group.name));
                let rule = match group.kind {
                    GroupKind::ExactlyOne => t(k::fomod::CHOOSE_ONE),
                    GroupKind::AtMostOne => t(k::fomod::ONE_OR_NONE),
                    GroupKind::AtLeastOne => t(k::fomod::AT_LEAST_ONE),
                    GroupKind::All => t(k::fomod::ALL_INCLUDED),
                    GroupKind::Any => "",
                };
                ui.label(RichText::new(rule).size(11.0).color(p.text3));
            });
            let radio = matches!(group.kind, GroupKind::ExactlyOne | GroupKind::AtMostOne);
            for (c, choice) in group.choices.iter().enumerate() {
                let ty = self.wizard.choice_type(step, g, c);
                let chosen = self.wizard.is_chosen(step, g, c);
                let locked = ty == ChoiceType::NotUsable
                    || group.kind == GroupKind::All
                    || (chosen && ty == ChoiceType::Required);

                let dark = ui.visuals().dark_mode;
                let fill = if chosen {
                    p.accent.gamma_multiply(0.24)
                } else if dark {
                    Color32::from_white_alpha(8)
                } else {
                    Color32::from_black_alpha(5)
                };

                let label = self.label(&choice.name);
                let row = Frame::new().fill(fill).corner_radius(10).inner_margin(8).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let response = if radio {
                            ui.add_enabled(!locked, egui::RadioButton::new(chosen, label.as_ref()))
                        } else {
                            let mut on = chosen;
                            ui.add_enabled_ui(!locked, |ui| widgets::checkbox(ui, &mut on, label.as_ref())).inner
                        };
                        choice_badge(ui, p, ty);

                        response
                    })
                    .inner
                });

                let response = row.inner;
                if response.clicked() {
                    self.wizard.toggle(step, g, c);
                }
                if row.response.hovered() || response.hovered() || response.clicked() {
                    self.focus = Some((g, c));
                }
            }
            ui.add_space(12.0);
        }
    }

    /// The focused option's picture and description.
    fn details(&self, ui: &mut Ui, p: &Palette) {
        let (Some(step), Some(fomod)) = (self.wizard.page(), &self.ready.extracted.fomod) else { return };
        let groups = &self.wizard.config().steps[step].groups;
        // Before any hover: the first chosen option, so the pane is not empty.
        let focus = self.focus.or_else(|| {
            groups.iter().enumerate().find_map(|(g, group)| {
                (0..group.choices.len()).find(|&c| self.wizard.is_chosen(step, g, c)).map(|c| (g, c))
            })
        });
        let Some(choice) = focus.and_then(|(g, c)| groups.get(g)?.choices.get(c)) else { return };
        ScrollArea::vertical()
            .id_salt("fomod_details")
            .max_height(ui.available_height())
            .max_width(ui.available_width())
            .show(ui, |ui| {
                let dark = ui.visuals().dark_mode;
                Frame::new()
                    .corner_radius(14)
                    .inner_margin(12)
                    .fill(if dark { Color32::from_white_alpha(9) } else { Color32::from_black_alpha(5) })
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        let label = self.label(&choice.name);
                        ui.label(RichText::new(label.as_ref()).size(17.0).strong());
                        // Guides and the mod's page only know the original name.
                        if label != choice.name {
                            ui.label(RichText::new(&choice.name).small().color(p.text3));
                        }
                        self.description(ui, &choice.description, p);
                        if let Some(path) = choice.image.as_deref().and_then(|i| fomod.file(i)) {
                            ui.add_space(6.0);
                            ui.add(
                                egui::Image::from_uri(uri(&path))
                                    .max_width(ui.available_width())
                                    .max_height(300.0)
                                    .corner_radius(9),
                            );
                        }
                    });
            });
    }
}

impl FomodWindow {
    fn description(&self, ui: &mut Ui, text: &str, p: &Palette) {
        if text.trim().is_empty() {
            ui.label(RichText::new(t(k::fomod::NO_DESCRIPTION)).color(p.text2));
            return;
        }
        let mut shown = Cow::Borrowed(text);
        if self.translated {
            match self.translator.lookup(text, &self.target, ui.ctx()) {
                Translation::Done(translated) => shown = Cow::Owned(translated),
                Translation::Pending => {
                    ui.weak(t(k::gamebanana::TRANSLATING));
                }
                Translation::Failed(error) => {
                    ui.weak(tf(k::gamebanana::TRANSLATE_FAILED, &[("error", &error)]));
                }
            }
        }
        ui.label(RichText::new(shown).color(p.text2));
    }
}

/// An image file as egui's file loader wants it: `file:///C:/…` on Windows (two slashes
/// alone mean a network host there), `file:///home/…` elsewhere.
fn uri(path: &std::path::Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    if path.starts_with('/') { format!("file://{path}") } else { format!("file:///{path}") }
}

fn choice_badge(ui: &mut Ui, p: &Palette, ty: ChoiceType) {
    let badge = match ty {
        ChoiceType::Required => Some(("required", p.accent)),
        ChoiceType::Recommended => Some(("recommended", p.ok)),
        ChoiceType::CouldBeUsable => Some((t(k::fomod::MAY_NOT_WORK), p.warn)),
        ChoiceType::NotUsable => Some((t(k::fomod::NOT_USABLE), p.text3)),
        ChoiceType::Optional => None,
    };

    if let Some((text, color)) = badge {
        widgets::badge(ui, text, color);
    }
}
