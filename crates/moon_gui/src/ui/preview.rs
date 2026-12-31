//! Read-only previews of files on disk, including disabled mods and hidden files.

mod json;

use std::{
    fs::File,
    io::{BufReader, Read},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use egui::{Context, ScrollArea, TextureHandle};
use egui_code_editor::{CodeEditor, CodeEditorState, EditorCommand, languages::Xml};
use egui_glass::{GlassWindow, Palette};
use encoding_rs::Encoding;
use image::{ImageFormat, ImageReader};
use moon_i18n::{k, t};

const TEXT_LIMIT: usize = 128 * 1024;

#[derive(Debug, PartialEq)]
enum Kind {
    Archive,
    Text,
    Image(ImageFormat),
}

fn extension(path: &Path) -> Option<String> {
    let path = if path.extension()?.eq_ignore_ascii_case("mohidden") { Path::new(path.file_stem()?) } else { path };
    Some(path.extension()?.to_str()?.to_ascii_lowercase())
}

fn kind(path: &Path) -> Option<Kind> {
    let ext = extension(path)?;
    match ext.as_str() {
        "bsa" => Some(Kind::Archive),
        "txt" | "ini" | "cfg" | "conf" | "log" | "md" | "json" | "xml" | "toml" | "yaml" | "yml" | "csv" | "lua"
        | "psc" => Some(Kind::Text),
        "png" | "jpg" | "jpeg" | "bmp" | "gif" | "dds" | "tga" | "webp" => {
            ImageFormat::from_extension(ext).map(Kind::Image)
        }
        _ => None,
    }
}

pub(crate) fn supported(path: &Path) -> bool {
    kind(path).is_some()
}

pub(crate) fn member_supported(path: &Path, name: &str) -> bool {
    kind(path) == Some(Kind::Archive) && matches!(kind(Path::new(name)), Some(Kind::Text | Kind::Image(_)))
}

fn member_name(entry: &bethesda_archive::Entry) -> String {
    crate::builtin::archive_name(&entry.name).replace('\\', "/")
}

enum Content {
    Archive(Vec<(String, bethesda_archive::Entry)>),
    Text { bytes: Vec<u8>, detected: &'static Encoding, text: String, truncated: bool },
    Image { texture: TextureHandle, dimensions: String },
}

pub(crate) struct Preview {
    path: PathBuf,
    raise: bool,
    filter: String,
    matches: Vec<usize>,
    member_width: f32,
    parent: Option<Box<Self>>,
    editor: Option<Box<TextPreview>>,
    result: Arc<OnceLock<Result<Content, String>>>,
}

// Reserve both tracks even when only short lines are visible. The outer
// viewport follows the window, independently of the current content width.
fn preview_scroll(ui: &mut egui::Ui) -> ScrollArea {
    let mut style = egui::style::ScrollStyle::solid();
    style.bar_width = 8.0;
    ui.spacing_mut().scroll = style;
    ScrollArea::both()
        .auto_shrink(false)
        .min_scrolled_width(0.0)
        .min_scrolled_height(0.0)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
}

impl Preview {
    pub(crate) fn open(ctx: &Context, path: PathBuf) -> Self {
        Self::start(ctx, path, load)
    }

    pub(crate) fn member(ctx: &Context, archive: PathBuf, name: String) -> Self {
        Self::start(ctx, PathBuf::from(&name), move |ctx, path| {
            let target = name.replace('\\', "/");
            let entry = bethesda_archive::entries(&archive)
                .map_err(|e| e.to_string())?
                .into_iter()
                .find(|e| member_name(e).eq_ignore_ascii_case(&target))
                .ok_or_else(|| target.clone())?;
            load_member(ctx, path, &archive, &entry)
        })
    }

    fn start(
        ctx: &Context,
        path: PathBuf,
        loader: impl FnOnce(&Context, &Path) -> Result<Content, String> + Send + 'static,
    ) -> Self {
        // Closing a preview drops its result slot. Late results cannot replace a newer one.
        let preview = Self {
            path: path.clone(),
            raise: true,
            filter: String::new(),
            matches: Vec::new(),
            member_width: 0.0,
            parent: None,
            editor: None,
            result: Arc::default(),
        };
        let result = Arc::downgrade(&preview.result);
        let ctx = ctx.clone();
        let worker = std::thread::Builder::new().name("file_preview".into()).spawn(move || {
            let content = loader(&ctx, &path);
            if let Some(result) = result.upgrade() {
                let _ = result.set(content);
                ctx.request_repaint();
            }
        });
        if let Err(e) = worker {
            let _ = preview.result.set(Err(e.to_string()));
        }
        preview
    }

    /// `vim`: the keys of every text editor; can be changed here. Returns whether it stays open.
    pub(crate) fn show(&mut self, ctx: &Context, vim: &mut bool) -> bool {
        let mut open = true;
        let mut quit = false;
        // Vim needs Escape, e.g. to leave Visual mode; `:q` closes the window then.
        let escape = !(*vim && self.editor.as_ref().is_some_and(|editor| editor.focused));
        let window = GlassWindow::new("file_preview", t(k::mod_info::PREVIEW)).size(720.0, 0.0).tall();
        window.close_on_escape(escape).show(ctx, &mut open, |ui| {
            if std::mem::take(&mut self.raise) {
                ctx.move_to_top(ui.layer_id());
            }
            if self.parent.is_some()
                && ui.add(egui_glass::Button::new(t(k::archives::BACK)).small()).clicked()
                && let Some(parent) = self.parent.take()
            {
                *self = *parent;
            }
            let path = self.path.display().to_string();
            ui.add(egui::Label::new(&path).truncate()).on_hover_text(&path);
            ui.separator();
            match self.result.get() {
                None => {
                    ui.spinner();
                }
                Some(Err(message)) => {
                    ui.colored_label(Palette::get(ctx).warn, message);
                }
                Some(Ok(Content::Archive(entries))) => {
                    if crate::ui::search::field(ui, &mut self.filter, t(k::common::FILTER), ui.available_width())
                        .changed()
                    {
                        self.matches.clear();
                        self.member_width = 0.0;
                        let filter = crate::ui::search::filter(ui.ctx(), &self.filter);
                        if !filter.is_empty() {
                            self.matches.extend(
                                entries
                                    .iter()
                                    .enumerate()
                                    .filter_map(|(i, (name, _))| filter.matches(name).then_some(i)),
                            );
                        }
                    }
                    let unfiltered = crate::ui::search::filter(ui.ctx(), &self.filter).is_empty();
                    let len = if unfiltered { entries.len() } else { self.matches.len() };
                    let mut picked = None;
                    let height = ui.text_style_height(&egui::TextStyle::Body);
                    preview_scroll(ui).id_salt(("members", &self.path)).show_rows(ui, height, len, |ui, range| {
                        // Keep horizontal offsets when the widest row scrolls out of view.
                        ui.set_min_width(self.member_width);
                        for row in range {
                            let i = if unfiltered { row } else { self.matches[row] };
                            let name = &entries[i].0;
                            let link = egui::Label::new(name).extend().sense(egui::Sense::click());
                            if ui.add_enabled(member_supported(&self.path, name), link).on_hover_text(name).clicked() {
                                picked = Some(i);
                            }
                        }
                        self.member_width = ui.min_size().x;
                    });
                    if let Some(i) = picked {
                        let archive = self.path.clone();
                        let result = self.result.clone();
                        let next = Self::start(ctx, PathBuf::from(&entries[i].0), move |ctx, path| {
                            let Some(Ok(Content::Archive(entries))) = result.get() else { unreachable!() };
                            load_member(ctx, path, &archive, &entries[i].1)
                        });
                        let parent = std::mem::replace(self, next);
                        self.parent = Some(Box::new(parent));
                    }
                }
                Some(Ok(Content::Text { bytes, detected, text, truncated })) => {
                    let editor = self.editor.get_or_insert_with(|| Box::new(TextPreview::new(text.clone())));
                    let selected = ui
                        .horizontal(|ui| {
                            let selected = encoding_picker(ui, detected, editor.encoding);
                            super::keymap::picker(ui, vim);
                            selected
                        })
                        .inner;
                    editor.set_encoding(selected, bytes, text);
                    if *truncated {
                        ui.label(t(k::mod_info::PREVIEW_TRUNCATED));
                    }
                    quit = editor.show(ui, &self.path, *vim);
                }
                Some(Ok(Content::Image { texture, dimensions })) => {
                    ui.label(dimensions);
                    preview_scroll(ui).id_salt(("image", &self.path)).show_viewport(ui, |ui, viewport| {
                        let image = egui::Image::new(texture).fit_to_original_size(1.0);
                        let size = image.calc_size(viewport.size(), image.size());
                        let (rect, _) = ui.allocate_exact_size(viewport.size().max(size), egui::Sense::hover());
                        image.paint_at(ui, egui::Rect::from_center_size(rect.center(), size));
                    });
                }
            }
        });
        open && !quit
    }
}

struct TextPreview {
    encoding: Option<&'static Encoding>,
    text: String,
    state: CodeEditorState,
    /// It had the keyboard in the last frame.
    focused: bool,
}

impl TextPreview {
    fn new(text: String) -> Self {
        Self { encoding: None, text, state: CodeEditorState::default(), focused: false }
    }

    fn set_encoding(&mut self, selected: Option<&'static Encoding>, bytes: &[u8], auto: &str) {
        if self.encoding != selected {
            self.encoding = selected;
            self.text =
                selected.map_or_else(|| auto.to_owned(), |enc| enc.decode_with_bom_removal(bytes).0.into_owned());
            self.state = CodeEditorState::default();
        }
    }

    /// Returns whether to close the preview (Vim's `:q`).
    fn show(&mut self, ui: &mut egui::Ui, path: &Path, vim: bool) -> bool {
        // Cursor and search offsets belong to a particular decoding of the document.
        let id = ("file_preview", path, self.encoding.map(Encoding::name));
        let keymap = super::keymap::of(vim);
        // From the bottom: the status line (Vim's mode, `:` and `/`) takes its height first.
        let layout = egui::Layout::bottom_up(egui::Align::Min);
        ui.with_layout(layout, |ui| {
            if vim {
                egui_code_editor::status_line(ui, &self.state, keymap);
            }
            let rect = ui.available_rect_before_wrap();
            let area = egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min));
            ui.scope_builder(area, |ui| {
                let scroll = preview_scroll(ui).id_salt(id).show(ui, |ui| {
                    let editor = CodeEditor::new(id, &mut self.text)
                        .read_only(true)
                        .whitespace(false)
                        .minimap(true)
                        .keymap(keymap);
                    let editor = match extension(path).as_deref() {
                        Some("ini" | "cfg" | "conf") => editor.language(&crate::builtin::Ini),
                        Some("xml") => editor.language(&Xml),
                        Some("json") => editor.language(&json::Json),
                        _ => editor,
                    };
                    editor.show(ui, &mut self.state)
                });
                self.focused = scroll.inner.response.has_focus();
                scroll.inner.command == Some(EditorCommand::CloseTab)
            })
            .inner
        })
        .inner
    }
}

