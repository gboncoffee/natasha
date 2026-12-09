//! `sw-gui`: the WYSIWYG window of The Software.
//!
//! The window turns input events into key names (see `sw_editor::keys`) and
//! hands them to the editor. It draws the editor's view, provides layout for
//! vertical motion, and shows what the document means: its outline, the
//! documents that link to it, its links that lead nowhere, its tasks.

mod atlas;
mod text;
mod theme;

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, CentralPanel, Color32, Event, Panel, Rect, ScrollArea, Sense, Shape, Stroke, Vec2, pos2};
use sw_editor::keys::key_event_name;
use sw_doc::files::Stamp;
use sw_doc::index::Index;
use sw_doc::{docs, semantics, tangle};
use sw_editor::{Action, BlockKind, Editor, Layout, Markup, Pos, View};
use sw_text::{Align, FamilyId, FontStyle, FontSystem, Span, SpanStyle, TextLayout};
use text::{Look, Text};
use theme::palette;

/// Vertical motion and line bounds from the laid out blocks.
struct GuiLayout<'a> {
    layouts: &'a [Rc<TextLayout>],
}

impl Layout for GuiLayout<'_> {
    fn vertical(&self, _: &View, block: usize, display: usize, delta: i32) -> Option<(usize, usize)> {
        let l = self.layouts.get(block)?;
        if let Some(d) = l.vertical(display, delta) {
            return Some((block, d));
        }
        let x = l.caret(display).0;
        if delta < 0 {
            let prev = self.layouts.get(block.checked_sub(1)?)?;
            Some((block - 1, prev.hit_line(prev.lines.len() - 1, x)))
        } else {
            let next = self.layouts.get(block + 1)?;
            Some((block + 1, next.hit_line(0, x)))
        }
    }

    fn row_bounds(&self, _: &View, block: usize, display: usize) -> Option<(usize, usize)> {
        Some(self.layouts.get(block)?.row_bounds(display))
    }
}

/// Where a click on none of the blocks lands, from their rectangles (in
/// order, one under the other).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Landing {
    /// Beside the column of the text: nowhere.
    Outside,
    /// Above or between blocks: on the nearest one.
    Block(usize),
    /// Below the last block: the end of the text.
    End,
}

fn landing(rects: &[Rect], p: egui::Pos2) -> Landing {
    let (Some(first), Some(last)) = (rects.first(), rects.last()) else { return Landing::Outside };
    if p.x < first.min.x || p.x > first.max.x {
        return Landing::Outside;
    }
    if p.y >= last.max.y {
        return Landing::End;
    }
    let distance = |r: &Rect| if p.y < r.min.y { r.min.y - p.y } else { (p.y - r.max.y).max(0.0) };
    let nearest = (0..rects.len()).min_by(|&a, &b| distance(&rects[a]).total_cmp(&distance(&rects[b])));
    nearest.map_or(Landing::Outside, Landing::Block)
}

/// A mouse drag in progress: the button (named like clicks), where it
/// started and where it was last reported, as `(block, display)`.
type Drag = (String, (usize, usize), (usize, usize));

struct App {
    editor: Editor,
    /// Fonts and glyphs of the document and of the window's own text.
    text: Text,
    /// Layouts of the last frame, one per view block.
    layouts: Vec<Rc<TextLayout>>,
    /// Layouts by block content, width and scale, reused across frames.
    cache: HashMap<u64, Rc<TextLayout>>,
    last_cursor: Option<Pos>,
    drag: Option<Drag>,
    /// Height of the box of the prompt at its tallest, while one is asked.
    prompt_height: f32,
    /// The documents of `~/sw`, for backlinks; and when they were last read.
    index: Index,
    indexed: Instant,
    /// The pictures of the document's images, by their files.
    pictures: HashMap<PathBuf, Picture>,
    /// The window's title, as last set.
    title: String,
}

/// The window's title: the program's name and the document's.
fn window_title(editor: &Editor) -> String {
    format!("The Software \u{2014} {}", editor.short_name())
}

/// The picture of an image, as read from its file when it was as `stamp`
/// says: a texture and its size in pixels (`None`: the file does not read
/// as one).
struct Picture {
    stamp: Option<Stamp>,
    texture: Option<(egui::TextureHandle, Vec2)>,
}

/// The largest side of a picture's texture, in pixels: larger pictures are
/// scaled down.
const MAX_TEXTURE: u32 = 2048;

/// The tallest an image shows, in points.
const MAX_IMAGE_HEIGHT: f32 = 480.0;

/// Space under an image.
const IMAGE_SPACE: f32 = 8.0;

/// Height of the line shown for an image whose file does not read.
const MISSING_IMAGE_HEIGHT: f32 = 16.0;

/// Reads the picture of an image's file, at most `MAX_TEXTURE` pixels a side.
fn read_picture(path: &Path) -> Result<egui::ColorImage, String> {
    let img = image::ImageReader::open(path).map_err(|e| e.to_string())?.with_guessed_format().map_err(|e| e.to_string())?;
    let img = img.decode().map_err(|e| e.to_string())?;
    let img = if img.width() > MAX_TEXTURE || img.height() > MAX_TEXTURE { img.thumbnail(MAX_TEXTURE, MAX_TEXTURE) } else { img };
    let rgba = img.to_rgba8();
    Ok(egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()))
}

/// The size an image shows at, in points, from its size in pixels: as
/// large as it is, at most `width` wide and `MAX_IMAGE_HEIGHT` tall.
fn fit(pixels: Vec2, ppp: f32, width: f32) -> Vec2 {
    let natural = pixels / ppp;
    if natural.x <= 0.0 || natural.y <= 0.0 {
        return Vec2::ZERO;
    }
    natural * (width / natural.x).min(MAX_IMAGE_HEIGHT / natural.y).min(1.0)
}

