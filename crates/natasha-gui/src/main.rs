//! `natasha-gui`: the WYSIWYG window of Natasha.
//!
//! The window turns input events into key names (see `natasha_editor::keys`) and
//! hands them to the editor. It draws the editor's view, provides layout for
//! vertical motion, and shows what the document means: its outline, the
//! documents that link to it, its links that lead nowhere, its tasks.
//!
//! Windows, text, menus and pictures are casement's; what each window shows
//! is recorded in casement's scene as it is drawn (blocks of the document,
//! lines of a directory, buttons), so an agent can read the window and
//! drive it (`CASEMENT_CONTROL`, see `casement::control`).

mod theme;

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use casement::egui::{self, Align2, CentralPanel, Color32, Event, Panel, Rect, ScrollArea, Sense, Shape, Stroke, Vec2, pos2};
use casement::typography::{Align, FamilyId, FontStyle, LayoutOptions, Span, SpanStyle, TextLayout};
use casement::{App, Item, Look, Options, Pictures, Role, Text, fit, scene};
use natasha_doc::index::Index;
use natasha_doc::lscolors::{Colors, Sgr};
use natasha_doc::{docs, semantics, tangle};
use natasha_editor::keys::key_event_name;
use natasha_editor::{Action, BlockKind, Editor, FindField, FindMode, FindOption, Layout, LineEdit, Markup, Pos, View};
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

/// A window: the document edited in it (its editor), and how it shows.
struct Window {
    editor: Editor,
    /// Fonts and glyphs of the document and of the window's own text.
    text: Text,
    /// Layouts of the last frame, one per view block.
    layouts: Vec<Rc<TextLayout>>,
    /// Layouts by block content, width and scale, reused across frames.
    cache: HashMap<u64, Rc<TextLayout>>,
    /// The view the layouts are of, and the width and scale they were
    /// made for: while they are the same, the layouts serve as they are.
    drawn: Option<(Rc<View>, f32, f32)>,
    /// What the text holds (its words, its tasks), counted for a view: once
    /// for each.
    summary: Option<(Rc<View>, semantics::Summary)>,
    last_cursor: Option<Pos>,
    drag: Option<Drag>,
    /// Height of the box of the prompt at its tallest, while one is asked.
    prompt_height: f32,
    /// The documents of `~/nat`, for backlinks; and when they were last read.
    index: Index,
    indexed: Instant,
    /// The pictures of the document's images (or the picture opened), by
    /// their files.
    pictures: Pictures,
    /// The window's title, as last set.
    title: String,
    /// The menu of the last right click, while it shows: where, and what it
    /// offers; and how many were shown (each a popup of its own, so that a
    /// right click elsewhere shows the next one at once).
    menu: Option<(egui::Pos2, natasha_editor::Menu)>,
    menus: u64,
    /// How far the wheel turned over the prompt's box, in matches, not yet
    /// a whole one.
    wheel: f32,
    /// The colors of the names of files, as `ls --color` gives them.
    colors: Colors,
    /// The line of the cursor of the directory listed, as last shown, and
    /// where its lines are to scroll to, so that it shows once it moved.
    listing_row: Option<usize>,
    listing_scroll: Option<f32>,
    /// Searching the files, the replacement shows in the find bar.
    files_replace: bool,
}

/// The window's title: the program's name and the document's.
fn window_title(editor: &Editor) -> String {
    format!("Natasha \u{2014} {}", editor.short_name())
}

/// The tallest an image shows, in points.
const MAX_IMAGE_HEIGHT: f32 = 480.0;

/// Space under an image.
const IMAGE_SPACE: f32 = 8.0;

/// Height of the line shown for an image whose file does not read.
const MISSING_IMAGE_HEIGHT: f32 = 16.0;

const MAX_WIDTH: f32 = 760.0;

/// Width of the room on each side of the column of the text: the buttons
/// folding its lines are on its left.
const FOLD_GUTTER: f32 = 20.0;

/// Size of a button folding a line (what is clicked), and of its triangle.
const FOLD_BUTTON: f32 = 16.0;
const FOLD_TRIANGLE: f32 = 7.0;

/// The triangle of a button folding a line: pointing right when what it
/// holds is folded, down when it shows.
fn fold_triangle(center: egui::Pos2, folded: bool, color: Color32) -> Shape {
    let h = FOLD_TRIANGLE / 2.0;
    let points = match folded {
        true => vec![center + Vec2::new(-h * 0.7, -h), center + Vec2::new(h * 0.8, 0.0), center + Vec2::new(-h * 0.7, h)],
        false => vec![center + Vec2::new(-h, -h * 0.7), center + Vec2::new(h, -h * 0.7), center + Vec2::new(0.0, h * 0.8)],
    };
    Shape::convex_polygon(points, color, Stroke::NONE)
}

/// Size of the button running a block of shell (what is clicked), in its
/// top right corner, and of its triangle.
const RUN_BUTTON: f32 = 16.0;
const RUN_TRIANGLE: f32 = 8.0;

/// The triangle of a button running a block of shell, pointing right.
fn run_triangle(center: egui::Pos2, color: Color32) -> Shape {
    let h = RUN_TRIANGLE / 2.0;
    let points = vec![center + Vec2::new(-h * 0.8, -h), center + Vec2::new(h, 0.0), center + Vec2::new(-h * 0.8, h)];
    Shape::convex_polygon(points, color, Stroke::NONE)
}

/// Height of a line of a directory listed, and how far the entries of a
/// directory opened in it are set in.
const ROW_HEIGHT: f32 = 22.0;
const DEPTH_INDENT: f32 = 16.0;

/// Widest a directory listed shows.
const LISTING_WIDTH: f32 = 1000.0;

/// Size of the names of entries, and of what is said of them on their
/// right (in columns, this far apart).
const NAME_POINTS: f32 = 12.0;
const INFO_POINTS: f32 = 10.5;
const COLUMN_GAP: f32 = 18.0;

/// The look of the name of a file as `ls --color` colors it (`reverse`:
/// its colors swapped).
fn ls_look(sgr: Sgr) -> Look {
    let mut fg = sgr.fg.map_or(palette::FOREGROUND, theme::term);
    let mut bg = sgr.bg.map(theme::term);
    if sgr.reverse {
        (fg, bg) = (bg.unwrap_or(palette::BACKGROUND), Some(fg));
    }
    Look { background: bg, bold: sgr.bold, italic: sgr.italic, underline: sgr.underline, strike: sgr.strike, ..Look::new(fg).points(NAME_POINTS) }
}

/// How many matches of the line asked for show at once.
const SHOWN_MATCHES: usize = 8;

/// How wide the fields of the find bar are, in points.
const FIELD_WIDTH: f32 = 220.0;

/// How far the wheel of the mouse turns (in points, as a touchpad reports
/// it) to choose the next match.
const WHEEL_POINTS: f32 = 16.0;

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

/// Size of the places of the syllables of a verse, over them.
const SYLLABLE_POINTS: f32 = 7.0;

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
    let (button, count) = casement::click(response)?;
    let ctrl = modifiers.ctrl || modifiers.mac_cmd;
    key_event_name(button, ctrl, modifiers.alt, modifiers.shift).map(|n| (n, count))
}

/// What names a block's buttons in the scene: the first line of its text,
/// without the markers shown while the cursor is on it (`#1 `, a bullet).
fn block_name(block: &natasha_editor::ViewBlock) -> String {
    let text: String = block.runs.iter().filter(|r| !r.style.marker).map(|r| r.text.as_str()).collect();
    text.lines().next().unwrap_or("").trim().to_string()
}

fn rgba(c: Color32) -> [u8; 4] {
    c.to_srgba_unmultiplied()
}

impl Window {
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
        // While a menu shows, keys are its own (Escape closes it).
        if self.menu.is_some() {
            return;
        }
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
        (block.kind, block.code, block.syllables.is_empty(), width_px.to_bits(), ppp.to_bits()).hash(&mut h);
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
                // A piece of a block of code, as its language says it is.
                if let Some(syntax) = s.syntax {
                    style.color = rgba(theme::syntax(syntax));
                }
                // A hole of a template, to fill: its name, set apart.
                if s.hole {
                    style.color = rgba(palette::COMMENT);
                    style.font.italic = true;
                    style.background = Some(rgba(palette::CURRENT_LINE));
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
        // Tabs as wide as the `.editorconfig` of a block of code says.
        let tab_width = block.code.map_or(casement::typography::TAB_WIDTH, |c| c.tab_width);
        // Over the lines of a verse, room for the places of its syllables.
        let above = if block.syllables.is_empty() { 0.0 } else { self.syllable_room(ppp) };
        let options = LayoutOptions { align, tab_width, above };
        let layout = Rc::new(TextLayout::with_options(&mut self.text.fonts, &spans, width_px, options));
        next.insert(key, layout.clone());
        layout
    }

    /// The room over each line of a verse for the places of its syllables,
    /// in pixels: as tall as their text.
    fn syllable_room(&mut self, ppp: f32) -> f32 {
        let fonts = &mut self.text.fonts;
        let size = fonts.px(SYLLABLE_POINTS, ppp);
        let face = fonts.primary(FontStyle { family: FamilyId::SANS, bold: false, italic: false });
        let m = fonts.metrics(face, size);
        (m.ascent + m.descent).ceil()
    }

    /// How wide a character of monospace text `points` large is, in pixels.
    fn mono_advance(&mut self, points: f32, ppp: f32) -> f32 {
        let fonts = &mut self.text.fonts;
        let size = fonts.px(points, ppp);
        let face = fonts.primary(FontStyle { family: FamilyId::MONO, bold: false, italic: false });
        fonts.shape(face, size, &[(' ', 0)]).first().map_or(size / 2.0, |g| g.advance)
    }