fn load(ctx: &Context, path: &Path) -> Result<Content, String> {
    if kind(path) == Some(Kind::Archive) {
        let mut entries: Vec<_> = bethesda_archive::entries(path)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|e| (member_name(&e), e))
            .collect();
        entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        return Ok(Content::Archive(entries));
    }
    decode(ctx, path, File::open(path).map_err(|e| e.to_string())?)
}

fn load_member(ctx: &Context, path: &Path, archive: &Path, entry: &bethesda_archive::Entry) -> Result<Content, String> {
    let bytes = entry.read(archive, 128 * 1024 * 1024).map_err(|e| e.to_string())?;
    decode(ctx, path, std::io::Cursor::new(bytes))
}

fn decode(ctx: &Context, path: &Path, file: impl Read + std::io::Seek) -> Result<Content, String> {
    match kind(path) {
        Some(Kind::Text) => read_text(file),
        Some(Kind::Image(format)) => {
            let (image, dimensions) = if format == ImageFormat::Dds {
                decode_dds(BufReader::new(file))?
            } else {
                let mut reader = ImageReader::with_format(BufReader::new(file), format);
                let mut limits = image::Limits::default();
                limits.max_image_width = Some(8192);
                limits.max_image_height = Some(8192);
                limits.max_alloc = Some(256 * 1024 * 1024);
                reader.limits(limits);
                let image = reader.decode().map_err(|e| e.to_string())?;
                let dimensions = format!("{} × {}", image.width(), image.height());
                (image, dimensions)
            };
            let image = if image.width().max(image.height()) > 2048 { image.thumbnail(2048, 2048) } else { image };
            let thumb = image.into_rgba8();
            let size = [thumb.width() as usize, thumb.height() as usize];
            let pixels = egui::ColorImage::from_rgba_unmultiplied(size, &thumb);
            let texture = ctx.load_texture("file_preview", pixels, egui::TextureOptions::LINEAR);
            Ok(Content::Image { texture, dimensions })
        }
        Some(Kind::Archive) | None => Err(t(k::mod_info::PREVIEW_BINARY).into()),
    }
}