const MAX_WIDTH: f32 = 760.0;

/// Space between two paragraphs (lines of text).
const PARAGRAPH_SPACE: f32 = 8.0;

/// How far a verse is set in from the left.
const VERSE_INDENT: f32 = 24.0;

/// How far a quote is set in from the left (a verse in it, further), and
/// where the bar on its left is, and how wide.
const QUOTE_INDENT: f32 = 20.0;
const QUOTE_BAR: (f32, f32) = (4.0, 3.0);

/// Width kept on the right of a scanned verse for the counts of syllables
/// of its lines.
const COUNT_GUTTER: f32 = 28.0;

/// Height of the gap before or after a block of code (see `BlockKind::Gap`),
/// with the space around it as wide as between two other blocks.
const GAP: f32 = 10.0;

/// Size of a block's text in points, and whether it is monospace.
fn block_font(kind: BlockKind) -> (f32, bool) {
    match kind {
        BlockKind::Source | BlockKind::Pre { .. } => (11.0, true),
        BlockKind::Error => (10.5, false),
        BlockKind::Paragraph | BlockKind::Quote | BlockKind::Verse { .. } | BlockKind::Gap => (12.0, false),
        BlockKind::Line(Markup::Heading(level, _), _) => (
            match level {
                1 => 24.0,
                2 => 19.0,
                3 => 15.0,
                _ => 13.0,
            },
            false,
        ),
        BlockKind::Line(..) => (12.0, false),
    }
}

/// What a block with no text shows, so that it is still seen: the name of
/// what it is (a verse, a block of code, a title). Lines without text are
/// shown by a bullet, a number or a box, and paragraphs are empty lines.
fn placeholder(kind: BlockKind, text: &str) -> Option<&'static str> {
    if !text.chars().all(|c| c == '\n') {
        return None;
    }
    match kind {
        BlockKind::Verse { .. } => Some("verse"),
        BlockKind::Pre { .. } => Some("code"),
        BlockKind::Line(Markup::Heading(..), _) => Some("title"),
        _ => None,
    }
}

/// Name (like a key: `"Shift+Left"`) and click count of a click on a widget.
fn click_of(response: &egui::Response, modifiers: egui::Modifiers) -> Option<(String, u32)> {
    for (button, name) in [
        (egui::PointerButton::Primary, "Left"),
        (egui::PointerButton::Secondary, "Right"),
        (egui::PointerButton::Middle, "Middle"),
    ] {
        if response.clicked_by(button) {
            let count = if response.triple_clicked_by(button) {
                3
            } else if response.double_clicked_by(button) {
                2
            } else {
                1
            };
            let ctrl = modifiers.ctrl || modifiers.mac_cmd;
            return key_event_name(name, ctrl, modifiers.alt, modifiers.shift).map(|n| (n, count));
        }
    }
    None
}

fn rgba(c: Color32) -> [u8; 4] {
    c.to_srgba_unmultiplied()
}

