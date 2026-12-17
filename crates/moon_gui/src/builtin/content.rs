use crate::plugin_api::{Column, RowAction, RowCtx, SortValue};
use moon_core::session::ContentKind;
use moon_i18n::{k::mod_content as labels, t};

#[derive(Debug)]
pub(super) struct Content;

fn description(row: &RowCtx<'_>) -> String {
    use ContentKind::*;
    row.session
        .mod_content(row.entry.id)
        .iter()
        .map(|kind| {
            t(match kind {
                Plugins => labels::PLUGINS,
                Archives => labels::ARCHIVES,
                Textures => labels::TEXTURES,
                Meshes => labels::MESHES,
                Scripts => labels::SCRIPTS,
                Audio => labels::AUDIO,
                Interface => labels::INTERFACE,
                Animations => labels::ANIMATIONS,
                Config => labels::CONFIG,
                Libraries => labels::LIBRARIES,
                Other => labels::OTHER,
            })
        })
        .collect::<Vec<_>>()
        .join(", ")
}

impl Column for Content {
    fn id(&self) -> &'static str {
        "content"
    }
    fn title(&self) -> &str {
        t(labels::TITLE)
    }
    fn width(&self) -> f32 {
        150.0
    }
    fn sortable(&self) -> bool {
        true
    }
    fn sort_value(&self, row: &RowCtx<'_>) -> Option<SortValue> {
        Some(SortValue::Text(description(row)))
    }
    fn cell(&self, ui: &mut egui::Ui, row: &RowCtx<'_>) -> Option<RowAction> {
        let label = egui::RichText::new(description(row)).small();
        ui.add(egui::Label::new(label).truncate().selectable(false));
        None
    }
}