// Decode the first face of a texture. Prefer an existing preview-sized mip
// so a 4K or 8K texture need not be expanded to full-size RGBA.
fn decode_dds(mut file: impl Read + std::io::Seek) -> Result<(image::DynamicImage, String), String> {
    let len = file.seek(std::io::SeekFrom::End(0)).map_err(|e| e.to_string())?;
    file.rewind().map_err(|e| e.to_string())?;
    let options = dds::header::ParseOptions::new_permissive(Some(len));
    let mut decoder = dds::Decoder::new_with_options(file, &options).map_err(|e| e.to_string())?;
    let main = decoder.main_size();
    let dimensions = format!("{} × {} · {:?}", main.width, main.height, decoder.format());
    let mut size = main;
    for _ in 1..decoder.header().mipmap_count().get() {
        if size.width.max(size.height) <= 2048 || decoder.layout().is_volume() {
            break;
        }
        decoder.skip_surface().map_err(|e| e.to_string())?;
        size = decoder.surface_info().ok_or("Missing DDS mipmap")?.size();
    }
    if size.width.max(size.height) > 8192 || size.pixels() == 0 {
        return Err(format!("Unsupported DDS size: {dimensions}"));
    }
    let mut rgba = image::RgbaImage::new(size.width, size.height);
    let view = dds::ImageViewMut::new(&mut rgba, size, dds::ColorFormat::RGBA_U8).ok_or("Invalid DDS dimensions")?;
    decoder.read_surface(view).map_err(|e| e.to_string())?;
    Ok((image::DynamicImage::ImageRgba8(rgba), dimensions))
}