impl App {
    fn handle_input(&mut self, ctx: &egui::Context) {
        // Keys are the document's: Tab and the arrows do not move egui's
        // keyboard focus to the window's widgets (the menu bar), where
        // Enter would then press them.
        ctx.memory_mut(|m| {
            m.move_focus(egui::FocusDirection::None);
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        let events = ctx.input(|i| i.events.clone());
        // Pasting inserts what the system's clipboard has.
        for ev in &events {
            if let Event::Paste(t) = ev {
                self.editor.clipboard = t.clone();
            }
        }
        let layout = GuiLayout { layouts: &self.layouts };
        let mut fired = vec![];
        for ev in events {
            match ev {
                Event::Text(t) => {
                    let mods = ctx.input(|i| i.modifiers);
                    if mods.ctrl || mods.alt || mods.mac_cmd {
                        continue;
                    }
                    for c in t.chars() {
                        self.editor.key(&c.to_string(), &layout);
                    }
                }
                Event::Key { key, pressed: true, modifiers, .. } => {
                    let ctrl = modifiers.ctrl || modifiers.mac_cmd;
                    if let Some(name) = key_event_name(key.name(), ctrl, modifiers.alt, modifiers.shift) {
                        self.editor.key(&name, &layout);
                        fired.push(name);
                    }
                }
                // Some platforms report these shortcuts only as clipboard events.
                Event::Copy | Event::Cut | Event::Paste(_) => {
                    let name = match ev {
                        Event::Copy => "Ctrl+C",
                        Event::Cut => "Ctrl+X",
                        _ => "Ctrl+V",
                    };
                    if !fired.iter().any(|f| f == name) {
                        self.editor.key(name, &layout);
                    }
                }
                _ => {}
            }
        }
    }

    /// Lays out a block (in physical pixels), reusing last frame's layout
    /// when nothing changed.
    fn layout_block(&mut self, view: &View, index: usize, width_px: f32, ppp: f32, next: &mut HashMap<u64, Rc<TextLayout>>) -> Rc<TextLayout> {
        let block = &view.blocks[index];
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (block.kind, width_px.to_bits(), ppp.to_bits()).hash(&mut h);
        for run in &block.runs {
            (&run.text, &run.style).hash(&mut h);
        }
        let key = h.finish();
        if let Some(l) = self.cache.get(&key).or_else(|| next.get(&key)) {
            let l = l.clone();
            next.insert(key, l.clone());
            return l;
        }
        let (points, mono) = block_font(block.kind);
        let size = self.text.fonts.px(points, ppp);
        let base_family = if mono { FamilyId::MONO } else { FamilyId::SANS };
        let base_color = match block.kind {
            BlockKind::Error => palette::RED,
            _ => palette::FOREGROUND,
        };
        // Prose is justified: paragraphs (of a quote too), titles and list
        // items (a verse is not: its lines are on the left, as they break).
        // The spaces of the markers shown (after a bullet, a number, a box)
        // do not stretch, nor break the line: they keep the marker with its
        // text.
        let prose = matches!(block.kind, BlockKind::Paragraph | BlockKind::Quote | BlockKind::Line(..));
        let texts: Vec<String> =
            block.runs.iter().map(|run| if run.style.marker { run.text.replace(' ', "\u{a0}") } else { run.text.clone() }).collect();
        let spans: Vec<Span> = block
            .runs
            .iter()
            .zip(&texts)
            .map(|(run, text)| {
                let s = &run.style;
                let code = mono || s.code;
                let family = if code { FamilyId::MONO } else { base_family };
                let size = if code && !mono { (size * 0.85).round() } else { size };
                let mut style = SpanStyle {
                    font: FontStyle { family, bold: s.bold, italic: s.italic },
                    size,
                    color: rgba(base_color),
                    background: None,
                    underline: s.underline,
                    strike: false,
                };
                // Code in the text: colored, on a lifted background.
                if s.code && matches!(block.kind, BlockKind::Paragraph | BlockKind::Quote | BlockKind::Line(..) | BlockKind::Verse { .. }) {
                    style.color = rgba(palette::ORANGE);
                    style.background = Some(rgba(palette::SURFACE));
                }
                // A stressed syllable of a verse (code and links keep their colors).
                if s.stress && !s.code && !s.link {
                    style.color = rgba(palette::YELLOW);
                }
                // What describes an image.
                if s.image {
                    style.color = rgba(palette::PURPLE);
                    style.font.italic = true;
                }
                if s.marker {
                    style.color = rgba(palette::COMMENT);
                }
                if s.link {
                    style.color = rgba(palette::AQUA);
                }
                Span { text, style }
            })
            .collect();
        let spans = if spans.is_empty() {
            let font = FontStyle { family: base_family, bold: false, italic: false };
            let style = SpanStyle { font, size, color: rgba(base_color), background: None, underline: false, strike: false };
            vec![Span { text: "", style }]
        } else {
            spans
        };
        let align = if prose { Align::Justify } else { Align::Left };
        let layout = Rc::new(TextLayout::aligned(&mut self.text.fonts, &spans, width_px, align));
        next.insert(key, layout.clone());
        layout
    }

    /// The picture of the image at `path`, read again when its file
    /// changes: its texture and its size in pixels (`None`: it does not read).
    fn picture(&mut self, ctx: &egui::Context, path: &Path) -> Option<(egui::TextureId, Vec2)> {
        let stamp = Stamp::of(path);
        if self.pictures.get(path).is_none_or(|p| p.stamp != stamp) {
            let texture = read_picture(path).ok().map(|img| {
                let size = Vec2::new(img.resolution()[0] as f32, img.resolution()[1] as f32);
                (ctx.load_texture(path.display().to_string(), img, egui::TextureOptions::LINEAR), size)
            });
            self.pictures.insert(path.to_path_buf(), Picture { stamp, texture });
        }
        self.pictures[path].texture.as_ref().map(|(t, size)| (t.id(), *size))
    }

    fn document(&mut self, ui: &mut egui::Ui) {
        let view = self.editor.view().clone();
        // Where the paths of images are relative to, and the pictures shown.
        let base = self.editor.base_dir();
        let mut shown = HashSet::new();
        let width = ui.available_width().min(MAX_WIDTH);
        let ppp = ui.ctx().pixels_per_point();
        let cursor = self.editor.cursor_location();
        let cursor_moved = self.editor.cursor() != self.last_cursor;
        self.last_cursor = self.editor.cursor();
        let carets: Vec<(usize, usize)> = self.editor.selections().iter().filter_map(|s| self.editor.location(s.head)).collect();
        let selected = self.editor.selected_ranges();
        let modifiers = ui.input(|i| i.modifiers);
        let mut layouts = Vec::with_capacity(view.blocks.len());
        let mut next_cache = HashMap::new();
        let mut clicked = None;
        let mut drag_started = None;
        // Each block's rectangle and the origin of its text.
        let mut placed: Vec<(Rect, egui::Pos2)> = vec![];
        // Where the suggestions of the main cursor show: below its caret.
        let mut popup_at = None;
        // Clicks that land on no block: on the nearest one, at the end of
        // the text or outside of it (see `landing`).
        let outside = ui.interact(ui.clip_rect(), ui.scope_id().with("outside"), Sense::click());
        // Whole physical pixels: glyphs must land on the pixel grid.
        let snap = |v: f32| (v * ppp).round() / ppp;
        for (i, block) in view.blocks.iter().enumerate() {
            let pad = if matches!(block.kind, BlockKind::Source | BlockKind::Pre { .. }) { 8.0 } else { 0.0 };
            let quoted = matches!(block.kind, BlockKind::Quote | BlockKind::Verse { quote: true });
            let indent = if quoted { QUOTE_INDENT } else { 0.0 } + if matches!(block.kind, BlockKind::Verse { .. }) { VERSE_INDENT } else { 0.0 };
            let gutter = if block.counts.is_empty() { 0.0 } else { COUNT_GUTTER };
            let layout = self.layout_block(&view, i, ((width - 2.0 * pad - indent - gutter) * ppp).floor(), ppp, &mut next_cache);
            let gap = block.kind == BlockKind::Gap;
            // Its images, above its text (one whose file does not read, as
            // a line saying so).
            let pictures: Vec<(Option<egui::TextureId>, Vec2, sw_doc::Name, sw_doc::Name)> = block
                .images
                .iter()
                .map(|&(src, tags)| {
                    let path = docs::image_path(&src.get(), &base);
                    let picture = self.picture(ui.ctx(), &path);
                    shown.insert(path);
                    match picture {
                        Some((id, pixels)) => (Some(id), fit(pixels, ppp, width - 2.0 * pad - indent), src, tags),
                        None => (None, Vec2::new(0.0, MISSING_IMAGE_HEIGHT), src, tags),
                    }
                })
                .collect();
            let above: f32 = pictures.iter().map(|(_, size, ..)| size.y.ceil() + IMAGE_SPACE).sum();
            let size = match gap {
                true => Vec2::new(0.0, GAP),
                false => Vec2::new(layout.width / ppp + indent, layout.height / ppp + above) + Vec2::splat(2.0 * pad),
            };
            let (rect, response) = ui.allocate_exact_size(Vec2::new(width.max(size.x), size.y.ceil()), Sense::click_and_drag());
            let origin = pos2(snap(rect.min.x + pad + indent), snap(rect.min.y + pad + above));
            placed.push((rect, origin));
            if response.drag_started_by(egui::PointerButton::Primary)
                && let Some(p) = response.interact_pointer_pos()
            {
                let local = (p - origin) * ppp;
                let ctrl = modifiers.ctrl || modifiers.mac_cmd;
                if let Some(name) = key_event_name("Left", ctrl, modifiers.alt, modifiers.shift) {
                    let at = (i, layout.hit(local.x, local.y));
                    drag_started = Some((name, at, at));
                }
            }
            // The items of a list are on lines one after the other.
            let is_item = |k: BlockKind| {
                matches!(k, BlockKind::Line(Markup::Bullet { .. } | Markup::Numbered { .. } | Markup::Check { .. }, _))
            };
            let next = view.blocks.get(i + 1).map(|b| b.kind);
            let near_gap = gap || next == Some(BlockKind::Gap);
            // The space after a block (the window's style puts none between widgets).
            let space = match block.kind {
                _ if near_gap => 5.0,
                k if is_item(k) && next.is_some_and(is_item) => 4.0,
                BlockKind::Paragraph if next == Some(BlockKind::Paragraph) => PARAGRAPH_SPACE,
                BlockKind::Quote if next == Some(BlockKind::Quote) => PARAGRAPH_SPACE,
                _ => 16.0,
            };
            let painter = ui.painter();
            if quoted {
                // The bar on the left of a quote, across the space to the
                // next block of it.
                let down = if next.is_some_and(|k| matches!(k, BlockKind::Quote | BlockKind::Verse { quote: true })) { space } else { 0.0 };
                let (x, w) = QUOTE_BAR;
                let bar = Rect::from_min_max(pos2(snap(rect.min.x + x), rect.min.y), pos2(snap(rect.min.x + x + w), rect.max.y + down));
                painter.rect_filled(bar, 0.0, palette::COMMENT);
            }
            // A title's tags, on its right, as org-mode shows them.
            if let BlockKind::Line(Markup::Heading(_, tags), _) = block.kind
                && ui.is_rect_visible(rect)
            {
                let shown = sw_doc::tags::shown(&tags.get());
                if !shown.is_empty() {
                    let look = Look::new(palette::COMMENT).mono().points(theme::LABEL_POINTS);
                    self.text.paint_at(painter, rect.right_center(), Align2::RIGHT_CENTER, &[(&shown, look)]);
                }
            }
            if block.kind == BlockKind::Source {
                painter.rect_filled(rect, 4.0, palette::SURFACE);
                painter.rect_stroke(rect, 4.0, Stroke::new(1.0, palette::SELECTION), egui::StrokeKind::Inside);
            }
            if let BlockKind::Pre { lang, tangle, tags } = block.kind {
                painter.rect_filled(rect, 4.0, palette::SURFACE);
                // Its language, as the document gives it, the file it is
                // tangled to and its tags.
                let (lang, file) = tangle::effective(&self.editor.doc.meta, &lang.get(), &tangle.get());
                let label = match file {
                    Some(f) if lang.is_empty() => format!("\u{2192} {f}"),
                    Some(f) => format!("{lang} \u{2192} {f}"),
                    None => lang,
                };
                let label = [label, sw_doc::tags::shown(&tags.get())].into_iter().filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
                if !label.is_empty() && ui.is_rect_visible(rect) {
                    let look = Look::new(palette::COMMENT).mono().points(theme::LABEL_POINTS);
                    self.text.paint_at(painter, rect.right_top() + Vec2::new(-6.0, 4.0), Align2::RIGHT_TOP, &[(&label, look)]);
                }
            }
            if ui.is_rect_visible(rect) {
                // The images, in the middle of the column, one under the other.
                let mut y = rect.min.y + pad;
                for (id, size, src, tags) in &pictures {
                    match id {
                        Some(id) => {
                            let r = Rect::from_min_size(pos2(snap(rect.center().x - size.x / 2.0), snap(y)), *size);
                            painter.image(*id, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                        }
                        None => {
                            let look = Look::new(palette::COMMENT);
                            self.text.paint_at(painter, pos2(rect.min.x + pad + indent, y), Align2::LEFT_TOP, &[(&format!("no image {src}"), look)]);
                        }
                    }
                    // Its tags, on the right, as a title's.
                    let shown = sw_doc::tags::shown(&tags.get());
                    if !shown.is_empty() {
                        let look = Look::new(palette::COMMENT).mono().points(theme::LABEL_POINTS);
                        self.text.paint_at(painter, pos2(rect.max.x - pad, y), Align2::RIGHT_TOP, &[(&shown, look)]);
                    }
                    y += size.y.ceil() + IMAGE_SPACE;
                }
                for bg in &layout.backgrounds {
                    let [x0, y0, x1, y1] = bg.rect;
                    let r = Rect::from_min_max(pos2(x0 / ppp, y0 / ppp), pos2(x1 / ppp, y1 / ppp)).translate(origin.to_vec2());
                    let [r_, g, b, a] = bg.color;
                    painter.rect_filled(r.expand2(Vec2::new(1.0, 0.0)), 2.0, Color32::from_rgba_unmultiplied(r_, g, b, a));
                }
                for &(_, from, to) in selected.iter().filter(|r| r.0 == i) {
                    for [x0, y0, x1, y1] in layout.range_rects(from, to) {
                        let r = Rect::from_min_max(pos2(x0 / ppp, y0 / ppp), pos2(x1 / ppp, y1 / ppp)).translate(origin.to_vec2());
                        painter.rect_filled(r, 0.0, palette::SELECTION);
                    }
                }
                let mesh = self.text.atlas.mesh(&self.text.fonts, ui.ctx(), &layout, origin, ppp);
                ui.painter().add(Shape::mesh(mesh));
                if let Some(name) = placeholder(block.kind, &block.text()) {
                    let (points, mono) = block_font(block.kind);
                    let look = Look::new(palette::COMMENT).points(points);
                    self.text.paint_at(painter, origin, Align2::LEFT_TOP, &[(name, if mono { look.mono() } else { look })]);
                }
                // The counts of syllables of a verse, in a column on its right,
                // each on the row where its line ends.
                for &(d, n) in &block.counts {
                    let (_, top, _) = layout.caret(d);
                    let look = Look::new(palette::COMMENT).points(block_font(block.kind).0);
                    self.text.paint_at(painter, pos2(rect.right(), origin.y + top / ppp), Align2::RIGHT_TOP, &[(&n.to_string(), look)]);
                }
                for d in &layout.decorations {
                    let [x0, y0, x1, y1] = d.rect;
                    let r = Rect::from_min_max(pos2(x0 / ppp, y0 / ppp), pos2(x1 / ppp, y1 / ppp)).translate(origin.to_vec2());
                    let [r_, g, b, a] = d.color;
                    ui.painter().rect_filled(r, 0.0, Color32::from_rgba_unmultiplied(r_, g, b, a));
                }
            }
            for &(b, d) in &carets {
                if b != i {
                    continue;
                }
                let primary = cursor == Some((b, d));
                let caret = if gap {
                    // Between the block of code and what is around it: a line across the gap.
                    Rect::from_min_size(pos2(snap(rect.min.x), snap(rect.center().y - 1.0)), Vec2::new(24.0, 2.0))
                } else {
                    let (x, top, h) = layout.caret(d);
                    let min = origin + Vec2::new(x / ppp, top / ppp);
                    Rect::from_min_size(pos2(snap(min.x), min.y), Vec2::new(1.5, h / ppp))
                };
                ui.painter().rect_filled(caret, 0.0, palette::FOREGROUND);
                if primary {
                    popup_at = Some(caret.left_bottom() + Vec2::new(0.0, 4.0));
                }
                if primary && cursor_moved {
                    ui.scroll_to_rect(caret.expand(24.0), None);
                }
            }
            if let Some((name, count)) = click_of(&response, modifiers)
                && let Some(p) = response.interact_pointer_pos()
            {
                let local = (p - origin) * ppp;
                clicked = Some((name, count, i, layout.hit(local.x, local.y)));
            }
            ui.add_space(space);
            layouts.push(layout);
        }
        if let Some(at) = popup_at {
            self.suggestions(ui.ctx(), at);
        }
        // The pictures of images no longer shown go.
        self.pictures.retain(|p, _| shown.contains(p));
        self.cache = next_cache;
        self.layouts = layouts;
        if drag_started.is_some() {
            self.drag = drag_started;
        }
        // While the button is held, the drag follows the pointer over the blocks.
        let (down, pointer) = ui.input(|i| (i.pointer.primary_down(), i.pointer.interact_pos()));
        if !down {
            self.drag = None;
        }
        let mut dragged = None;
        if let (Some((name, from, last)), Some(p)) = (self.drag.as_mut(), pointer)
            && !placed.is_empty()
        {
            let i = placed.iter().position(|(r, _)| p.y < r.max.y).unwrap_or(placed.len() - 1);
            let (rect, origin) = placed[i];
            let local = (pos2(p.x, p.y.clamp(rect.min.y, rect.max.y - 1.0)) - origin) * ppp;
            let to = (i, self.layouts[i].hit(local.x, local.y));
            if to != *last {
                *last = to;
                dragged = Some((name.clone(), *from, to));
            }
        }
        let layout = GuiLayout { layouts: &self.layouts };
        if let Some((name, from, to)) = dragged {
            self.editor.drag(&name, from, to, &layout);
            return;
        }
        if let Some((name, count, b, d)) = clicked {
            self.editor.pointer(&name, count, b, d, &layout);
        } else if let Some((name, count)) = click_of(&outside, modifiers)
            && let Some(p) = outside.interact_pointer_pos()
        {
            let rects: Vec<Rect> = placed.iter().map(|(r, _)| *r).collect();
            match landing(&rects, p) {
                Landing::Block(i) => {
                    let (rect, origin) = placed[i];
                    let local = (pos2(p.x, p.y.clamp(rect.min.y, rect.max.y - 1.0)) - origin) * ppp;
                    self.editor.pointer_near(&name, count, i, self.layouts[i].hit(local.x, local.y), &layout);
                }
                Landing::End => {
                    self.editor.pointer_end(&name, &layout);
                }
                Landing::Outside => {
                    self.editor.pointer_outside(&name, count, &layout);
                }
            }
        }
    }
}

impl App {
    /// The expansions offered for what is typed at the main cursor, the
    /// selected one highlighted.
    fn suggestions(&mut self, ctx: &egui::Context, at: egui::Pos2) {
        let suggestions = self.editor.suggestions();
        if suggestions.is_empty() {
            return;
        }
        let selected = self.editor.suggestion_index().min(suggestions.len() - 1);
        egui::Area::new(egui::Id::unique("suggestions")).fixed_pos(at).order(egui::Order::Foreground).fade_in(false).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                let rows: Vec<Vec<(String, Look)>> = suggestions
                    .iter()
                    .enumerate()
                    .map(|(i, e)| {
                        let color = if i == selected { palette::FOREGROUND } else { palette::COMMENT };
                        vec![(format!("\\{}   {}", e.name, e.kind), Look::new(color).mono())]
                    })
                    .collect();
                self.text.list(ui, &rows, Some(selected));
            });
        });
    }
}

