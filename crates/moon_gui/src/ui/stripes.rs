//! The stripes on every other row of the lists: painting them, and the settings of their
//! strength, one for all lists and one for each list that should differ.

use std::ops::Range;

use egui::{CollapsingHeader, Color32, Context, Grid, Id, Rect, Slider, Ui, vec2};
use egui_glass::{Button, Palette};
use moon_i18n::{Key, k, t};

use crate::settings::GuiSettings;

/// The default and the greatest strength, in percent.
pub(crate) const DEFAULT: f32 = 4.0;
const MAX: f32 = 20.0;

/// A list with stripes. The order is the one shown in the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum List {
    Mods,
    Plugins,
    Archives,
    Data,
    Saves,
    Downloads,
    Files,
    Conflicts,
}

const LISTS: [List; 8] =
    [List::Mods, List::Plugins, List::Archives, List::Data, List::Saves, List::Downloads, List::Files, List::Conflicts];

impl List {
    /// The name in the settings file.
    fn id(self) -> &'static str {
        match self {
            Self::Mods => "mods",
            Self::Plugins => "plugins",
            Self::Archives => "archives",
            Self::Data => "data",
            Self::Saves => "saves",
            Self::Downloads => "downloads",
            Self::Files => "files",
            Self::Conflicts => "conflicts",
        }
    }

    fn title(self) -> Key {
        match self {
            Self::Mods => k::settings::STRIPE_MODS,
            Self::Plugins => k::plugins::TAB_PLUGINS,
            Self::Archives => k::archives::TAB,
            Self::Data => k::tree::TAB_DATA,
            Self::Saves => k::saves::TITLE,
            Self::Downloads => k::downloads::TAB_DOWNLOADS,
            Self::Files => k::common::COL_FILES,
            Self::Conflicts => k::settings::STRIPE_CONFLICTS,
        }
    }

    fn strength(self, s: &GuiSettings) -> f32 {
        s.list_stripes.get(self.id()).copied().unwrap_or(s.list_stripe).clamp(0.0, MAX)
    }
}

type Strengths = [f32; LISTS.len()];

fn store() -> Id {
    Id::unique("list_stripes")
}

/// Take the strengths of the settings. Kept in the context: the lists, some of them panels that
/// never see the settings, all read them there.
pub(crate) fn apply(ctx: &Context, s: &GuiSettings) {
    let strengths: Strengths = LISTS.map(|list| list.strength(s));
    ctx.data_mut(|d| d.insert_temp(store(), strengths));
}

/// The color of `list`'s stripes. From the text color, which stands out from the surface in
/// every theme: the fills are nearly clear in some, and darker than the surface in others.
pub(crate) fn color(ctx: &Context, p: &Palette, list: List) -> Color32 {
    let strengths = ctx.data(|d| d.get_temp::<Strengths>(store())).unwrap_or([DEFAULT; LISTS.len()]);
    p.text.gamma_multiply(strengths[list as usize] / 100.0)
}

/// Paint the stripes below the rows `range` of a `show_rows` list, before the rows are added.
/// They go by the row's place in the list, so they scroll with it.
pub(crate) fn paint(ui: &Ui, p: &Palette, list: List, range: Range<usize>, height: f32) {
    let color = color(ui.ctx(), p, list);
    let first = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), height));
    for (slot, _) in range.enumerate().filter(|(_, row)| !row.is_multiple_of(2)) {
        let rect = first.translate(vec2(0.0, slot as f32 * height));
        ui.painter().rect_filled(rect.shrink2(vec2(2.0, 0.5)), 4, color);
    }
}

fn slider(value: &mut f32) -> Slider<'_> {
    Slider::new(value, 0.0..=MAX).step_by(0.5).suffix(" %")
}

/// The strength for all lists, and folded below it each list's own.
pub(crate) fn settings(ui: &mut Ui, s: &mut GuiSettings) {
    ui.add(slider(&mut s.list_stripe).text(t(k::settings::LIST_STRIPE)));
    CollapsingHeader::new(t(k::settings::LIST_STRIPE_EACH)).id_salt("list_stripes").show(ui, |ui| {
        Grid::new("list_stripes").num_columns(3).show(ui, |ui| {
            for list in LISTS {
                ui.label(t(list.title()));
                // A list without a value of its own shows, and follows, the one for all.
                let mut value = list.strength(s);
                if ui.add(slider(&mut value)).changed() {
                    s.list_stripes.insert(list.id().to_owned(), value);
                }
                if s.list_stripes.contains_key(list.id())
                    && ui
                        .add(Button::new(t(k::settings::RESET)).small().ghost())
                        .on_hover_text(t(k::settings::LIST_STRIPE_RESET_HINT))
                        .clicked()
                {
                    s.list_stripes.remove(list.id());
                }
                ui.end_row();
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_has_its_own_strength_or_the_common_one() {
        let ctx = Context::default();
        let p = Palette::dark();
        let mut s = GuiSettings { list_stripe: 10.0, ..Default::default() };
        s.list_stripes.insert("saves".into(), 0.0);
        apply(&ctx, &s);
        for (at, list) in LISTS.into_iter().enumerate() {
            assert_eq!(list as usize, at, "the strengths are found by the list's number");
            let expected = if list == List::Saves { 0.0 } else { 0.1 };
            assert_eq!(color(&ctx, &p, list), p.text.gamma_multiply(expected));
        }
    }
}