fn encoding_picker(
    ui: &mut egui::Ui,
    detected: &'static Encoding,
    mut selected: Option<&'static Encoding>,
) -> Option<&'static Encoding> {
    let auto = format!("{} ({})", t(k::mod_info::PREVIEW_AUTO), detected.name());
    ui.horizontal(|ui| {
        ui.label(t(k::mod_info::PREVIEW_ENCODING));
        let label = selected.map(Encoding::name).unwrap_or(&auto);
        let button = ui.add(egui_glass::Button::new(format!("{label}  ▾")));
        // The glass frame must surround the viewport. Inside ComboBox it instead
        // follows the full, scrolling content rectangle beyond the clip bounds.
        egui::Popup::menu(&button).width(button.rect.width().max(170.0)).show(egui_glass::frost::menu_contents(|ui| {
            ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                ui.selectable_value(&mut selected, None, &auto);
                for encoding in [
                    encoding_rs::UTF_8,
                    encoding_rs::UTF_16LE,
                    encoding_rs::UTF_16BE,
                    encoding_rs::WINDOWS_1252,
                    encoding_rs::WINDOWS_1250,
                    encoding_rs::WINDOWS_1251,
                    encoding_rs::SHIFT_JIS,
                    encoding_rs::EUC_JP,
                    encoding_rs::GBK,
                    encoding_rs::BIG5,
                    encoding_rs::EUC_KR,
                ] {
                    ui.selectable_value(&mut selected, Some(encoding), encoding.name());
                }
            });
        }));
    });
    selected
}