    /// Draws the view, block under block. Only the blocks in sight (and
    /// that of the main cursor, once it moved, to scroll to it) are laid
    /// out as widgets and drawn: the others are only the room they take,
    /// so that a long document is as quick to draw as a short one. While
    /// the view is the same, its layouts are those of the last frame.
    fn document(&mut self, ui: &mut egui::Ui) {
        let view = self.editor.shared_view();
        // Where the paths of images are relative to, and the pictures shown.
        let base = self.editor.base_dir();
        let mut shown = HashSet::new();
        let width = (ui.available_width() - 2.0 * FOLD_GUTTER).min(MAX_WIDTH);
        let ppp = ui.ctx().pixels_per_point();
        let cursor = self.editor.cursor_location();
        let cursor_moved = self.editor.cursor() != self.last_cursor;
        self.last_cursor = self.editor.cursor();
        let carets: Vec<(usize, usize)> = self.editor.selections().iter().filter_map(|s| self.editor.location(s.head)).collect();
        let selected = self.editor.selected_ranges();
        // The matches of the find bar's query, the one selected apart.
        let found = self.editor.found_ranges();
        let modifiers = ui.input(|i| i.modifiers);
        let mut layouts = Vec::with_capacity(view.blocks.len());
        let mut next_cache = HashMap::with_capacity(view.blocks.len());
        let same = self.drawn.as_ref().is_some_and(|(v, w, p)| Rc::ptr_eq(v, &view) && *w == width && *p == ppp)
            && self.layouts.len() == view.blocks.len();
        // What of the column shows, and the room of the blocks out of sight
        // not yet taken.
        let column = ui.available_rect_before_wrap();
        let sight = ui.clip_rect();
        let mut room = 0.0f32;
        let scrolling_to = cursor.filter(|_| cursor_moved).map(|(b, _)| b);
        let mut clicked = None;
        let mut drag_started = None;
        // The action of a button folding a line, clicked.
        let mut fold_clicked = None;
        // The action of a button running a block of shell, clicked.
        let mut run_clicked = None;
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
            let layout = if same {
                self.layouts[i].clone()
            } else {
                self.layout_block(&view, i, ((width - 2.0 * pad - indent - gutter) * ppp).floor(), ppp, &mut next_cache)
            };
            let gap = block.kind == BlockKind::Gap;
            // Its images, above its text (one whose file does not read, as
            // a line saying so).
            let pictures: Vec<(Option<egui::TextureId>, Vec2, natasha_doc::Name, natasha_doc::Name)> = block
                .images
                .iter()
                .map(|&(src, tags)| {
                    let path = docs::image_path(&src.get(), &base);
                    let picture = self.pictures.show(ui.ctx(), &path);
                    shown.insert(path);
                    match picture {
                        Some((id, pixels)) => (Some(id), fit(pixels, ppp, Vec2::new(width - 2.0 * pad - indent, MAX_IMAGE_HEIGHT)), src, tags),
                        None => (None, Vec2::new(0.0, MISSING_IMAGE_HEIGHT), src, tags),
                    }
                })
                .collect();
            let above: f32 = pictures.iter().map(|(_, size, ..)| size.y.ceil() + IMAGE_SPACE).sum();
            let size = match gap {
                true => Vec2::new(0.0, GAP),
                false => Vec2::new(layout.width / ppp + indent, layout.height / ppp + above) + Vec2::splat(2.0 * pad),
            };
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
            let size = Vec2::new(width.max(size.x), size.y.ceil());
            // Out of sight: only the room it takes, where it would be.
            let top = ui.cursor().min.y + room;
            if (top > sight.max.y || top + size.y < sight.min.y) && scrolling_to != Some(i) {
                let rect = Rect::from_min_size(pos2(column.center().x - size.x / 2.0, top), size);
                placed.push((rect, pos2(snap(rect.min.x + pad + indent), snap(rect.min.y + pad + above))));
                layouts.push(layout);
                room += size.y + space;
                continue;
            }
            if room > 0.0 {
                ui.add_space(std::mem::take(&mut room));
            }
            let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
            let origin = pos2(snap(rect.min.x + pad + indent), snap(rect.min.y + pad + above));
            placed.push((rect, origin));
            // Where its pictures are: in the middle of the column, one under
            // the other (one whose file does not read, a line across it).
            let mut y = rect.min.y + pad;
            let picture_rects: Vec<Rect> = pictures
                .iter()
                .map(|(id, size, ..)| {
                    let r = match id {
                        Some(_) => Rect::from_min_size(pos2(snap(rect.center().x - size.x / 2.0), snap(y)), *size),
                        None => Rect::from_min_size(pos2(rect.min.x + pad + indent, y), Vec2::new(rect.width() - 2.0 * pad - indent, size.y)),
                    };
                    y += size.y.ceil() + IMAGE_SPACE;
                    r
                })
                .collect();
            // The button folding its line (or unfolding it), on its left (of
            // the bullet, number or box of a list item), on its first row:
            // shown while folded, or while the pointer is on the line.
            let block_text = block.text();
            if let Some(fold) = &block.fold {
                let (_, top, h) = layout.caret(0);
                let x = match block.kind {
                    BlockKind::Line(m, _) if m.is_list() => {
                        let lead = block_text.chars().take_while(|c| c.is_whitespace()).count();
                        origin.x + layout.caret(lead).0 / ppp
                    }
                    _ => rect.min.x,
                };
                let button = Rect::from_center_size(pos2(x - FOLD_GUTTER / 2.0, origin.y + (top + h / 2.0) / ppp), Vec2::splat(FOLD_BUTTON));
                let line = Rect::from_min_max(pos2(rect.min.x - FOLD_GUTTER, rect.min.y), rect.max);
                if fold.folded || ui.rect_contains_pointer(line) {
                    let response = ui.interact(button, ui.scope_id().with(("fold", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    let color = if response.hovered() { palette::FOREGROUND } else { palette::COMMENT };
                    ui.painter().add(fold_triangle(button.center(), fold.folded, color));
                    let name = format!("{} {}", if fold.folded { "unfold" } else { "fold" }, block_name(block));
                    scene::record(ui.painter(), Role::Button, &name, button);
                    if response.clicked() {
                        fold_clicked = Some(fold.toggle.clone());
                    }
                }
            }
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
            let painter = ui.painter();
            // The block, in the scene, by its text (a gap has none).
            if !gap {
                scene::record(painter, Role::Block, &block_text, rect);
            }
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
                let shown = natasha_doc::tags::shown(&tags.get());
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
                // The column its lines should not go past, when it is in it.
                if let Some(column) = block.code.and_then(|c| c.ruler) {
                    let x = snap(origin.x + column as f32 * self.mono_advance(block_font(block.kind).0, ppp) / ppp);
                    if x < rect.max.x - pad {
                        painter.rect_filled(Rect::from_min_max(pos2(x, rect.min.y), pos2(x + 1.0 / ppp, rect.max.y)), 0.0, palette::CURRENT_LINE);
                    }
                }
                // A block of shell has a button running it, in its top
                // right corner: its label is on the left of it.
                let mut label_at = rect.right_top() + Vec2::new(-6.0, 4.0);
                if let Some(action) = self.editor.run_button(i) {
                    let button = Rect::from_min_size(rect.right_top() + Vec2::new(-4.0 - RUN_BUTTON, 2.0), Vec2::splat(RUN_BUTTON));
                    let response = ui.interact(button, ui.scope_id().with(("run", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    let color = if response.hovered() { palette::FOREGROUND } else { palette::COMMENT };
                    painter.add(run_triangle(button.center(), color));
                    scene::record(painter, Role::Button, &format!("run {}", block_name(block)), button);
                    if response.clicked() {
                        run_clicked = Some(action);
                    }
                    label_at.x = button.min.x - 2.0;
                }
                // Its language, as the document gives it, the file it is
                // tangled to and its tags.
                let (lang, file) = tangle::effective(&self.editor.doc.meta, &lang.get(), &tangle.get());
                let label = match file {
                    Some(f) if lang.is_empty() => format!("\u{2192} {f}"),
                    Some(f) => format!("{lang} \u{2192} {f}"),
                    None => lang,
                };
                let label = [label, natasha_doc::tags::shown(&tags.get())].into_iter().filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
                if !label.is_empty() && ui.is_rect_visible(rect) {
                    let look = Look::new(palette::COMMENT).mono().points(theme::LABEL_POINTS);
                    self.text.paint_at(painter, label_at, Align2::RIGHT_TOP, &[(&label, look)]);
                }
            }
            if ui.is_rect_visible(rect) {
                // The images.
                for ((id, _, src, tags), r) in pictures.iter().zip(&picture_rects) {
                    scene::record(painter, Role::Image, &src.get(), *r);
                    match id {
                        Some(id) => {
                            painter.image(*id, *r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                        }
                        None => {
                            let look = Look::new(palette::COMMENT);
                            self.text.paint_at(painter, r.min, Align2::LEFT_TOP, &[(&format!("no image {src}"), look)]);
                        }
                    }
                    // Its tags, on the right, as a title's.
                    let shown = natasha_doc::tags::shown(&tags.get());
                    if !shown.is_empty() {
                        let look = Look::new(palette::COMMENT).mono().points(theme::LABEL_POINTS);
                        self.text.paint_at(painter, pos2(rect.max.x - pad, r.min.y), Align2::RIGHT_TOP, &[(&shown, look)]);
                    }
                }
                for bg in &layout.backgrounds {
                    let [x0, y0, x1, y1] = bg.rect;
                    let r = Rect::from_min_max(pos2(x0 / ppp, y0 / ppp), pos2(x1 / ppp, y1 / ppp)).translate(origin.to_vec2());
                    let [r_, g, b, a] = bg.color;
                    painter.rect_filled(r.expand2(Vec2::new(1.0, 0.0)), 2.0, Color32::from_rgba_unmultiplied(r_, g, b, a));
                }
                let rects = |from: usize, to: usize| {
                    layout.range_rects(from, to).into_iter().map(|[x0, y0, x1, y1]| Rect::from_min_max(pos2(x0 / ppp, y0 / ppp), pos2(x1 / ppp, y1 / ppp)).translate(origin.to_vec2()))
                };
                for &(_, from, to, _) in found.iter().filter(|r| r.0 == i && !r.3) {
                    for r in rects(from, to) {
                        painter.rect_filled(r, 2.0, theme::found());
                    }
                }
                for &(_, from, to) in selected.iter().filter(|r| r.0 == i) {
                    for r in rects(from, to) {
                        painter.rect_filled(r, 0.0, palette::SELECTION);
                    }
                }
                // The match selected, over the selection.
                for &(_, from, to, _) in found.iter().filter(|r| r.0 == i && r.3) {
                    for r in rects(from, to) {
                        painter.rect_filled(r, 2.0, theme::found_selected());
                        painter.rect_stroke(r, 2.0, Stroke::new(1.0, palette::ORANGE), egui::StrokeKind::Inside);
                    }
                }
                let mesh = self.text.atlas.mesh(&self.text.fonts, ui.ctx(), &layout, origin, ppp);
                ui.painter().add(Shape::mesh(mesh));
                if let Some(name) = placeholder(block.kind, &block_text) {
                    let (points, mono) = block_font(block.kind);
                    let look = Look::new(palette::COMMENT).points(points);
                    self.text.paint_at(painter, origin, Align2::LEFT_TOP, &[(name, if mono { look.mono() } else { look })]);
                }
                // Over each syllable of a verse that counts, its place in its
                // line, in the room left over its row.
                if !block.syllables.is_empty() {
                    let room = self.syllable_room(ppp);
                    let look = Look::new(palette::COMMENT).points(SYLLABLE_POINTS);
                    for &(from, to, n) in &block.syllables {
                        let (x0, top, _) = layout.caret(from);
                        let (x1, top1, _) = layout.caret(to);
                        let x = if top1 == top { (x0 + x1) / 2.0 } else { x0 };
                        let at = pos2(origin.x + x / ppp, origin.y + (top - room) / ppp);
                        self.text.paint_at(painter, at, Align2::CENTER_TOP, &[(&n.to_string(), look)]);
                    }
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
                let picture = picture_rects.iter().position(|r| r.contains(p));
                clicked = Some((name, count, i, layout.hit(local.x, local.y), picture, p));
            }
            ui.add_space(space);
            layouts.push(layout);
        }
        if room > 0.0 {
            ui.add_space(room);
        }
        if let Some(at) = popup_at {
            self.suggestions(ui.ctx(), at);
        }
        // The pictures of images no longer shown go.
        self.pictures.retain(|p| shown.contains(p));
        if !same {
            self.cache = next_cache;
        }
        self.layouts = layouts;
        self.drawn = Some((view.clone(), width, ppp));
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
        if let Some(action) = fold_clicked.or(run_clicked) {
            self.editor.run(&action, &layout);
            return;
        }
        // Where a right click shows its menu.
        let mut menu_at = None;
        if let Some((name, count, b, d, picture, p)) = clicked {
            menu_at = Some(p);
            // A picture is its image's (to a right click).
            if !picture.is_some_and(|k| self.editor.pointer_image(&name, b, k, &layout)) {
                self.editor.pointer(&name, count, b, d, &layout);
            }
        } else if let Some((name, count)) = click_of(&outside, modifiers)
            && let Some(p) = outside.interact_pointer_pos()
        {
            menu_at = Some(p);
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
        if let Some(menu) = self.editor.menu.take()
            && let Some(at) = menu_at.or_else(|| ui.ctx().pointer_latest_pos())
        {
            self.menu = Some((at, menu));
            self.menus += 1;
        }
    }
}

impl Window {
    /// The expansions offered for what is typed at the main cursor, the
    /// selected one highlighted.
    fn suggestions(&mut self, ctx: &egui::Context, at: egui::Pos2) {
        let suggestions = self.editor.suggestions();
        if suggestions.is_empty() {
            return;
        }
        let selected = self.editor.suggestion_index().min(suggestions.len() - 1);
        let mut clicked = None;
        egui::Area::new(egui::Id::unique("suggestions")).fixed_pos(at).order(egui::Order::Foreground).fade_in(false).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                let rows: Vec<Vec<(String, Look)>> = suggestions
                    .iter()
                    .enumerate()
                    .map(|(i, e)| {
                        let color = if i == selected { palette::FOREGROUND } else { palette::COMMENT };
                        // A template of code is typed with no backslash.
                        let slash = if e.code { "" } else { "\\" };
                        vec![(format!("{slash}{}   {}", e.name, e.kind), Look::new(color).mono())]
                    })
                    .collect();
                clicked = self.text.list(ui, &rows, Some(selected));
            });
        });
        // One clicked is taken, as `Tab` takes the one selected.
        if let Some(i) = clicked {
            self.editor.pointer_suggestion("Left", i, &GuiLayout { layouts: &self.layouts });
        }
    }
}

impl Window {
    /// The line asked for, with its caret, and what it can be, in a box in
    /// the middle of the window, over the rest of it. Its top stays where
    /// the box centers the most it held, so the line does not move as the
    /// matches change. A click on the line places its caret there, one on a
    /// match answers with it, the wheel over the box chooses among them,
    /// and a click anywhere else drops the question (as `Escape`).
    fn prompt_box(&mut self, ctx: &egui::Context) {
        let Some(p) = &self.editor.prompt else {
            self.prompt_height = 0.0;
            self.wheel = 0.0;
            return;
        };
        let text = &mut self.text;
        let window = ctx.content_rect();
        let width = theme::PROMPT_WIDTH.min(window.width() - 32.0);
        let top = window.center().y - self.prompt_height / 2.0;
        let ppp = ctx.pixels_per_point();
        let modifiers = ctx.input(|i| i.modifiers);
        let id = egui::Id::unique("prompt");
        let area = egui::Area::new(id)
            .kind(egui::UiKind::Modal)
            .sense(Sense::hover())
            .interactable(true)
            .order(egui::Order::Foreground)
            .fade_in(false)
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(pos2(window.center().x, top));
        // The character of the line clicked, and the match.
        let mut placed = None;
        let mut chosen = None;
        let shown = egui::Modal::new(id).area(area).backdrop_color(Color32::TRANSPARENT).show(ctx, |ui| {
            ui.set_width(width);
            let (before, after) = p.text.split_at(p.cursor);
            let line = format!("{before}\u{258F}{after}");
            let question = p.question();
            // What is selected of the line, on a bar.
            let look = Look::new(palette::FOREGROUND).mono();
            let r = p.anchor.filter(|a| *a != p.cursor).map_or(p.cursor..p.cursor, |a| a.min(p.cursor)..a.max(p.cursor));
            // Past the caret, the line is the text, three bytes on.
            let caret = '\u{258F}'.len_utf8();
            let r = if r.start == p.cursor && !r.is_empty() { r.start + caret..r.end + caret } else { r };
            let selected = Look { background: Some(palette::SELECTION), ..look };
            let spans = [(question, Look::new(palette::YELLOW)), (&line[..r.start], look), (&line[r.clone()], selected), (&line[r.end..], look)];
            let (label, layout) = text.laid_out_label(ui, &spans);
            scene::record(ui.painter(), Role::Input, &format!("{question}{line}"), label.rect);
            // The whole row of the line is a place to click.
            let row = Rect::from_x_y_ranges(ui.max_rect().x_range(), label.rect.y_range());
            let row = ui.interact(row, id.with("line"), Sense::click()).on_hover_cursor(egui::CursorIcon::Text);
            if let Some((name, _)) = click_of(&row, modifiers)
                && let Some(at) = row.interact_pointer_pos()
            {
                // The characters laid out are the question's, the text's
                // before the caret, the caret's and the text's after it.
                let local = (at - label.rect.min) * ppp;
                let i = layout.hit(local.x, local.y).saturating_sub(question.chars().count());
                let caret = before.chars().count();
                placed = Some((name, if i > caret { i - 1 } else { i }));
            }
            if !p.matches.is_empty() {
                ui.separator();
                chosen = Self::matches(text, ui, p);
            }
        });
        // A box taller than before (first shown, or holding more) is laid
        // out again at once, so it never shows misplaced.
        let height = shown.response.rect.height();
        if height > self.prompt_height {
            self.prompt_height = height;
            ctx.request_discard("the prompt's box grew");
        }
        let layout = GuiLayout { layouts: &self.layouts };
        let backdrop = &shown.backdrop_response;
        if backdrop.clicked() || backdrop.secondary_clicked() || backdrop.middle_clicked() {
            self.editor.run(&Action::Cancel, &layout);
        } else if let Some(i) = chosen {
            self.editor.pointer_match("Left", i, &layout);
        } else if let Some((name, i)) = placed {
            self.editor.pointer_prompt(&name, i);
        }
        // Over the box, each turn of the wheel chooses the next match (the
        // one before, turned up).
        if ctx.pointer_hover_pos().is_some_and(|at| shown.response.rect.contains(at)) {
            self.wheel += ctx.input(|i| {
                i.events
                    .iter()
                    .map(|e| match e {
                        Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta, .. } => delta.y,
                        Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, .. } => delta.y / WHEEL_POINTS,
                        Event::MouseWheel { unit: egui::MouseWheelUnit::Page, delta, .. } => delta.y * SHOWN_MATCHES as f32,
                        _ => 0.0,
                    })
                    .sum::<f32>()
            });
            let steps = self.wheel.trunc();
            self.wheel -= steps;
            if steps != 0.0 {
                self.editor.scroll_matches(-steps as i32);
            }
        } else {
            self.wheel = 0.0;
        }
    }

    /// What the line asked for can be: a few of its matches around the
    /// selected one (from the first, when none is: the line as typed
    /// answers), the characters matched highlighted. The match clicked, if
    /// any.
    fn matches(text: &mut Text, ui: &mut egui::Ui, p: &natasha_editor::Prompt) -> Option<usize> {
        const SHOWN: usize = SHOWN_MATCHES;
        let n = p.matches.len();
        let first = p.selected.unwrap_or(0).saturating_sub(SHOWN - 1).min(n.saturating_sub(SHOWN));
        let mut rows = vec![];
        for (i, m) in p.matches.iter().enumerate().skip(first).take(SHOWN) {
            let selected = p.selected == Some(i);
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
            let about = (p.kind == natasha_editor::PromptKind::Command)
                .then(|| natasha_editor::keys::COMMANDS.iter().find(|(c, _, _)| *c == m.text))
                .flatten();
            if let Some((_, key, what)) = about {
                let key = if key.is_empty() { String::new() } else { format!("{key}  ") };
                runs.push((format!("   {key}{what}"), Look::new(palette::COMMENT)));
            }
            rows.push(runs);
        }
        let clicked = text.list(ui, &rows, p.selected.and_then(|s| s.checked_sub(first)));
        if n > SHOWN {
            let count = match p.selected {
                Some(s) => format!("{} of {n}", s + 1),
                None => format!("{n} matches"),
            };
            text.label(ui, &[(&count, Look::new(palette::COMMENT))]);
        }
        clicked.map(|i| first + i)
    }
}

/// A field of the find bar, `width` points wide: its text (its caret and
/// what is selected of it, while typed in), or, empty, what it is for. The
/// character clicked, if any.
#[allow(clippy::too_many_arguments)]
fn bar_field(text: &mut Text, ui: &mut egui::Ui, line: &LineEdit, focused: bool, placeholder: &str, error: bool, name: &str, width: f32) -> Option<usize> {
    let ppp = ui.ctx().pixels_per_point();
    let look = Look::new(if error { palette::RED } else { palette::FOREGROUND }).mono();
    let caret = "\u{258F}";
    // The characters before the caret, as laid out: a click past it is on
    // the one before.
    let mut before = 0;
    let spans: Vec<(&str, Look)> = if line.text.is_empty() && !focused {
        vec![(placeholder, Look::new(palette::COMMENT))]
    } else if !focused {
        vec![(line.text.as_str(), look)]
    } else {
        let r = line.selection().unwrap_or(line.cursor..line.cursor);
        let selected = Look { background: Some(palette::SELECTION), ..look };
        let (a, b, c) = (&line.text[..r.start], &line.text[r.clone()], &line.text[r.end..]);
        before = line.text[..line.cursor].chars().count();
        let caret = (caret, Look::new(palette::AQUA).mono());
        if line.cursor == r.start { vec![(a, look), caret, (b, selected), (c, look)] } else { vec![(a, look), (b, selected), caret, (c, look)] }
    };
    let layout = text.layout(&spans, f32::INFINITY, ppp);
    let pad = Vec2::new(5.0, 3.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, layout.height / ppp + 2.0 * pad.y), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::Text);
    let border = if focused { palette::AQUA } else { palette::CURRENT_LINE };
    ui.painter().rect_filled(rect, 3.0, palette::BACKGROUND);
    ui.painter().rect_stroke(rect, 3.0, Stroke::new(1.0, border), egui::StrokeKind::Inside);
    // Text longer than the field shows its end, where the caret is.
    let room = rect.width() - 2.0 * pad.x;
    let shift = (layout.width / ppp - room).max(0.0);
    let origin = rect.min + pad - Vec2::new(if focused { shift } else { 0.0 }, 0.0);
    ui.painter().with_clip_rect(rect.shrink(1.0)).extend(text.shapes(ui.ctx(), &layout, origin));
    scene::record(ui.painter(), Role::Input, &format!("{name}: {}", line.text), rect);
    let at = response.interact_pointer_pos().filter(|_| response.clicked())?;
    if line.text.is_empty() {
        return Some(0);
    }
    let local = (at - origin) * ppp;
    let i = layout.hit(local.x, local.y);
    Some(if focused && i > before { i - 1 } else { i })
}

