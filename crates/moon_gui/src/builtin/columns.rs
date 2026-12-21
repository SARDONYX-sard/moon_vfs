//! The built-in grid columns for mod state and metadata.
//!
//! Drawn with the painter instead of stock egui widgets, so the grid looks like part of the
//! glass UI, and animated (check fill, collapse arrow) so state changes read as motion.

use crate::plugin_api::{Column, RowAction, RowCtx, SortValue};
use egui::{Align2, Color32, CornerRadius, Sense, Stroke, StrokeKind, TextStyle, Ui, pos2, vec2};
use egui_glass::Palette;
use moon_core::ModKind;
use moon_i18n::{k, t, tf};
use moon_overlay::ConflictState;

/// Size of the check box and the collapse arrow.
const MARK: f32 = 15.0;

#[derive(Debug)]
pub(super) struct Enabled;

impl Column for Enabled {
    fn id(&self) -> &'static str {
        "enabled"
    }

    fn title(&self) -> &str {
        ""
    }

    fn width(&self) -> f32 {
        34.0
    }

    fn cell(&self, ui: &mut Ui, row: &RowCtx<'_>) -> Option<RowAction> {
        let entry = row.entry;
        if entry.kind != ModKind::Regular {
            return None;
        }
        let p = Palette::get(ui.ctx());
        let (rect, resp) = ui.allocate_exact_size(vec2(MARK, MARK), Sense::click());
        let rect = rect.translate(vec2(0.0, (ui.available_height() - MARK).max(0.0) / 2.0));
        let t = ui.ctx().animate_bool_with_time(resp.id.with(entry.id.0), entry.enabled, 0.12);
        let painter = ui.painter();
        let fill = egui_glass::paint::lerp(p.fill2, p.accent, t);
        let stroke = if resp.hovered() { p.accent } else { p.line_strong };
        painter.rect(
            rect,
            CornerRadius::same(4),
            fill,
            Stroke::new(1.0, stroke.gamma_multiply(1.0 - t)),
            StrokeKind::Inside,
        );
        if t > 0.0 {
            // The tick grows with the animation instead of popping in.
            let c = rect.center();
            let s = Stroke::new(1.8, p.on_accent().gamma_multiply(t));
            let a = c + vec2(-3.5, 0.2);
            let b = c + vec2(-1.0, 2.8);
            let d = c + vec2(3.8, -2.8);
            painter.line_segment([a, a + (b - a) * t.min(0.5) * 2.0], s);
            if t > 0.5 {
                painter.line_segment([b, b + (d - b) * (t - 0.5) * 2.0], s);
            }
        }
        resp.clicked().then_some(RowAction::ToggleEnabled(entry.id))
    }

    fn sortable(&self) -> bool {
        true
    }

    fn sort_value(&self, row: &RowCtx<'_>) -> Option<SortValue> {
        Some(SortValue::Int(i64::from(row.entry.enabled)))
    }
}

#[derive(Debug)]
pub(super) struct Name;

impl Column for Name {
    fn id(&self) -> &'static str {
        "name"
    }

    fn title(&self) -> &str {
        t(k::mods::COL_MOD_NAME)
    }

    fn width(&self) -> f32 {
        360.0
    }

    fn cell(&self, ui: &mut Ui, row: &RowCtx<'_>) -> Option<RowAction> {
        // Separators are drawn by the grid as a band (see `ui::grid::separator`).
        let p = Palette::get(ui.ctx());
        let entry = row.entry;
        let color = match (entry.kind, entry.enabled) {
            (ModKind::Foreign, _) => p.text3,
            (_, true) => p.text,
            (_, false) => p.text2,
        };
        ui.add(egui::Label::new(egui::RichText::new(&entry.name).color(color)).selectable(false).truncate());
        None
    }

    fn sortable(&self) -> bool {
        true
    }

    fn sort_value(&self, row: &RowCtx<'_>) -> Option<SortValue> {
        Some(SortValue::Text(row.entry.name.to_lowercase()))
    }
}

#[derive(Debug)]
pub(super) struct ReloadedSettings;

impl Column for ReloadedSettings {
    fn id(&self) -> &'static str {
        "reloaded_settings"
    }

    fn title(&self) -> &str {
        t(k::settings::SETTINGS)
    }

    fn applies(&self, session: &moon_core::Session) -> bool {
        session.instance.game.reloaded
    }

    fn width(&self) -> f32 {
        68.0
    }

    fn cell(&self, ui: &mut Ui, row: &RowCtx<'_>) -> Option<RowAction> {
        if !row.configurable {
            return None;
        }
        let icon = crate::ui::icons::Icon::Settings.image().fit_to_exact_size(vec2(18.0, 18.0));
        if ui.input(|i| !i.modifiers.is_none()) {
            ui.add(icon);
            return None;
        }
        ui.add(icon.sense(Sense::click()))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(t(k::mods::RELOADED_SETTINGS))
            .clicked()
            .then_some(RowAction::ReloadedSettings(row.entry.id))
    }
}

#[derive(Debug)]
pub(super) struct Flags;