fn read_text(file: impl Read) -> Result<Content, String> {
    let mut bytes = Vec::new();
    file.take((TEXT_LIMIT as u64).saturating_add(1)).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    let truncated = bytes.len() > TEXT_LIMIT;
    bytes.truncate(TEXT_LIMIT);
    let detected = if let Some((encoding, _)) = Encoding::for_bom(&bytes) {
        encoding
    } else {
        let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
        detector.feed(&bytes, !truncated);
        detector.guess(None, Utf8Detection::Allow)
    };
    let text = detected.decode_with_bom_removal(&bytes).0.into_owned();
    if text.contains('\0') {
        return Err(t(k::mod_info::PREVIEW_BINARY).into());
    }
    Ok(Content::Text { bytes, detected, text, truncated })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[expect(clippy::disallowed_methods, reason = "a fixed offset in each frame, no jump")]
    fn viewport_tracks_the_window_and_scrolls_on_both_axes() {
        let ctx = Context::default();
        let frame = |width, content, offset| {
            let mut result = None;
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 300.0));
            ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                let output = preview_scroll(ui).scroll_offset(offset).show(ui, |ui| {
                    ui.allocate_space(content);
                });
                result = Some((output.inner_rect, output.state.clamped_offset()));
            })
            .drop_without_applying_deltas();
            result.unwrap()
        };
        let small = egui::vec2(55.0, 30.0);
        let large = egui::vec2(1200.0, 900.0);
        let zero = egui::Vec2::ZERO;
        let offset = egui::vec2(100.0, 150.0);
        let (short, _) = frame(480.0, small, zero);
        let (long, scrolled) = frame(480.0, large, offset);
        assert_eq!(short, long);
        assert_eq!(scrolled, offset);
        let (wide, _) = frame(640.0, large, offset);
        assert_eq!(wide.right() - long.right(), 160.0);
        assert_eq!(wide.bottom(), long.bottom());
    }

    #[test]
    fn previews_bgrx_dds_inside_bsa() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Textures.bsa");
        let mut dds = Vec::new();
        dds::header::Header::new_image(2, 2, dds::Format::B8G8R8X8_UNORM).write(&mut dds).unwrap();
        dds.extend([10, 20, 30, 0].repeat(4));
        let len = u32::try_from(dds.len()).unwrap();
        let mut bytes: Vec<u8> = [0x100u32, 18, 1, len, 0, 0].into_iter().flat_map(u32::to_le_bytes).collect();
        bytes.extend(b"a.dds\0");
        bytes.extend([0; 8]);
        bytes.extend(dds);
        std::fs::write(&path, bytes).unwrap();
        let ctx = Context::default();
        let Content::Archive(entries) = load(&ctx, &path).unwrap() else { panic!() };
        let (name, entry) = &entries[0];
        assert!(member_supported(&path, name));
        let Content::Image { texture, .. } = load_member(&ctx, Path::new(name), &path, entry).unwrap() else {
            panic!()
        };
        assert_eq!(texture.resolution(), [2, 2]);
    }

    #[test]
    fn dds_preview_supports_modern_block_formats_and_truncated_files() {
        for format in [dds::Format::BC5_UNORM, dds::Format::BC7_UNORM] {
            let mut data = Vec::new();
            dds::header::Header::new_image(4, 4, format).write(&mut data).unwrap();
            assert!(decode_dds(std::io::Cursor::new(&data)).is_err());
            data.extend([0x40; 16]);
            let (image, _) = decode_dds(std::io::Cursor::new(data)).unwrap();
            assert_eq!((image.width(), image.height()), (4, 4));
        }
    }

    #[test]
    fn preview_editor_has_a_minimap_and_ignores_typed_edits() {
        let ctx = Context::default();
        let path = Path::new("settings.ini.mohidden");
        let id = egui_code_editor::editor_id(("file_preview", path, None::<&str>));
        let original = "[Display]\niSize W=1920\n".repeat(60);
        let mut editor = TextPreview::new(original.clone());
        let mut frame = |events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 320.0))),
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                editor.show(ui, path, false);
            })
            .drop_without_applying_deltas();
        };
        frame(vec![]);
        assert!(ctx.read_response(id.with("minimap")).is_some());
        egui_code_editor::set_cursor(&ctx, id, 0);
        frame(vec![egui::Event::Text("edit".into())]);
        assert_eq!(editor.text, original);
    }

    /// Escape is Vim's while the editor has the keyboard; without Vim it closes the window.
    #[test]
    fn vim_keys_move_in_the_preview_and_quit_closes_it() {
        use egui::{Event, Key};
        for vim in [true, false] {
            let ctx = Context::default();
            let path = PathBuf::from("a.txt");
            let id = egui_code_editor::editor_id(("file_preview", path.as_path(), None::<&str>));
            let mut preview = Preview::start(&ctx, path, |_, _| read_text(&b"one\ntwo\nthree"[..]));
            while preview.result.get().is_none() {
                std::thread::yield_now();
            }
            let mut frame = |events: Vec<Event>| {
                let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0)));
                let mut open = true;
                ctx.run_ui(egui::RawInput { screen_rect, events, ..Default::default() }, |ui| {
                    open = preview.show(ui.ctx(), &mut { vim });
                })
                .drop_without_applying_deltas();
                open
            };
            let key = |key| Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            let text = |text: &str| Event::Text(text.into());
            frame(vec![]);
            egui_code_editor::set_cursor(&ctx, id, 0);
            ctx.memory_mut(|m| m.request_focus(id));
            frame(vec![]);
            frame(vec![]);
            if vim {
                assert!(frame(vec![key(Key::V), text("v")]));
                assert!(frame(vec![key(Key::Escape)]), "leaves Visual mode only");
                assert!(frame(vec![]));
                assert!(ctx.memory(|m| m.has_focus(id)));
                assert!(frame(vec![text(":")]) && frame(vec![key(Key::Q), text("q")]));
                assert!(!frame(vec![key(Key::Enter)]), ":q closes");
            } else {
                assert!(!frame(vec![key(Key::Escape)]));
            }
            let Some(editor) = &preview.editor else { panic!("no editor") };
            assert_eq!(editor.text, "one\ntwo\nthree");
        }
    }

    #[test]
    fn switching_back_to_auto_restores_the_original_preview() {
        let mut editor = TextPreview::new("café".into());
        let bytes = b"caf\xe9";
        editor.set_encoding(Some(encoding_rs::UTF_8), bytes, "café");
        assert_ne!(editor.text, "café");
        editor.set_encoding(None, bytes, "café");
        assert_eq!(editor.text, "café");
    }

    #[test]
    fn previews_a_text_member_from_a_morrowind_archive() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Game.BSA");
        let mut bytes: Vec<u8> = [0x100u32, 18, 1, 5, 0, 0].into_iter().flat_map(u32::to_le_bytes).collect();
        bytes.extend(b"a.txt\0");
        bytes.extend([0; 8]);
        bytes.extend(b"Hello");
        std::fs::write(&path, bytes).unwrap();
        let Content::Archive(entries) = load(&ctx, &path).unwrap() else { panic!() };
        assert_eq!(entries[0].0, "a.txt");
        let Content::Text { text, .. } = load_member(&ctx, Path::new("a.txt"), &path, &entries[0].1).unwrap() else {
            panic!()
        };
        assert_eq!(text, "Hello");
        assert!(member_supported(&path, "textures/test.dds"));
        assert!(!member_supported(&path, "nested.bsa"));
    }

    #[test]
    fn recognizes_the_original_extension_of_hidden_files() {
        assert_eq!(kind(Path::new("config.INI.mohidden")), Some(Kind::Text));
        assert_eq!(kind(Path::new("textures/a.DDS.MOHIDDEN")), Some(Kind::Image(ImageFormat::Dds)));
        assert!(!supported(Path::new("tool.exe.mohidden")));
    }

    #[test]
    fn reads_japanese_ini_files_without_modifying_them() {
        let expected = "[設定]\n名前=月";
        let utf16: Vec<u8> =
            std::iter::once(0xfeff).chain(expected.encode_utf16()).flat_map(u16::to_le_bytes).collect();
        let (sjis, _, _) = encoding_rs::SHIFT_JIS.encode(expected);
        for bytes in [expected.as_bytes(), utf16.as_slice(), sjis.as_ref()] {
            let Content::Text { text, truncated, .. } = read_text(bytes).unwrap() else { panic!() };
            assert_eq!(text, expected);
            assert!(!truncated);
        }
    }

    #[test]
    fn detects_windows_english_punctuation_and_accents() {
        let expected = "Readme – “Install the mod” before launching. It’s a café.";
        let (bytes, _, _) = encoding_rs::WINDOWS_1252.encode(expected);
        let Content::Text { text, detected, .. } = read_text(bytes.as_ref()).unwrap() else { panic!() };
        assert_eq!(detected, encoding_rs::WINDOWS_1252);
        assert_eq!(text, expected);
    }

    #[test]
    fn bounds_text_and_rejects_binary_content() {
        let input = vec![b'a'; TEXT_LIMIT + 50];
        let Content::Text { text, truncated, .. } = read_text(input.as_slice()).unwrap() else { panic!() };
        assert_eq!(text.len(), TEXT_LIMIT);
        assert!(truncated);
        assert!(read_text(&b"abc\0xyz"[..]).is_err());
    }

    #[test]
    fn decodes_hidden_png_at_native_size_and_rejects_bad_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("icon.png.mohidden");
        let ctx = Context::default();
        image::RgbaImage::new(16, 8).save_with_format(&path, ImageFormat::Png).unwrap();
        let Content::Image { texture, .. } = load(&ctx, &path).unwrap() else { panic!() };
        assert_eq!(texture.resolution(), [16, 8]);
        std::fs::write(&path, b"broken").unwrap();
        assert!(load(&ctx, &path).is_err());
    }
}