impl App {
    /// What the line asked for can be: a few of its matches around the
    /// selected one, the characters matched highlighted.
    fn matches(text: &mut Text, ui: &mut egui::Ui, p: &sw_editor::Prompt) {
        const SHOWN: usize = 8;
        let n = p.matches.len();
        let first = p.selected.saturating_sub(SHOWN - 1).min(n.saturating_sub(SHOWN));
        let mut rows = vec![];
        for (i, m) in p.matches.iter().enumerate().skip(first).take(SHOWN) {
            let selected = i == p.selected;
            // Runs of the characters matched, and of the others.
            let mut runs: Vec<(String, Look)> = vec![];
            let push = |runs: &mut Vec<(String, Look)>, text: &str, positions: &[usize], mono: bool| {
                for (j, c) in text.chars().enumerate() {
                    let color = match (positions.contains(&j), selected) {
                        (true, _) => palette::YELLOW,
                        (false, true) => palette::FOREGROUND,
                        (false, false) => palette::COMMENT,
                    };
                    match runs.last_mut() {
                        Some((run, l)) if l.color == color && l.mono == mono => run.push(c),
                        _ => runs.push((c.to_string(), if mono { Look::new(color).mono() } else { Look::new(color) })),
                    }
                }
            };
            push(&mut runs, &m.text, &m.positions, true);
            // A document shows its title.
            if let Some(title) = &m.detail {
                runs.push(("   ".into(), Look::new(palette::COMMENT)));
                push(&mut runs, title, &m.detail_positions, false);
            }
            // A command shows its key and what it does.
            let about = (p.kind == sw_editor::PromptKind::Command)
                .then(|| sw_editor::keys::COMMANDS.iter().find(|(c, _, _)| *c == m.text))
                .flatten();
            if let Some((_, key, what)) = about {
                let key = if key.is_empty() { String::new() } else { format!("{key}  ") };
                runs.push((format!("   {key}{what}"), Look::new(palette::COMMENT)));
            }
            rows.push(runs);
        }
        text.list(ui, &rows, p.selected.checked_sub(first));
        if n > SHOWN {
            text.label(ui, &[(&format!("{} of {n}", p.selected + 1), Look::new(palette::COMMENT))]);
        }
    }
}