/// A button of the find bar showing `label`, named `name` in the scene: on
/// (an option turned on) on a bar. Whether it was clicked.
fn bar_button(text: &mut Text, ui: &mut egui::Ui, label: &str, on: Option<bool>, name: &str) -> bool {
    let ppp = ui.ctx().pixels_per_point();
    let color = if on == Some(false) { palette::COMMENT } else { palette::FOREGROUND };
    let layout = text.layout(&[(label, Look::new(color))], f32::INFINITY, ppp);
    let inner = Vec2::new(layout.width, layout.height) / ppp;
    let (rect, response) = ui.allocate_exact_size(inner + Vec2::new(10.0, 6.0), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if on == Some(true) {
        ui.painter().rect_filled(rect, 3.0, palette::SELECTION);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 3.0, palette::CURRENT_LINE);
    }
    ui.painter().extend(text.shapes(ui.ctx(), &layout, rect.center() - inner / 2.0));
    scene::record_item(ui.painter(), Item::new(Role::Button, name, rect).selected(on == Some(true)).detail(Some(label)));
    response.clicked()
}

impl Window {
    /// The find bar, while it shows (see `natasha_editor::editor::Find`): a
    /// row under the menu bar, over the document, as a browser's. Its
    /// query and its options; how many matches and which is selected (or,
    /// searching the files, where); the next and the one before; and,
    /// replacing, the replacement. A click on a field types in it, the
    /// document left the keys until clicked again.
    fn find_bar(&mut self, ui: &mut egui::Ui) {
        let Some(f) = self.editor.find.clone().filter(|f| f.open) else { return };
        let files = f.mode == FindMode::Files;
        let replacing = f.mode == FindMode::Replace || (files && (self.files_replace || f.focus == Some(FindField::Replace)));
        let count = self.editor.find_count();
        let scope = self.editor.find_scope().describe();
        let mut actions = vec![];
        let mut placed = None;
        let mut chevron = false;
        let text = &mut self.text;
        let frame = egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin::symmetric(8, 4));
        Panel::top("find-bar").frame(frame).show(ui, |ui| {
            let mut chevron_width = 0.0;
            ui.horizontal(|ui| {
                let before = ui.cursor().min.x;
                chevron = bar_button(text, ui, if replacing { "\u{2304}" } else { "\u{203A}" }, None, "toggle replace");
                chevron_width = ui.cursor().min.x - before;
                if let Some(i) = bar_field(text, ui, &f.query, f.focus == Some(FindField::Query), if files { "Search files" } else { "Find" }, f.error.is_some(), "find", FIELD_WIDTH) {
                    placed = Some((FindField::Query, i));
                }
                for (label, on, o, name) in [
                    ("Aa", f.case, FindOption::Case, "match case"),
                    ("ab", f.word, FindOption::Word, "whole words"),
                    (".*", f.regex, FindOption::Regex, "regular expression"),
                ] {
                    if bar_button(text, ui, label, Some(on), name) {
                        actions.push(Action::ToggleFindOption(o));
                    }
                }
                let (said, color) = match (&f.error, count) {
                    (Some(e), _) => (e.chars().take(40).collect(), palette::RED),
                    _ if files => (format!("in {scope}"), palette::COMMENT),
                    _ if f.query.text.is_empty() => (String::new(), palette::COMMENT),
                    (_, Some((_, 0)) | None) => ("No results".into(), palette::COMMENT),
                    (_, Some((Some(i), n))) => (format!("{} of {n}", i + 1), palette::FOREGROUND),
                    (_, Some((None, n))) => (if n == 1 { "1 match".into() } else { format!("{n} matches") }, palette::FOREGROUND),
                };
                text.label(ui, &[(&said, Look::new(color))]);
                if files {
                    if bar_button(text, ui, "Search", None, "search") {
                        actions.push(Action::SearchFiles(false));
                    }
                } else {
                    if bar_button(text, ui, "\u{2191}", None, "previous match") {
                        actions.push(Action::FindPrevious);
                    }
                    if bar_button(text, ui, "\u{2193}", None, "next match") {
                        actions.push(Action::FindNext);
                    }
                }
                if bar_button(text, ui, "\u{00D7}", None, "close the find bar") {
                    actions.push(Action::CloseFind);
                }
            });
            if replacing {
                ui.horizontal(|ui| {
                    ui.add_space(chevron_width);
                    if let Some(i) = bar_field(text, ui, &f.replace, f.focus == Some(FindField::Replace), "Replace", false, "replace", FIELD_WIDTH) {
                        placed = Some((FindField::Replace, i));
                    }
                    if files {
                        if bar_button(text, ui, "Replace in Files", None, "replace in files") {
                            actions.push(Action::SearchFiles(true));
                        }
                    } else {
                        if bar_button(text, ui, "Replace", None, "replace") {
                            actions.push(Action::ReplaceOne);
                        }
                        if bar_button(text, ui, "All", None, "replace all") {
                            actions.push(Action::ReplaceAll);
                        }
                    }
                });
            }
        });
        if chevron {
            match self.editor.find.as_mut() {
                Some(f) if f.mode == FindMode::Files => self.files_replace = !self.files_replace,
                Some(f) => f.mode = if f.mode == FindMode::Replace { FindMode::Find } else { FindMode::Replace },
                None => {}
            }
        }
        if let Some((field, i)) = placed {
            self.editor.pointer_find("Left", field, i);
        }
        let layout = GuiLayout { layouts: &self.layouts };
        for a in actions {
            self.editor.run(&a, &layout);
        }
    }
}