impl Column for Flags {
    fn id(&self) -> &'static str {
        "mod_flags"
    }

    fn title(&self) -> &str {
        t(k::mods::COL_FLAGS)
    }

    fn width(&self) -> f32 {
        68.0
    }

    fn cell(&self, ui: &mut Ui, row: &RowCtx<'_>) -> Option<RowAction> {
        let count = row.session.files(row.entry.id)?.hidden().len();
        if count == 0 {
            return None;
        }
        let icon = crate::ui::icons::Icon::Hidden.image().fit_to_exact_size(vec2(18.0, 18.0));
        if ui.input(|i| !i.modifiers.is_none()) {
            ui.add(icon);
            return None;
        }
        let response =
            ui.add(icon.sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_ui(|ui| {
                ui.label(tf(k::mods::SHOW_HIDDEN, &[("n", &count.to_string())]));
            });
        response.clicked().then_some(RowAction::HiddenFiles(row.entry.id))
    }

    fn sortable(&self) -> bool {
        true
    }

    fn sort_value(&self, row: &RowCtx<'_>) -> Option<SortValue> {
        Some(SortValue::Int(row.session.files(row.entry.id).map_or(0, |f| f.hidden().len() as i64)))
    }
}

#[derive(Debug)]
pub(super) struct Conflicts;

impl Conflicts {
    fn state(row: &RowCtx<'_>) -> ConflictState {
        row.session.conflicts(row.entry.id).map_or(ConflictState::None, |c| c.state)
    }
}

impl Column for Conflicts {
    fn id(&self) -> &'static str {
        "conflicts"
    }

    fn title(&self) -> &str {
        t(k::common::COL_CONFLICTS)
    }

    fn width(&self) -> f32 {
        110.0
    }

    fn cell(&self, ui: &mut Ui, row: &RowCtx<'_>) -> Option<RowAction> {
        let p = Palette::get(ui.ctx());
        let (text, color) = match Self::state(row) {
            ConflictState::None => return None,
            ConflictState::Overwrite => (t(k::mods::CONFLICT_WINS), p.ok),
            ConflictState::Overwritten => (t(k::mods::CONFLICT_LOSES), p.danger),
            ConflictState::Mixed => (t(k::mods::CONFLICT_MIXED), p.warn),
            ConflictState::Redundant => (t(k::mods::CONFLICT_REDUNDANT), p.text3),
        };
        egui_glass::widgets::badge(ui, text, color);
        None
    }

    fn sortable(&self) -> bool {
        true
    }

    fn sort_value(&self, row: &RowCtx<'_>) -> Option<SortValue> {
        let rank = match Self::state(row) {
            ConflictState::None => 0,
            ConflictState::Overwrite => 1,
            ConflictState::Mixed => 2,
            ConflictState::Overwritten => 3,
            ConflictState::Redundant => 4,
        };
        Some(SortValue::Int(rank))
    }
}

#[derive(Debug)]
pub(super) struct Files;

impl Column for Files {
    fn id(&self) -> &'static str {
        "files"
    }

    fn title(&self) -> &str {
        t(k::common::COL_FILES)
    }

    fn width(&self) -> f32 {
        70.0
    }

    fn cell(&self, ui: &mut Ui, row: &RowCtx<'_>) -> Option<RowAction> {
        let count = row.session.files(row.entry.id).map_or(0, moon_overlay::ModFiles::len);
        if count > 0 {
            right_aligned(ui, &count.to_string(), Palette::get(ui.ctx()).text2);
        }
        None
    }

    fn sortable(&self) -> bool {
        true
    }

    fn sort_value(&self, row: &RowCtx<'_>) -> Option<SortValue> {
        Some(SortValue::Int(row.session.files(row.entry.id).map_or(0, |f| f.len() as i64)))
    }
}

#[derive(Debug)]
pub(super) struct Priority;

impl Column for Priority {
    fn id(&self) -> &'static str {
        "priority"
    }

    fn title(&self) -> &str {
        t(k::common::COL_PRIORITY)
    }

    fn width(&self) -> f32 {
        70.0
    }

    fn cell(&self, ui: &mut Ui, row: &RowCtx<'_>) -> Option<RowAction> {
        right_aligned(ui, &row.priority.to_string(), Palette::get(ui.ctx()).text3);
        None
    }
}

/// The mod's version from `meta.ini`, as MO2's version column.
#[derive(Debug)]
pub(super) struct Version;

impl Column for Version {
    fn id(&self) -> &'static str {
        "version"
    }

    fn title(&self) -> &str {
        t(k::mods::COL_VERSION)
    }

    fn width(&self) -> f32 {
        90.0
    }

    fn cell(&self, ui: &mut Ui, row: &RowCtx<'_>) -> Option<RowAction> {
        let meta = row.session.meta(row.entry.id).filter(|m| !m.version.is_empty())?;
        let p = Palette::get(ui.ctx());
        // MO2's red version: Nexus has a newer one.
        let update = meta.update_available();
        let color = if update { p.danger } else { p.ok };
        let label =
            egui::Label::new(egui::RichText::new(&meta.version).small().color(color)).selectable(false).truncate();
        let response = ui.add(label);
        if update {
            response.on_hover_text(tf(k::mods::NEWER_ON_NEXUS, &[("version", &meta.newest_version)]));
        }
        None
    }

    fn sortable(&self) -> bool {
        true
    }

    fn sort_value(&self, row: &RowCtx<'_>) -> Option<SortValue> {
        row.session.meta(row.entry.id).map(|m| SortValue::Text(m.version.clone()))
    }
}