impl App {
    /// The menu bar: every menu of `keys::MENUS`, each item with its key.
    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        use sw_editor::keys::{MENUS, command, command_key};
        let mut chosen = None;
        let ctx = ui.ctx().clone();
        let text = &mut self.text;
        Panel::top("menu").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                for (title, items) in MENUS {
                    ui.menu_button(text.atom(&ctx, title, Look::new(palette::FOREGROUND)), |ui| {
                        // Items are things to click: a little taller than a line.
                        ui.spacing_mut().interact_size.y = theme::MENU_ITEM_HEIGHT;
                        for (label, name) in *items {
                            if label.is_empty() {
                                ui.separator();
                                continue;
                            }
                            let mut button = egui::Button::new(text.atom(&ctx, label, Look::new(palette::FOREGROUND)));
                            if let Some(key) = command_key(name) {
                                button = button.shortcut_text(text.atom(&ctx, key, Look::new(palette::COMMENT)));
                            }
                            if ui.add(button).clicked() {
                                chosen = command(name);
                            }
                        }
                    });
                }
            });
        });
        if let Some(action) = chosen {
            self.editor.run(&action, &GuiLayout { layouts: &self.layouts });
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.window(ui);
        // The document shown may have changed (a link followed, back, renamed).
        let title = window_title(&self.editor);
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        if let Some(url) = self.editor.open_url.take() {
            ctx.open_url(egui::OpenUrl::new_tab(url));
        }
        if self.editor.quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl App {
    /// Draws the window of the current pane and handles its input.
    fn window(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.handle_input(&ctx);
        self.menu_bar(ui);

        match &self.editor.prompt {
            Some(p) => {
                // The line asked for, with its caret, and what it can be, in a
                // box in the middle of the window. Its top stays where the
                // box centers the most it held, so the line does not move as
                // the matches change.
                let text = &mut self.text;
                let window = ctx.content_rect();
                let width = theme::PROMPT_WIDTH.min(window.width() - 32.0);
                let top = window.center().y - self.prompt_height / 2.0;
                let shown = egui::Area::new(egui::Id::unique("prompt"))
                    .order(egui::Order::Foreground)
                    .fade_in(false)
                    .pivot(Align2::CENTER_TOP)
                    .fixed_pos(pos2(window.center().x, top))
                    .show(&ctx, |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.set_width(width);
                            let (before, after) = p.text.split_at(p.cursor);
                            let line = format!("{before}\u{258F}{after}");
                            text.label(ui, &[(p.question(), Look::new(palette::YELLOW)), (&line, Look::new(palette::FOREGROUND).mono())]);
                            if !p.matches.is_empty() {
                                ui.separator();
                                Self::matches(text, ui, p);
                            }
                        });
                    });
                // A box taller than before (first shown, or holding more)
                // is laid out again at once, so it never shows misplaced.
                let height = shown.response.rect.height();
                if height > self.prompt_height {
                    self.prompt_height = height;
                    ctx.request_discard("the prompt's box grew");
                }
            }
            None => self.prompt_height = 0.0,
        }

        Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                let text = &mut self.text;
                let mut label = |ui: &mut egui::Ui, s: &str, color| text.label(ui, &[(s, Look::new(color))]);
                let name = self.editor.short_name();
                let mark = if self.editor.modified() { " \u{25CF}" } else { "" };
                label(ui, &format!("{name}{mark}"), palette::FOREGROUND);
                let doc = &self.editor.doc;
                let mut dates = vec![];
                if let Some(t) = doc.meta("creation") {
                    dates.push(format!("created {}", docs::short_time(t)));
                }
                if let Some(t) = doc.meta("modification") {
                    dates.push(format!("modified {}", docs::short_time(t)));
                }
                if !dates.is_empty() {
                    label(ui, &dates.join(" · "), palette::COMMENT);
                }
                // The document's tags.
                let tags = sw_doc::tags::shown(doc.meta(sw_doc::tags::META).unwrap_or_default());
                if !tags.is_empty() {
                    label(ui, &tags, palette::COMMENT);
                }
                let summary = semantics::summary(&doc.text);
                let mut counts = vec![format!("{} words", summary.words)];
                if summary.tasks > 0 {
                    counts.push(format!("{}/{} done", summary.done, summary.tasks));
                }
                label(ui, &counts.join(" · "), palette::COMMENT);
                let depth = self.editor.depth();
                if depth > 0 {
                    label(ui, &format!("(visited, {depth} to return to)"), palette::COMMENT);
                }
                if self.editor.source.is_some() {
                    label(ui, "editing markup", palette::YELLOW);
                }
                if !self.editor.status.is_empty() {
                    label(ui, &self.editor.status, palette::AQUA);
                }
            });
        });

        if self.editor.panel {
            self.panel(ui);
        }

        // The document, on the text's background, between the window's parts.
        let frame = egui::Frame::central_panel(ui.style()).fill(palette::BACKGROUND);
        CentralPanel::default().frame(frame).show(ui, |ui| {
            ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
                ui.add_space(16.0);
                // A column in the middle of the window.
                ui.vertical_centered(|ui| self.document(ui));
                if self.editor.view().blocks.is_empty() {
                    let at = ui.max_rect().center_top() + Vec2::new(0.0, 40.0);
                    self.text.paint_at(ui.painter(), at, Align2::CENTER_TOP, &[("empty document", Look::new(palette::COMMENT).points(12.0))]);
                }
            });
        });

        self.text.end_frame(&ctx);
        if std::mem::take(&mut self.editor.copied) {
            ctx.copy_text(self.editor.clipboard.clone());
        }
        if self.editor.panel {
            // Other documents change on disk: the backlinks follow.
            ctx.request_repaint_after(Duration::from_secs(2));
        }
    }

    /// The panel of what the document means: its outline, the documents
    /// linking to it, its links leading nowhere, its tasks not done.
    fn panel(&mut self, ui: &mut egui::Ui) {
        // Another document: the documents it makes known with it.
        if self.index.set_current(self.editor.name.as_deref()) || self.indexed.elapsed() > Duration::from_secs(2) {
            self.index.refresh();
            self.indexed = Instant::now();
        }
        let source = &self.editor.doc.text;
        let text = &mut self.text;
        let mut go = None;
        let heading = |text: &mut Text, ui: &mut egui::Ui, s: &str| {
            ui.add_space(8.0);
            text.label(ui, &[(s, Look::new(palette::YELLOW))]);
        };
        let note = |text: &mut Text, ui: &mut egui::Ui, s: &str| {
            text.label(ui, &[(s, Look::new(palette::COMMENT))]);
        };
        Panel::left("meaning").resizable(true).default_size(220.0).show(ui, |ui| {
            ScrollArea::vertical().show(ui, |ui| {
                heading(text, ui, "Outline");
                let outline = semantics::outline(source);
                if outline.is_empty() {
                    note(text, ui, "no titles");
                }
                for h in &outline {
                    ui.horizontal(|ui| {
                        ui.add_space(12.0 * (h.level.saturating_sub(1)) as f32);
                        if text.link(ui, &h.text).clicked() {
                            go = Some(format!("#{}", h.slug));
                        }
                    });
                }
                let tasks: Vec<_> = semantics::tasks(source).into_iter().filter(|t| !t.done).collect();
                if !tasks.is_empty() {
                    heading(text, ui, "To do");
                    for t in &tasks {
                        if text.link(ui, &format!("\u{2610} {}", t.text)).clicked() {
                            go = Some(format!("@{}", t.line));
                        }
                    }
                }
                if let Some(path) = self.editor.name.clone() {
                    heading(text, ui, "Linked from");
                    let back = self.index.backlinks(&path);
                    if back.is_empty() {
                        note(text, ui, "no document links here");
                    }
                    for (entry, link) in back {
                        let target = if path_is_name(&entry.name) { entry.name.clone() } else { entry.path.display().to_string() };
                        if text.link(ui, &format!("{} \u{2014} {}", entry.name, link.text)).clicked() {
                            go = Some(format!("{target}@{}", link.line));
                        }
                    }
                    let broken: Vec<_> = semantics::links(source).into_iter().filter_map(|l| self.index.check(&path, &l).map(|b| (l, b))).collect();
                    if !broken.is_empty() {
                        heading(text, ui, "Leading nowhere");
                        for (l, why) in broken {
                            if text.link(ui, &format!("{} \u{2192} {} ({why})", l.text, l.target)).clicked() {
                                go = Some(format!("@{}", l.line));
                            }
                        }
                    }
                }
            });
        });
        if let Some(target) = go {
            let layout = GuiLayout { layouts: &self.layouts };
            self.editor.run(&Action::Goto(target), &layout);
        }
    }
}