impl Window {
    /// The menu bar: every menu of `keys::MENUS`, each item with its key.
    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        use natasha_editor::keys::{MENUS, command, command_key};
        let mut chosen = None;
        let ctx = ui.ctx().clone();
        let text = &mut self.text;
        Panel::top("menu").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                for (title, items) in MENUS {
                    text.menu(ui, title, |ui, text| {
                        for (label, name) in *items {
                            if label.is_empty() {
                                ui.separator();
                                continue;
                            }
                            if text.menu_item(ui, label, command_key(name)) {
                                chosen = command(name);
                            }
                        }
                    });
                }
            });
        });
        if let Some(action) = chosen {
            self.chosen(&ctx, &action);
        }
    }

    /// The menu of the last right click, where it was, until an item is
    /// chosen or it is closed (a click elsewhere, Escape).
    fn context_menu(&mut self, ctx: &egui::Context) {
        let Some((at, menu)) = &self.menu else { return };
        let mut open = true;
        let mut chosen = None;
        let text = &mut self.text;
        egui::Popup::new(egui::Id::unique(("context-menu", self.menus)), ctx.clone(), *at, egui::LayerId::background())
            .kind(egui::PopupKind::Menu)
            .layout(egui::Layout::top_down_justified(egui::Align::Min))
            .style(egui::containers::menu::menu_style)
            .open_bool(&mut open)
            .show(|ui| {
                // Items are things to click: a little taller than a line.
                ui.spacing_mut().interact_size.y = theme::MENU_ITEM_HEIGHT;
                for (i, group) in menu.iter().enumerate() {
                    if i > 0 {
                        ui.separator();
                    }
                    for item in group {
                        if text.menu_item(ui, item.label, item.key) {
                            chosen = Some(item.action.clone());
                        }
                    }
                }
            });
        if !open || chosen.is_some() {
            self.menu = None;
        }
        if let Some(action) = chosen {
            self.chosen(ctx, &action);
        }
    }

    /// Runs the action of an item chosen from a menu. Pasting pastes what
    /// the system's clipboard has: the window asks for it, and it comes as
    /// typed (see `handle_input`).
    fn chosen(&mut self, ctx: &egui::Context, action: &Action) {
        if *action == Action::Paste {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            return;
        }
        self.editor.run(action, &GuiLayout { layouts: &self.layouts });
    }
}

impl Window {
    /// A window on the document of an editor, with the text given (see
    /// `Text::system`); its index of the documents known, as given too.
    fn new(editor: Editor, text: Text, index: Index) -> Window {
        Window {
            title: window_title(&editor),
            editor,
            text,
            layouts: vec![],
            cache: HashMap::new(),
            drawn: None,
            summary: None,
            last_cursor: None,
            drag: None,
            prompt_height: 0.0,
            index,
            indexed: Instant::now(),
            pictures: Pictures::new(),
            menu: None,
            menus: 0,
            wheel: 0.0,
            colors: Colors::from_env(),
            listing_row: None,
            listing_scroll: None,
            files_replace: false,
        }
    }
}

/// Each window of the desktop shows a document of its own (see `casement::run`).
impl App for Window {
    fn title(&self) -> String {
        window_title(&self.editor)
    }