/// Latest known published version, from the cached mod metadata.
#[derive(Debug)]
pub(super) struct LatestVersion;

impl Column for LatestVersion {
    fn id(&self) -> &'static str {
        "latest_version"
    }

    fn title(&self) -> &str {
        t(k::mods::COL_LATEST_VERSION)
    }

    fn width(&self) -> f32 {
        110.0
    }

    fn cell(&self, ui: &mut Ui, row: &RowCtx<'_>) -> Option<RowAction> {
        let meta = row.session.meta(row.entry.id).filter(|m| !m.newest_version.trim().is_empty())?;
        let p = Palette::get(ui.ctx());
        let color = if meta.update_available() { p.warn } else { p.text2 };
        ui.add(
            egui::Label::new(egui::RichText::new(&meta.newest_version).small().color(color))
                .selectable(false)
                .truncate(),
        )
        .on_hover_text(&meta.newest_version);
        None
    }

    fn sortable(&self) -> bool {
        true
    }

    fn sort_value(&self, row: &RowCtx<'_>) -> Option<SortValue> {
        row.session
            .meta(row.entry.id)
            .filter(|m| !m.newest_version.trim().is_empty())
            .map(|m| SortValue::Text(m.newest_version.clone()))
    }
}

#[derive(Debug)]
pub(super) struct Installed;

impl Installed {
    fn seconds(row: &RowCtx<'_>) -> Option<u64> {
        if row.entry.kind != ModKind::Regular {
            return None;
        }
        Some(row.session.files(row.entry.id)?.created?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs())
    }
}

impl Column for Installed {
    fn id(&self) -> &'static str {
        "installed_at"
    }

    fn title(&self) -> &str {
        t(k::mods::COL_INSTALLED)
    }

    fn width(&self) -> f32 {
        146.0
    }

    fn cell(&self, ui: &mut Ui, row: &RowCtx<'_>) -> Option<RowAction> {
        let date = super::saves::local_date(Self::seconds(row)?, jiff::tz::TimeZone::system());
        let label = egui::RichText::new(&date).small().color(Palette::get(ui.ctx()).text2);
        let response = ui.add(egui::Label::new(label).selectable(false).truncate().show_tooltip_when_elided(false));
        response.on_hover_text(format!("{date} ({})", t(k::mods::DIRECTORY_CREATED)));
        None
    }

    fn sortable(&self) -> bool {
        true
    }

    fn sort_value(&self, row: &RowCtx<'_>) -> Option<SortValue> {
        Some(SortValue::Int(i64::try_from(Self::seconds(row)?).ok()?))
    }
}

#[derive(Debug)]
pub(super) enum Metadata {
    NexusId,
    Notes,
}

impl Column for Metadata {
    fn id(&self) -> &'static str {
        match self {
            Self::NexusId => "nexus_id",
            Self::Notes => "notes",
        }
    }

    fn title(&self) -> &str {
        t(match self {
            Self::NexusId => k::mod_info::NEXUS_ID,
            Self::Notes => k::mod_info::NOTES,
        })
    }

    fn width(&self) -> f32 {
        match self {
            Self::NexusId => 86.0,
            Self::Notes => 160.0,
        }
    }

    fn cell(&self, ui: &mut Ui, row: &RowCtx<'_>) -> Option<RowAction> {
        let meta = row.session.meta(row.entry.id)?;
        let text = match self {
            Self::NexusId => meta.nexus_id?.to_string(),
            Self::Notes => meta.notes.trim().lines().next()?.to_owned(),
        };
        let label = egui::RichText::new(&text).small().color(Palette::get(ui.ctx()).text2);
        let response = ui.add(egui::Label::new(label).selectable(false).truncate().show_tooltip_when_elided(false));
        response.on_hover_text(match self {
            Self::NexusId => text.as_str(),
            Self::Notes => meta.notes.trim(),
        });
        None
    }

    fn sortable(&self) -> bool {
        true
    }

    fn sort_value(&self, row: &RowCtx<'_>) -> Option<SortValue> {
        let meta = row.session.meta(row.entry.id)?;
        match self {
            Self::NexusId => Some(SortValue::Int(i64::try_from(meta.nexus_id?).ok()?)),
            Self::Notes => (!meta.notes.trim().is_empty()).then(|| SortValue::Text(meta.notes.trim().to_lowercase())),
        }
    }
}

/// Text at the right edge of the cell, vertically centred (numbers line up).
fn right_aligned(ui: &mut Ui, text: &str, color: Color32) {
    let rect = ui.max_rect();
    let font = TextStyle::Small.resolve(ui.style());
    ui.painter().text(pos2(rect.right() - 8.0, rect.center().y), Align2::RIGHT_CENTER, text, font, color);
}