/// Whether a document's name is a name of `~/sw` (not a path).
fn path_is_name(name: &str) -> bool {
    !name.starts_with('/')
}

/// Without arguments, opens the window; with them, runs the command they
/// name (see `sw_cli`): installed as `sw`, the program is both.
fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        return sw_cli::run(&args);
    }
    match window() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// Opens the window, at ~/sw/first.sw (in $SW_HOME instead of $HOME, when
/// set); the other documents are reached from it by links.
fn window() -> eframe::Result {
    let path = docs::first();
    let index = Index::docs(Some(&path));
    let editor = match Editor::open_or_new(&path) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let title = window_title(&editor);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([900.0, 760.0]).with_title(&title),
        ..Default::default()
    };
    eframe::run_native(
        "The Software",
        options,
        Box::new(|cc| {
            theme::install(&cc.egui_ctx);
            let fonts = FontSystem::new(theme::SANS, theme::MONO)?;
            Ok(Box::new(App {
                editor,
                text: Text::new(fonts),
                layouts: vec![],
                cache: HashMap::new(),
                last_cursor: None,
                drag: None,
                prompt_height: 0.0,
                index,
                indexed: Instant::now(),
                pictures: HashMap::new(),
                title,
            }))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use sw_editor::Name;

    #[test]
    fn images_show_as_large_as_they_are_within_the_column() {
        // As large as it is (in points), at most as wide as the column and
        // as tall as allowed, keeping its proportions.
        assert_eq!(fit(Vec2::new(200.0, 100.0), 2.0, 700.0), Vec2::new(100.0, 50.0));
        assert_eq!(fit(Vec2::new(1400.0, 700.0), 1.0, 700.0), Vec2::new(700.0, 350.0));
        assert_eq!(fit(Vec2::new(100.0, MAX_IMAGE_HEIGHT * 2.0), 1.0, 700.0), Vec2::new(50.0, MAX_IMAGE_HEIGHT));
        assert_eq!(fit(Vec2::ZERO, 1.0, 700.0), Vec2::ZERO);
    }

    #[test]
    fn clicks_off_the_blocks_land_in_the_column() {
        let r = |y0: f32, y1: f32| Rect::from_min_max(pos2(100.0, y0), pos2(500.0, y1));
        let rects = [r(10.0, 30.0), r(46.0, 60.0), r(68.0, 90.0)];
        // Beside the column: nowhere.
        assert_eq!(landing(&rects, pos2(50.0, 20.0)), Landing::Outside);
        assert_eq!(landing(&rects, pos2(600.0, 200.0)), Landing::Outside);
        // Above the first block, and between two, on the nearest.
        assert_eq!(landing(&rects, pos2(300.0, 0.0)), Landing::Block(0));
        assert_eq!(landing(&rects, pos2(300.0, 35.0)), Landing::Block(0));
        assert_eq!(landing(&rects, pos2(300.0, 42.0)), Landing::Block(1));
        assert_eq!(landing(&rects, pos2(300.0, 65.0)), Landing::Block(2));
        // Below the last one, wherever in the column: the end.
        assert_eq!(landing(&rects, pos2(100.0, 90.0)), Landing::End);
        assert_eq!(landing(&rects, pos2(450.0, 700.0)), Landing::End);
        assert_eq!(landing(&[], pos2(300.0, 20.0)), Landing::Outside);
    }

    #[test]
    fn empty_environments_show_their_names() {
        assert_eq!(placeholder(BlockKind::Verse { quote: false }, ""), Some("verse"));
        assert_eq!(placeholder(BlockKind::Verse { quote: true }, "\n\n"), Some("verse"));
        assert_eq!(placeholder(BlockKind::Verse { quote: false }, "a line"), None);
        // A quote shows by its bar.
        assert_eq!(placeholder(BlockKind::Quote, ""), None);
        assert_eq!(placeholder(BlockKind::Line(Markup::Heading(2, Name::new("")), false), ""), Some("title"));
        // A title the cursor is on shows its marker instead.
        assert_eq!(placeholder(BlockKind::Line(Markup::Heading(2, Name::new("")), true), "#2 "), None);
        assert_eq!(placeholder(BlockKind::Paragraph, ""), None);
    }
}