    /// A frame of the window: what blocks of shell printed shows, then
    /// the window, which follows the document shown. The documents to open
    /// in windows of their own are left in `Editor::windows` (see `opened`).
    fn frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        // What blocks of shell running printed (not under the menu of a
        // right click, whose items act on the document shown).
        if self.menu.is_none() {
            self.editor.poll();
        }
        self.show(ui);
        // The document shown may have changed (a link followed, back, renamed).
        let title = window_title(&self.editor);
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        if let Some(url) = self.editor.open_url.take() {
            ctx.open_url(egui::OpenUrl::new_tab(url));
        }
        // A file that is no document, text nor picture: the system's
        // program for it opens it, apart from the window.
        if let Some(path) = self.editor.open_file.take()
            && let Err(e) = natasha_doc::files::open_externally(&path)
        {
            self.editor.status = format!("cannot open {} with xdg-open: {e}", docs::short_name(&path));
        }
        // Blocks of shell running, entries being copied: what they do
        // shows as they do it.
        if self.editor.running() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    /// The documents to open in windows of their own (a link followed in a
    /// new window, an entry of a directory, the output of a block of shell),
    /// each with an index of the documents known read once its panel shows.
    /// A file another window shows already is shown there instead (see
    /// `take`).
    fn opened(&mut self) -> Vec<Window> {
        let editors: Vec<Editor> = self.editor.windows.drain(..).collect();
        let mut windows = vec![];
        for editor in editors {
            match Text::system() {
                Ok(text) => windows.push(Window::new(editor, text, Index::docs_unread(None))),
                Err(e) => self.failed(e),
            }
        }
        windows
    }

    /// A file asked for in a window of its own that this window shows: it
    /// goes where the file was asked at, and is raised (see
    /// `Editor::stand_for`).
    fn take(&mut self, window: Window) -> Result<(), Window> {
        if self.editor.stand_for(&window.editor, &GuiLayout { layouts: &self.layouts }) { Ok(()) } else { Err(window) }
    }

    /// What this window asked for was open in another one, raised.
    fn taken(&mut self, by: &Window) {
        self.editor.status = format!("{} was open in another window, raised", by.editor.short_name());
    }

    /// Closed (or quit, `Ctrl+Q`, back from its first document), its
    /// document goes (unsaved changes too, as back from it), and a block of
    /// shell writing to it ends.
    fn closed(&self) -> bool {
        self.editor.quit
    }

    fn failed(&mut self, error: String) {
        self.editor.status = format!("cannot open a window: {error}");
    }
}

impl Window {
    /// Draws the window of the current pane and handles its input.
    fn show(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.handle_input(&ctx);
        self.menu_bar(ui);
        self.find_bar(ui);

        self.prompt_box(&ctx);

        Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                let text = &mut self.text;
                let mut label = |ui: &mut egui::Ui, s: &str, color| text.label(ui, &[(s, Look::new(color))]);
                let name = self.editor.short_name();
                let mark = if self.editor.modified() { " \u{25CF}" } else { "" };
                label(ui, &format!("{name}{mark}"), palette::FOREGROUND);
                // A picture: its size; it has nothing else to say.
                if let Some(path) = self.editor.image() {
                    if let Some([w, h]) = self.pictures.pixels(path) {
                        label(ui, &format!("{w} \u{00D7} {h} pixels"), palette::COMMENT);
                    }
                    if !self.editor.status.is_empty() {
                        label(ui, &self.editor.status, palette::AQUA);
                    }
                    return;
                }
                // A directory: how many entries it shows, and are selected.
                if let Some(l) = self.editor.listing() {
                    let count = l.count();
                    let mut said = vec![if count == 1 { "1 entry".to_string() } else { format!("{count} entries") }];
                    if l.selected_count() > 0 {
                        said.push(format!("{} selected", l.selected_count()));
                    }
                    if l.hidden {
                        said.push("hidden entries shown".into());
                    }
                    label(ui, &said.join(" · "), palette::COMMENT);
                    let depth = self.editor.depth();
                    if depth > 0 {
                        label(ui, &format!("(visited, {depth} to return to)"), palette::COMMENT);
                    }
                    if let Some(e) = &l.error {
                        label(ui, e, palette::RED);
                    }
                    if !self.editor.status.is_empty() {
                        label(ui, &self.editor.status, palette::AQUA);
                    }
                    return;
                }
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
                let tags = natasha_doc::tags::shown(doc.meta(natasha_doc::tags::META).unwrap_or_default());
                if !tags.is_empty() {
                    label(ui, &tags, palette::COMMENT);
                }
                // What a search found: how much, in how many files.
                if let Some((lines, files)) = self.editor.results_count() {
                    let lines = if lines == 1 { "1 line".to_string() } else { format!("{lines} lines") };
                    let files = if files == 1 { "1 file".to_string() } else { format!("{files} files") };
                    label(ui, &format!("{lines} found in {files}"), palette::COMMENT);
                } else {
                    let view = self.editor.shared_view();
                    let summary = match &self.summary {
                        Some((v, s)) if Rc::ptr_eq(v, &view) => s.clone(),
                        _ => {
                            let s = semantics::summary(&doc.text);
                            self.summary = Some((view, s.clone()));
                            s
                        }
                    };
                    let mut counts = vec![format!("{} words", summary.words)];
                    if summary.tasks > 0 {
                        counts.push(format!("{}/{} done", summary.done, summary.tasks));
                    }
                    label(ui, &counts.join(" · "), palette::COMMENT);
                }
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
            if let Some(path) = self.editor.image().map(Path::to_path_buf) {
                self.picture_shown(ui, &path);
                return;
            }
            if self.editor.listing().is_some() {
                self.listing_shown(ui);
                return;
            }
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

        self.context_menu(&ctx);
        self.text.end_frame(&ctx);
        if std::mem::take(&mut self.editor.copied) {
            ctx.copy_text(self.editor.clipboard.clone());
        }
        if self.editor.panel {
            // Other documents change on disk: the backlinks follow.
            ctx.request_repaint_after(Duration::from_secs(2));
        }
    }

