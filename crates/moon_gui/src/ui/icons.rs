//! The GUI's icons: colored SVGs, compiled into the executable (no file is read at run time).
//!
//! Anyone can replace an icon: a file named after it in the home's `icons` folder
//! (`<home>/icons/run.svg` or `run.png`) is used instead of the built-in one. The folder is
//! listed once at startup, so drawing an icon never touches the disk.

use std::sync::OnceLock;

use egui::{Image, ImageSource, Popup, Response, Ui, Vec2, vec2};
use egui_glass::Button;
use rustc_hash::FxHashMap;

/// User files replacing built-in icons, by icon name (read by [`init`]).
static OVERRIDES: OnceLock<FxHashMap<&'static str, String>> = OnceLock::new();

macro_rules! icons {
    ($($variant:ident => $name:literal,)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(crate) enum Icon {
            $($variant,)*
        }

        impl Icon {
            const ALL: &[Self] = &[$(Self::$variant,)*];

            /// The file name without extension, also the name of a user override.
            pub(crate) const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }

            fn builtin(self) -> ImageSource<'static> {
                match self {
                    $(Self::$variant => egui::include_image!(concat!("../../../../assets/icons/", $name, ".svg")),)*
                }
            }
        }
    };
}

icons! {
    AddGame => "add_game",
    CollapseAll => "collapse_all",
    Down => "down",
    Error => "error",
    Executables => "executables",
    ExpandAll => "expand_all",
    Export => "export",
    Folder => "folder",
    Hidden => "hidden",
    Import => "import",
    Install => "install",
    Instance => "instance",
    Link => "link",
    Lock => "lock",
    Menu => "menu",
    Nexus => "nexus",
    Profiles => "profiles",
    Program => "program",
    Refresh => "refresh",
    Restore => "restore",
    Run => "run",
    Save => "save",
    Search => "search",
    Settings => "settings",
    Sort => "sort",
    Tools => "tools",
    Up => "up",
    Warning => "warning",
}

/// Install the image loaders (SVG, files) and look for user icons in `dir`.
pub(crate) fn init(ctx: &egui::Context, dir: &std::path::Path) {
    egui_extras::install_image_loaders(ctx);
    let found = Icon::ALL
        .iter()
        .filter_map(|icon| {
            ["svg", "png"]
                .iter()
                .map(|ext| dir.join(format!("{}.{ext}", icon.name())))
                .find(|path| path.is_file())
                .map(|path| (icon.name(), format!("file://{}", path.display())))
        })
        .collect();
    let _ = OVERRIDES.set(found);
}

impl Icon {
    pub(crate) fn image(self) -> Image<'static> {
        match OVERRIDES.get().and_then(|o| o.get(self.name())) {
            Some(uri) => Image::new(uri.clone()),
            None => Image::new(self.builtin()),
        }
    }
}

/// A small icon-only button (the row of tools above a list).
pub(crate) fn small(icon: Icon) -> Button {
    Button::image(icon.image(), vec2(16.0, 16.0)).small().ghost()
}

/// Returns the requested open state of all folders or separators.
pub(crate) fn fold_buttons(ui: &mut Ui) -> Option<bool> {
    use moon_i18n::{k, t};
    let mut open = None;
    for (icon, label, value) in
        [(Icon::ExpandAll, k::tree::EXPAND_ALL, true), (Icon::CollapseAll, k::tree::COLLAPSE_ALL, false)]
    {
        if ui.add(small(icon)).on_hover_text(t(label)).clicked() {
            open = Some(value);
        }
    }
    open
}

/// An icon button that opens a menu below it.
pub(crate) fn menu(ui: &mut Ui, icon: Icon, hover: &str, contents: impl FnOnce(&mut Ui)) -> Response {
    let response = ui.add(small(icon)).on_hover_text(hover);
    Popup::menu(&response).show(|ui| egui_glass::frost::menu(ui, contents));
    response
}

/// Size of the tool bar's icons.
pub(crate) const TOOL: Vec2 = vec2(22.0, 22.0);