    /// A picture opened (see `Editor::image`): in the middle of the room
    /// the window has, as large as it is, at most as large as the room; a
    /// line saying so when its file does not read as one. It is not edited:
    /// a click on it is outside any text (a right click, the menu of the
    /// document).
    fn picture_shown(&mut self, ui: &mut egui::Ui, path: &Path) {
        let ppp = ui.ctx().pixels_per_point();
        let room = ui.available_rect_before_wrap();
        let response = ui.interact(room, ui.scope_id().with("picture"), Sense::click());
        match self.pictures.show(ui.ctx(), path) {
            Some((id, pixels)) => {
                let size = fit(pixels, ppp, room.size());
                let at = Rect::from_center_size(room.center(), size);
                let at = Rect::from_min_size(pos2((at.min.x * ppp).round() / ppp, (at.min.y * ppp).round() / ppp), size);
                ui.painter().image(id, at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                scene::record(ui.painter(), Role::Image, &path.display().to_string(), at);
            }
            None => {
                let look = Look::new(palette::COMMENT).points(12.0);
                self.text.paint_at(ui.painter(), room.center(), Align2::CENTER_CENTER, &[("cannot read the picture", look)]);
            }
        }
        // Only this picture is kept.
        self.pictures.retain(|p| p == path);
        if let Some((name, count)) = click_of(&response, ui.input(|i| i.modifiers)) {
            let layout = GuiLayout { layouts: &[] };
            self.editor.pointer_outside(&name, count, &layout);
            if let Some(menu) = self.editor.menu.take()
                && let Some(at) = response.interact_pointer_pos()
            {
                self.menu = Some((at, menu));
                self.menus += 1;
            }
        }
        // Its file may change: it is read again.
        ui.ctx().request_repaint_after(Duration::from_secs(2));
    }

    /// A directory listed (see `Editor::listing`): its lines one under the
    /// other, in a column in the middle of the window. On each, set in as
    /// deep as it is, the button showing the entries of a directory under
    /// it; its name, colored as `ls --color` colors it, with what `ls -F`
    /// puts after it (a link: where it points, as `ls -l` writes it); and,
    /// on the right, its permissions, its size and when it changed, each
    /// in a column. A click on a line opens its entry (see
    /// `Editor::pointer_row`), one on its button shows its entries or hides
    /// them, one on no line is outside of them.
    fn listing_shown(&mut self, ui: &mut egui::Ui) {
        let ppp = ui.ctx().pixels_per_point();
        let modifiers = ui.input(|i| i.modifiers);
        let advance = self.mono_advance(INFO_POINTS, ppp) / ppp;
        let room = ui.max_rect();
        // Clicks on no line (the lines are over it).
        let outside = ui.interact(room, ui.scope_id().with("listing-outside"), Sense::click());
        let Some(listing) = self.editor.listing() else { return };
        let n = listing.rows.len();
        let cursor = listing.cursor_row();
        // Each column as wide as its widest text.
        let infos: Vec<[String; 3]> = listing.rows.iter().map(|r| [r.entry.permissions(), r.entry.size_text(), r.entry.modified_text()]).collect();
        let widths: [f32; 3] = std::array::from_fn(|k| infos.iter().map(|i| i[k].chars().count()).max().unwrap_or(0) as f32 * advance);
        let info_width: f32 = widths.iter().sum::<f32>() + 2.0 * COLUMN_GAP;
        let note = match &listing.error {
            Some(e) => Some((e.clone(), palette::RED)),
            None if listing.count() == 0 => Some(("empty directory".to_string(), palette::COMMENT)),
            None => None,
        };
        let (mut clicked, mut toggled) = (None, None);
        let (text, colors) = (&mut self.text, &self.colors);
        let mut area = ScrollArea::vertical().auto_shrink([false; 2]).id_salt("listing");
        if let Some(y) = self.listing_scroll.take() {
            area = area.vertical_scroll_offset(y);
        }
        let shown = area.show_rows(ui, ROW_HEIGHT, n, |ui, range| {
            for i in range {
                let row = &listing.rows[i];
                let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_HEIGHT), Sense::click());
                let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                let line = Rect::from_center_size(rect.center(), Vec2::new(rect.width().min(LISTING_WIDTH), ROW_HEIGHT));
                let painter = ui.painter();
                if row.selected {
                    painter.rect_filled(line, 3.0, palette::SELECTION);
                } else if response.hovered() {
                    painter.rect_filled(line, 3.0, palette::CURRENT_LINE);
                }
                if cursor == Some(i) {
                    painter.rect_stroke(line, 3.0, Stroke::new(1.0, palette::COMMENT), egui::StrokeKind::Inside);
                }
                let x = line.min.x + 6.0 + row.depth as f32 * DEPTH_INDENT;
                // The button of a directory.
                if let Some(open) = row.expanded {
                    let button = Rect::from_center_size(pos2(x + FOLD_BUTTON / 2.0, line.center().y), Vec2::splat(FOLD_BUTTON));
                    let r = ui.interact(button, ui.scope_id().with(("toggle", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    let color = if r.hovered() { palette::FOREGROUND } else { palette::COMMENT };
                    ui.painter().add(fold_triangle(button.center(), !open, color));
                    let name = format!("{} {}{}", if open { "collapse" } else { "expand" }, row.entry.name, row.entry.suffix());
                    scene::record(ui.painter(), Role::Button, &name, button);
                    if r.clicked() {
                        toggled = Some(i);
                    }
                }
                // What is said of it, each column's text on its right.
                let look = Look::new(palette::COMMENT).mono().points(INFO_POINTS);
                let mut right = line.max.x - 8.0;
                for k in (0..3).rev() {
                    text.paint_at(ui.painter(), pos2(right, line.center().y), Align2::RIGHT_CENTER, &[(&infos[i][k], look)]);
                    right -= widths[k] + COLUMN_GAP;
                }
                // Its name, cut before them.
                let name_x = x + FOLD_BUTTON + 4.0;
                let end = (line.max.x - 8.0 - info_width - COLUMN_GAP).max(name_x);
                let clip = Rect::from_min_max(pos2(name_x, line.min.y), pos2(end, line.max.y));
                let plain = Look::new(palette::FOREGROUND).points(NAME_POINTS);
                let e = &row.entry;
                let mut spans: Vec<(&str, Look)> = vec![(&e.name, ls_look(colors.name(e))), (e.suffix(), plain)];
                if let Some(link) = &e.link {
                    spans.extend([(" -> ", plain), (link.target.as_str(), ls_look(colors.target(e))), (e.target_suffix(), plain)]);
                }
                text.paint_at(&ui.painter().with_clip_rect(clip), pos2(name_x, line.center().y), Align2::LEFT_CENTER, &spans);
                // The line, in the scene, by its entry's name.
                let named: String = spans.iter().map(|(s, _)| *s).collect();
                scene::record_item(ui.painter(), Item::new(Role::Row, named, line).selected(row.selected));
                if let Some((name, count)) = click_of(&response, modifiers) {
                    clicked = Some((name, count, i, response.interact_pointer_pos()));
                }
            }
        });
        if let Some((note, color)) = note {
            let at = pos2(room.center().x, room.min.y + n as f32 * ROW_HEIGHT + 24.0);
            self.text.paint_at(ui.painter(), at, Align2::CENTER_TOP, &[(&note, Look::new(color).points(NAME_POINTS))]);
        }
        // Once the cursor moved, its line shows.
        if cursor != self.listing_row {
            if let Some(c) = cursor {
                let (top, height, at) = (c as f32 * ROW_HEIGHT, shown.inner_rect.height(), shown.state.clamped_offset().y);
                if top < at {
                    self.listing_scroll = Some(top);
                } else if top + ROW_HEIGHT > at + height {
                    self.listing_scroll = Some(top + ROW_HEIGHT - height);
                }
                ui.ctx().request_repaint();
            }
            self.listing_row = cursor;
        }
        let layout = GuiLayout { layouts: &[] };
        let mut menu_at = None;
        if let Some(i) = toggled {
            self.editor.pointer_toggle(i, &layout);
        } else if let Some((name, count, i, at)) = clicked {
            menu_at = at;
            self.editor.pointer_row(&name, count, i, &layout);
        } else if let Some((name, count)) = click_of(&outside, modifiers) {
            menu_at = outside.interact_pointer_pos();
            self.editor.pointer_outside(&name, count, &layout);
        }
        if let Some(menu) = self.editor.menu.take()
            && let Some(at) = menu_at.or_else(|| ui.ctx().pointer_latest_pos())
        {
            self.menu = Some((at, menu));
            self.menus += 1;
        }
        // What it holds changes: it is read again (see `Editor::poll`).
        ui.ctx().request_repaint_after(Duration::from_secs(2));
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
        // Links to its places, from other documents (from itself, without a file).
        let me = self.editor.name.as_ref().map(|_| self.editor.short_name());
        let text = &mut self.text;
        let mut go = None;
        // Its items are things to click, in a menu.
        let tall = |ui: &mut egui::Ui| ui.spacing_mut().interact_size.y = theme::MENU_ITEM_HEIGHT;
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
                        let title = text.link(ui, &h.text);
                        if title.clicked() {
                            go = Some(Action::Goto(format!("#{}", h.slug)));
                        }
                        title.context_menu(|ui| {
                            tall(ui);
                            if text.menu_item(ui, "Go to Title", None) {
                                go = Some(Action::Goto(format!("#{}", h.slug)));
                            }
                            if text.menu_item(ui, "Copy Link to Title", None) {
                                let target = docs::Target { doc: me.clone(), loc: docs::Location::Anchor(h.slug.clone()) };
                                go = Some(Action::CopyText(target.to_string()));
                            }
                        });
                    });
                }
                let tasks: Vec<_> = semantics::tasks(source).into_iter().filter(|t| !t.done).collect();
                if !tasks.is_empty() {
                    heading(text, ui, "To do");
                    for t in &tasks {
                        let task = text.link(ui, &format!("\u{2610} {}", t.text));
                        if task.clicked() {
                            go = Some(Action::Goto(format!("@{}", t.line)));
                        }
                        task.context_menu(|ui| {
                            tall(ui);
                            if text.menu_item(ui, "Go to Task", None) {
                                go = Some(Action::Goto(format!("@{}", t.line)));
                            }
                            if text.menu_item(ui, "Check", None) {
                                go = Some(Action::ToggleCheck(Some(t.offset)));
                            }
                        });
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
                            go = Some(Action::Goto(format!("{target}@{}", link.line)));
                        }
                    }
                    let broken: Vec<_> = semantics::links(source).into_iter().filter_map(|l| self.index.check(&path, &l).map(|b| (l, b))).collect();
                    if !broken.is_empty() {
                        heading(text, ui, "Leading nowhere");
                        for (l, why) in broken {
                            if text.link(ui, &format!("{} \u{2192} {} ({why})", l.text, l.target)).clicked() {
                                go = Some(Action::Goto(format!("@{}", l.line)));
                            }
                        }
                    }
                }
            });
        });
        if let Some(action) = go {
            let layout = GuiLayout { layouts: &self.layouts };
            self.editor.run(&action, &layout);
        }
    }
}

/// Whether a document's name is a name of `~/nat` (not a path).
fn path_is_name(name: &str) -> bool {
    !name.starts_with('/')
}

/// Without arguments, opens the window; with them, runs the command they
/// name (see `natasha_cli`): installed as `natasha`, the program is both.
fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        return natasha_cli::run(&args);
    }
    match window() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// Opens the window, at ~/nat/first.nat (in $NATASHA_HOME instead of $HOME, when
/// set); the other documents are reached from it by links. The program
/// runs until its last window is closed (see `casement::run`).
fn window() -> Result<(), String> {
    let path = docs::first();
    let index = Index::docs(Some(&path));
    let editor = Editor::open_or_new(&path)?;
    // The app_id names the menu entry (data/natasha.desktop), so the desktop
    // shows its icon and groups the windows under it.
    let options = Options { app_id: "natasha".into(), first_size: [900.0, 760.0], other_size: [820.0, 600.0] };
    casement::run(Window::new(editor, Text::system()?, index), options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use casement::testing::Driver;
    use natasha_editor::Name;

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

    /// The window on a document, without a window (see `casement::testing`):
    /// frames run on the input given, a tenth of a second apart.
    struct Headless {
        app: Window,
        driver: Driver,
    }

    impl Headless {
        fn new(src: &str) -> Headless {
            Headless::of(Editor::from_source(src).unwrap())
        }

        fn of(editor: Editor) -> Headless {
            let index = Index::new(&std::env::temp_dir().join(format!("natasha-gui-{}", std::process::id())));
            let app = Window::new(editor, Text::system().expect("the window's fonts"), index);
            let mut h = Headless { app, driver: Driver::new() };
            h.frame(vec![]);
            h
        }

        fn frame(&mut self, events: Vec<Event>) -> egui::FullOutput {
            let app = &mut self.app;
            self.driver.frame(events, |ui| app.show(ui))
        }

        /// A click of a button at a place: moving there, pressing it and
        /// releasing it, a frame each, then the pointer gone (their outputs).
        fn click(&mut self, at: egui::Pos2, button: egui::PointerButton) -> egui::FullOutput {
            let app = &mut self.app;
            self.driver.click(at, button, |ui| app.show(ui))
        }

        /// A click on what shows `target` (see `casement::Scene::find`).
        fn click_text(&mut self, target: &str) -> Result<egui::FullOutput, String> {
            let app = &mut self.app;
            self.driver.click_text(target, |ui| app.show(ui))
        }

        fn right_click(&mut self, at: egui::Pos2) {
            self.click(at, egui::PointerButton::Secondary);
        }

        /// The labels of the menu showing.
        fn labels(&self) -> Vec<&'static str> {
            self.app.menu.as_ref().expect("a menu").1.iter().flatten().map(|i| i.label).collect()
        }

        /// Clicks the item of the menu showing that is `n`-th (from 0) of
        /// its first group.
        fn choose(&mut self, n: usize) -> egui::FullOutput {
            let id = egui::Id::unique(("context-menu", self.app.menus));
            let menu = self.driver.area_rect(id).expect("the menu shows");
            let y = menu.min.y + 6.0 + theme::MENU_ITEM_HEIGHT * (n as f32 + 0.5);
            self.click(pos2(menu.center().x, y), egui::PointerButton::Primary)
        }
    }

    #[test]
    fn pictures_opened_show_in_the_window() {
        let dir = std::env::temp_dir().join(format!("natasha-gui-picture-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("wide.png");
        casement::image::RgbaImage::from_pixel(3000, 100, casement::image::Rgba([255, 0, 0, 255])).save(&path).unwrap();
        let mut h = Headless::of(Editor::open_or_new(&path).unwrap());
        h.frame(vec![]);
        // Read as large as its file has it (its texture smaller), as wide
        // as the window at most.
        assert_eq!((h.app.pictures.pixels(&path), h.app.pictures.texture_size(&path)), (Some([3000, 100]), Some(Vec2::new(2048.0, 68.0))));
        assert!(h.driver.snapshot().contains(&format!("image \"{}\"", path.display())), "{}", h.driver.snapshot());
        // Not edited; its menu is that of going elsewhere.
        h.frame(vec![Event::Text("x".into())]);
        assert_eq!(h.app.editor.status, "a picture is only shown, not edited");
        h.right_click(pos2(450.0, 380.0));
        let labels = h.labels();
        assert!(labels.contains(&"Open…") && !labels.contains(&"Save"), "{labels:?}");
    }

    #[test]
    fn names_take_the_colors_of_ls() {
        use natasha_doc::lscolors::Color;
        assert_eq!(theme::term(Color::Ansi(4)), palette::BLUE);
        assert_eq!(theme::term(Color::Ansi(8)), palette::COMMENT);
        assert_eq!(theme::term(Color::Indexed(196)), Color32::from_rgb(255, 0, 0));
        assert_eq!(theme::term(Color::Indexed(232)), Color32::from_rgb(8, 8, 8));
        assert_eq!(theme::term(Color::Rgb(1, 2, 3)), Color32::from_rgb(1, 2, 3));
        let dir = ls_look(Sgr::parse("01;34"));
        assert_eq!((dir.color, dir.bold, dir.background), (palette::BLUE, true, None));
        let open = ls_look(Sgr::parse("30;42"));
        assert_eq!((open.color, open.background), (palette::BACKGROUND, Some(palette::GREEN)));
        let reversed = ls_look(Sgr::parse("07;31"));
        assert_eq!((reversed.color, reversed.background), (palette::BACKGROUND, Some(palette::RED)));
    }

    #[test]
    fn directories_listed_show_their_entries_and_open_them() {
        use egui::PointerButton::Primary;
        let dir = std::env::temp_dir().join(format!("natasha-gui-listing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/inner.txt"), "inner").unwrap();
        std::fs::write(dir.join("notes.txt"), "hello").unwrap();
        let mut h = Headless::of(Editor::open_or_new(&dir).unwrap());
        h.frame(vec![]);
        let cursor = |h: &Headless| {
            let l = h.app.editor.listing()?;
            l.cursor_row().map(|i| l.rows[i].entry.name.clone())
        };
        let rows = |h: &Headless| h.app.editor.listing().unwrap().rows.iter().map(|r| format!("{}{}", " ".repeat(r.depth), r.entry.name)).collect::<Vec<_>>();
        // Where each line is: a right click on it puts the cursor there.
        let mut at: HashMap<String, Vec<f32>> = HashMap::new();
        for k in 0..60 {
            let y = 20.0 + 3.0 * k as f32;
            h.right_click(pos2(450.0, y));
            h.app.menu = None;
            if let Some(name) = cursor(&h) {
                at.entry(name).or_default().push(y);
            }
        }
        let middle = |name: &str| at.get(name).map(|ys| (ys[0] + ys[ys.len() - 1]) / 2.0).unwrap_or_else(|| panic!("no line {name}: {at:?}"));
        let (sub, notes) = (middle("sub"), middle("notes.txt"));
        assert!(middle("..") < sub && sub < notes);
        assert!((notes - sub - ROW_HEIGHT).abs() < 4.0, "{at:?}");
        // On the left of its name, its button shows its entries under it.
        let button = (0..12).map(|k| pos2(16.0 + 2.0 * k as f32, sub)).find(|&p| {
            h.click(p, Primary);
            rows(&h).len() == 4 || h.app.editor.listing().is_some_and(|l| l.dir != dir)
        });
        assert!(button.is_some() && h.app.editor.listing().unwrap().dir == dir, "no button showing its entries");
        assert_eq!(rows(&h), ["..", "sub", " inner.txt", "notes.txt"]);
        // A click on a line opens its entry as Ctrl+O would, in a window of
        // its own; the directory stays in this one.
        h.click(pos2(450.0, notes + ROW_HEIGHT), Primary);
        assert_eq!(h.app.editor.windows.len(), 1, "{}", h.app.editor.status);
        let window = &h.app.editor.windows[0];
        assert!(window.is_text_file() && window.doc.text.text == "hello");
        assert_eq!(h.app.editor.listing().map(|l| l.dir.clone()), Some(dir.clone()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn right_clicks_show_menus_whose_items_run() {
        let mut h = Headless::new("hello world");
        // Below the text: at its end.
        let below = pos2(450.0, 600.0);
        h.right_click(below);
        assert_eq!(h.labels(), ["Paste", "Select All", "Add Anchor…", "Copy Link Here"]);
        // Pasting asks the window for what the system's clipboard has, which
        // comes as typed.
        let out = h.choose(0);
        assert!(h.app.menu.is_none());
        assert!(out.viewport_output.values().any(|v| v.commands.contains(&egui::ViewportCommand::RequestPaste)));
        h.frame(vec![Event::Paste("!".into())]);
        assert_eq!(h.app.editor.doc.body(), "hello world!");
        h.right_click(below);
        h.choose(1);
        assert_eq!(h.app.editor.selected_text(), "hello world!");
        // While it shows, keys are the menu's: Escape closes it, and typing
        // does not reach the document.
        h.right_click(below);
        assert_eq!(h.labels()[..3], ["Cut", "Copy", "Paste"]);
        h.frame(vec![Event::Text("z".into())]);
        let escape = Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        h.frame(vec![escape]);
        assert!(h.app.menu.is_none());
        assert_eq!((h.app.editor.doc.body(), h.app.editor.selected_text()), ("hello world!".to_string(), "hello world!".to_string()));
        // A right click elsewhere, while one shows, shows its own at once:
        // beside the column, the document's.
        h.right_click(below);
        h.right_click(pos2(10.0, 300.0));
        assert!(h.app.editor.selections().is_empty());
        assert_eq!(h.labels()[0], "New Document");
        h.frame(vec![]);
        assert!(h.driver.area_rect(egui::Id::unique(("context-menu", h.app.menus))).is_some());
    }

    #[test]
    fn right_clicks_on_the_text_are_on_what_is_clicked() {
        let mut h = Headless::new("<b>bold</b> words");
        // Down the start of the column, from above the text: on the bold
        // word, its menu (above it, nearest to it, the place before it).
        let found = (10..60).map(|k| pos2(80.0, 4.0 * k as f32)).find(|&at| {
            h.right_click(at);
            let bold = h.app.menu.is_some() && h.labels().contains(&"Remove Bold");
            h.app.menu = None;
            bold
        });
        assert!(found.is_some(), "no click on the bold word");
        assert_eq!(h.app.editor.view().blocks.len(), 1);
    }

    #[test]
    fn prompts_take_clicks_and_the_wheel() {
        use egui::PointerButton::Primary;
        let mut h = Headless::new("hello");
        let margin = h.driver.ctx.global_style().spacing.menu_margin;
        // Without a cursor, a tag is the document's: no_date, hidden or read_only.
        let ask = |h: &mut Headless| {
            h.app.editor.run(&Action::Prompt(natasha_editor::PromptKind::Tag), &natasha_editor::NoLayout);
            h.frame(vec![]);
            h.frame(vec![]);
            h.driver.area_rect(egui::Id::unique("prompt")).expect("the prompt shows")
        };
        let prompt = |h: &Headless| h.app.editor.prompt.clone().expect("a question");
        let r = ask(&mut h);
        assert!(r.width() < 900.0 && r.height() < 200.0, "{r:?}");
        assert_eq!(prompt(&h).matches.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["no_date", "hidden", "read_only", "manual_scansion"]);
        // The wheel over the box chooses the next match (turned down), and
        // the one before, stopping at the first.
        let wheel = |dy: f32| Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: Vec2::new(0.0, dy),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        };
        h.frame(vec![Event::PointerMoved(r.center())]);
        h.frame(vec![wheel(-1.0)]);
        assert_eq!(prompt(&h).selected, Some(1));
        h.frame(vec![wheel(3.0)]);
        assert_eq!(prompt(&h).selected, Some(0));
        // A click on a match (the last one) answers with it.
        h.click(pos2(r.center().x, r.max.y - margin.bottom as f32 - 3.0), Primary);
        assert!(h.app.editor.prompt.is_none());
        assert_eq!(h.app.editor.doc.meta("tags"), Some("manual_scansion"));
        // A click on the line places its caret: on the question, before
        // what is typed; past its end, on its row, after it.
        let r = ask(&mut h);
        h.frame(vec![Event::Text("ab".into())]);
        assert_eq!(prompt(&h).cursor, 2);
        let line = r.min.y + margin.top as f32 + 4.0;
        h.click(pos2(r.min.x + margin.left as f32 + 2.0, line), Primary);
        assert_eq!(prompt(&h).cursor, 0);
        h.click(pos2(r.max.x - margin.right as f32 - 2.0, line), Primary);
        assert_eq!(prompt(&h).cursor, 2);
        // A click anywhere else drops the question, and does nothing else.
        h.click(pos2(450.0, 700.0), Primary);
        assert!(h.app.editor.prompt.is_none());
        assert!(h.app.editor.selections().is_empty());
        assert_eq!(h.app.editor.doc.body(), "hello");
    }

    #[test]
    fn only_the_blocks_in_sight_are_drawn_and_the_others_take_their_room() {
        let src: Vec<String> = (1..=400).map(|n| format!("line {n}")).collect();
        let mut h = Headless::new(&src.join("\n"));
        let blocks = |h: &Headless| -> Vec<String> {
            h.driver.snapshot().lines().filter_map(|l| l.strip_prefix("block \"")?.split('"').next().map(String::from)).collect()
        };
        let shown = blocks(&h);
        assert_eq!(shown.first().map(String::as_str), Some("line 1"));
        assert!(shown.len() > 10 && shown.len() < 100, "{shown:?}");
        // At the end, the last ones, where they would be: a click on one
        // places the cursor in it.
        let app = &mut h.app;
        h.driver.keys(&["Ctrl+End"], |ui| app.show(ui)).unwrap();
        // The scroll goes there in a few frames.
        let settle = |h: &mut Headless| {
            for _ in 0..5 {
                h.frame(vec![]);
            }
        };
        settle(&mut h);
        let shown = blocks(&h);
        assert_eq!(shown.last().map(String::as_str), Some("line 400"), "{shown:?}");
        assert!(!shown.contains(&"line 1".to_string()));
        h.click_text("line 390").unwrap();
        let (b, _) = h.app.editor.cursor_location().unwrap();
        assert_eq!(h.app.editor.view().blocks[b].text(), "line 390");
        // Back at the start, as it was.
        let app = &mut h.app;
        h.driver.keys(&["Ctrl+Home"], |ui| app.show(ui)).unwrap();
        settle(&mut h);
        assert_eq!(blocks(&h).first().map(String::as_str), Some("line 1"));
        assert!(!h.app.editor.modified());
    }

    #[test]
    fn the_syllables_of_a_verse_show_their_places_over_them() {
        let h = Headless::new("<verse>\nAs‧ˈ ar‧mas‧ e os‧ ba‧ˈrões‧ as‧si‧na‧ˈla‧dos\nAs armas\n</verse>\n");
        let snapshot = h.driver.snapshot();
        // What shows each text, by its place: (text, x, y).
        let texts: Vec<(String, f32, f32)> = snapshot
            .lines()
            .filter_map(|l| {
                let rest = l.strip_prefix("text \"")?;
                let (text, at) = rest.split_once("\" at ")?;
                let (x, rest) = at.split_once(',')?;
                let y = rest.split(' ').next()?;
                Some((text.to_string(), x.parse().ok()?, y.parse().ok()?))
            })
            .collect();
        let block = snapshot.lines().find(|l| l.starts_with("block \"As")).expect("the verse");
        let top: f32 = block.split(" at ").nth(1).and_then(|a| a.split(',').nth(1)).and_then(|y| y.split(' ').next()).unwrap().parse().unwrap();
        // Its places, 1 to 10, over the line scanned (at the top of the
        // verse, above its text), one after the other; none over the line
        // not scanned; its count on its right.
        let places: Vec<&(String, f32, f32)> = texts.iter().filter(|(_, _, y)| *y < top + 8.0).collect();
        let want: Vec<String> = (1..=10).map(|n| n.to_string()).collect();
        assert_eq!(places.iter().map(|(t, ..)| t.clone()).collect::<Vec<_>>(), want, "{snapshot}");
        assert!(places.windows(2).all(|w| w[0].1 < w[1].1), "{snapshot}");
        assert_eq!(texts.len(), 11, "{snapshot}");
    }

    #[test]
    fn the_find_bar_finds_highlights_and_takes_clicks() {
        let mut h = Headless::new("a ferret and a ferret");
        let app = &mut h.app;
        h.driver.keys(&["Ctrl+F"], |ui| app.show(ui)).unwrap();
        let app = &mut h.app;
        h.driver.type_text("ferret", |ui| app.show(ui));
        h.frame(vec![]);
        let snapshot = h.driver.snapshot();
        for line in ["input \"find: ferret\"", "label \"1 of 2\"", "button \"match case\""] {
            assert!(snapshot.contains(line), "{line} not in {snapshot}");
        }
        assert_eq!(h.app.editor.found_ranges().len(), 2);
        // Its buttons: the next match, an option turned on.
        h.click_text("button:next match").unwrap();
        assert_eq!(h.app.editor.find_count(), Some((Some(1), 2)));
        h.click_text("button:match case").unwrap();
        assert!(h.app.editor.find.as_ref().unwrap().case);
        assert!(h.driver.find("button:match case").unwrap().selected);
        // A click in the document leaves it the keys, the bar still shown.
        h.click_text("block:a ferret").unwrap();
        assert!(!h.app.editor.find_focused(), "{}", h.driver.snapshot());
        assert!(h.driver.snapshot().contains("input \"find: ferret\""));
        // Replacing shows the replacement.
        h.click_text("button:toggle replace").unwrap();
        assert!(h.driver.snapshot().contains("button \"replace all\""), "{}", h.driver.snapshot());
        // Its field under the query's.
        let x = |h: &Headless, t: &str| h.driver.find(t).unwrap().rect.min.x;
        assert_eq!(x(&h, "input:find: ferret"), x(&h, "input:replace: "));
        h.click_text("button:close the find bar").unwrap();
        assert!(!h.driver.snapshot().contains("input \"find"));
    }

    #[test]
    fn agents_read_the_window_and_drive_it_by_what_it_shows() {
        let mut h = Headless::new("<h1>Title</h1>\nbody\n<h1>Next</h1>");
        let snapshot = h.driver.snapshot();
        for line in ["menu \"Edit\"", "block \"Title\"", "block \"body\"", "block \"Next\"", "label \"3 words\""] {
            assert!(snapshot.contains(line), "no {line} in\n{snapshot}");
        }
        // A click on a block places the cursor in it (past its text, at
        // the middle of the column); what is typed goes there.
        h.click_text("body").unwrap();
        h.frame(vec![Event::Text("!".into())]);
        assert_eq!(h.app.editor.doc.body(), "<h1>Title</h1>\nbody!\n<h1>Next</h1>");
        // The items of the menu bar, by their names.
        h.click_text("Edit").unwrap();
        assert_eq!(h.driver.find("Select All").map(|i| (i.role, i.detail.is_some())), Ok((Role::MenuItem, true)));
        h.click_text("Select All").unwrap();
        assert_eq!(h.app.editor.selected_text(), "Title\nbody!\nNext");
        // The pointer on a title shows its button, which folds it.
        let title = h.driver.place("block:Title").unwrap();
        h.frame(vec![Event::PointerMoved(title)]);
        h.click_text("fold Title").unwrap();
        assert!(h.app.editor.doc.body().starts_with("<h1 folded>"), "{}", h.app.editor.doc.body());
        assert!(h.driver.snapshot().contains("button \"unfold Title"), "{}", h.driver.snapshot());
    }

    #[test]
    fn buttons_beside_lines_fold_them() {
        use egui::PointerButton::Primary;
        let mut h = Headless::new("<h1>Title</h1>\nbody\n<h1>Next</h1>");
        let folded = |h: &Headless| h.app.editor.doc.body().starts_with("<h1 folded>");
        // The row of the title: the middle of where a right click is on it.
        let on_title: Vec<f32> = (5..60)
            .map(|k| 2.0 * k as f32)
            .filter(|&y| {
                h.right_click(pos2(450.0, y));
                let on = h.app.menu.as_ref().is_some_and(|(_, m)| m.iter().flatten().any(|i| i.label == "Copy Link to Title"));
                h.app.menu = None;
                on
            })
            .collect();
        let row = (on_title.first().expect("a right click on the title") + on_title.last().unwrap()) / 2.0;
        // On its left, beside the column, its button folds it.
        let at = (0..30).map(|k| pos2(20.0 + 4.0 * k as f32, row)).find(|&at| {
            h.click(at, Primary);
            folded(&h)
        });
        let at = at.expect("a button folding the title");
        assert_eq!(h.app.editor.view().plain(), "Title \u{2026}\nNext");
        // Folded, it shows its button still, which unfolds it.
        h.click(at, Primary);
        assert!(!folded(&h));
        assert_eq!(h.app.editor.view().plain(), "Title\nbody\nNext");
    }

    #[test]
    fn buttons_in_corners_run_blocks_of_shell() {
        use egui::PointerButton::Primary;
        let dir = std::env::temp_dir().join(format!("natasha-gui-run-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = format!("<meta tangle-dir=\"{}\"/>\n<pre lang=\"sh\">\npwd\n</pre>\ntext\n<pre lang=\"rust\">\nfn main() {{}}\n</pre>", dir.display());
        let mut h = Headless::new(&src);
        h.app.editor.name = Some(dir.join("doc.nat"));
        h.frame(vec![]);
        // Only the block of shell has one.
        let buttons: Vec<_> = (0..h.app.editor.view().blocks.len()).filter_map(|i| h.app.editor.run_button(i)).collect();
        assert_eq!(buttons.len(), 1);
        // In its top right corner, the pointer on it points.
        let hovered = |h: &mut Headless, at| h.frame(vec![Event::PointerMoved(at)]).platform_output.cursor_icon == egui::CursorIcon::PointingHand;
        let at = (0..60).flat_map(|y| (0..30).map(move |x| pos2(860.0 - 3.0 * x as f32, 3.0 * y as f32))).find(|&at| hovered(&mut h, at));
        let at = at.expect("a button running the block");
        h.click(at, Primary);
        let status = &h.app.editor.status;
        assert!(status.starts_with("running ") && status.ends_with("@1 (sh)"), "{status}");
        // It places no cursor, and its output has a window of its own.
        assert!(h.app.editor.selections().is_empty());
        assert_eq!(h.app.editor.windows.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_window_showing_a_file_takes_it_in_place_of_a_new_one() {
        let dir = std::env::temp_dir().join(format!("natasha-gui-take-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("shown.txt"), "one\ntwo\nthree\n").unwrap();
        std::fs::write(dir.join("other.txt"), "other\n").unwrap();
        let mut editor = Editor::from_source("<a href=\"./shown.txt@3\">there</a>\n").unwrap();
        editor.name = Some(dir.join("doc.nat"));
        let mut asker = Headless::of(editor);
        let mut shower = Headless::of(Editor::open_or_new(&dir.join("shown.txt")).unwrap());
        // Followed in a window of its own: the window showing it goes there.
        asker.app.editor.run(&Action::GotoInWindow("./shown.txt@3".into()), &natasha_editor::NoLayout);
        let asked = asker.app.opened().pop().expect("a window asked for");
        assert!(shower.app.take(asked).is_ok());
        assert_eq!(shower.app.editor.cursor(), Some(Pos::Text(natasha_doc::text::At::new(8, 0))));
        asker.app.taken(&shower.app);
        assert!(asker.app.editor.status.ends_with("shown.txt was open in another window, raised"), "{}", asker.app.editor.status);
        shower.frame(vec![]);
        // Another file is given back, to open in a window of its own.
        asker.app.editor.run(&Action::GotoInWindow("./other.txt".into()), &natasha_editor::NoLayout);
        let asked = asker.app.opened().pop().expect("a window asked for");
        assert!(shower.app.take(asked).is_err_and(|w| w.editor.short_name().ends_with("other.txt")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn outputs_of_blocks_of_shell_have_windows_of_their_own() {
        let dir = std::env::temp_dir().join(format!("natasha-gui-windows-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = format!("<meta tangle-dir=\"{}\"/>\n<pre lang=\"sh\">\necho one; sleep 0.3; echo two\n</pre>", dir.display());
        // Each window with a context of its own, as on the desktop (see `casement::run`).
        let window = |w: Window| (w, Driver::new());
        let frame = |(w, driver): &mut (Window, Driver)| {
            let out = driver.frame(vec![], |ui| w.frame(ui));
            out.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.repaint_delay)
        };
        let mut editor = Editor::from_source(&src).unwrap();
        editor.name = Some(dir.join("doc.nat"));
        let mut main = window(Window::new(editor, Text::system().unwrap(), Index::new(&dir)));
        let at = main.0.editor.doc.text.text.find("echo").unwrap();
        main.0.editor.run(&Action::RunBlock(Some(at)), &natasha_editor::NoLayout);
        frame(&mut main);
        // What the desktop opens in a window of its own.
        let opened = main.0.opened();
        assert_eq!(opened.len(), 1);
        let mut output = window(opened.into_iter().next().unwrap());
        assert!(output.0.title.starts_with("Natasha \u{2014} shell/"), "{}", output.0.title);
        let shown = |w: &(Window, Driver)| w.0.editor.doc.body();
        // What it prints shows as it prints it: its window is drawn again
        // and again while it runs.
        let start = Instant::now();
        let mut one_alone = false;
        while output.0.editor.running() {
            assert!(start.elapsed() < Duration::from_secs(10), "it never ended");
            let again = frame(&mut output);
            if output.0.editor.running() {
                assert!(again.is_some_and(|d| d <= Duration::from_millis(100)), "{again:?}");
            }
            one_alone |= shown(&output).contains("one") && !shown(&output).contains("two");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(one_alone, "its first line never showed alone");
        assert!(shown(&output).ends_with("<pre>\none\ntwo\n</pre>\nexit status 0"), "{}", shown(&output));
        // The first window stays on its document.
        frame(&mut main);
        assert_eq!(main.0.editor.short_name(), dir.join("doc.nat").display().to_string());
        let _ = std::fs::remove_dir_all(&dir);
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
