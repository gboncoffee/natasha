//! `sw-gui`: the WYSIWYG window of The Software.
//!
//! The window has no key bindings or buttons of its own: it turns input events
//! into key names (see `sw_editor::keys`) and lets the document decide what
//! they do. It draws the editor's view and provides layout for vertical motion.

mod atlas;
mod theme;

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::time::Duration;

use eframe::egui::{self, Align2, CentralPanel, Color32, Event, FontId, Panel, Rect, ScrollArea, Sense, Shape, Stroke, Vec2, pos2};
use sw_editor::keys::key_event_name;
use sw_editor::{BlockKind, Editor, Highlight, Layout, Markup, Pos, View};
use sw_text::{FamilyId, FontStyle, FontSystem, Span, SpanStyle, TextLayout};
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

/// A mouse drag in progress: the button (named like clicks), where it
/// started and where it was last reported, as `(block, display)`.
type Drag = (String, (usize, usize), (usize, usize));

/// What a window shows: a document being edited, and what was laid out for it.
struct Pane {
    editor: Editor,
    layouts: Vec<Rc<TextLayout>>,
    cache: HashMap<u64, Rc<TextLayout>>,
    last_cursor: Option<Pos>,
    drag: Option<Drag>,
}

impl Pane {
    fn new(editor: Editor) -> Pane {
        Pane { editor, layouts: vec![], cache: HashMap::new(), last_cursor: None, drag: None }
    }
}

/// The main window's pane is drawn from the `App`'s own fields; the panes of
/// other windows are swapped in to be drawn.
struct App {
    editor: Editor,
    fonts: FontSystem,
    atlas: atlas::Atlas,
    /// Layouts of the last frame, one per view block.
    layouts: Vec<Rc<TextLayout>>,
    /// Layouts by block content, width and scale, reused across frames.
    cache: HashMap<u64, Rc<TextLayout>>,
    last_cursor: Option<Pos>,
    drag: Option<Drag>,
    /// Other windows (`open_window`).
    windows: Vec<(egui::ViewportId, Pane)>,
    next_window: u64,
}

const MAX_WIDTH: f32 = 760.0;

/// Size of a block's text in points, and whether it is monospace.
/// The color of a kind of code.
fn syntax_color(kind: Highlight) -> Color32 {
    match kind {
        Highlight::Keyword => palette::PURPLE,
        Highlight::Definition => palette::BLUE,
        Highlight::Variable => palette::FOREGROUND,
        Highlight::Constructor | Highlight::Type => palette::YELLOW,
        Highlight::Constant => palette::ORANGE,
        Highlight::String => palette::GREEN,
        Highlight::Prose => palette::COMMENT,
        Highlight::Operator => palette::AQUA,
        Highlight::Hole => palette::RED,
    }
}

fn block_font(kind: BlockKind) -> (f32, bool) {
    match kind {
        BlockKind::Source | BlockKind::Code | BlockKind::Output => (11.0, true),
        BlockKind::Chips => (9.0, true),
        // A gap between cells is as tall as the space between blocks.
        BlockKind::Gap => (8.0, false),
        BlockKind::Error => (10.5, false),
        BlockKind::Paragraph => (12.0, false),
        BlockKind::Line(Markup::Heading(level), _) => (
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
    fn swap(&mut self, p: &mut Pane) {
        std::mem::swap(&mut self.editor, &mut p.editor);
        std::mem::swap(&mut self.layouts, &mut p.layouts);
        std::mem::swap(&mut self.cache, &mut p.cache);
        std::mem::swap(&mut self.last_cursor, &mut p.last_cursor);
        std::mem::swap(&mut self.drag, &mut p.drag);
    }

    fn handle_input(&mut self, ctx: &egui::Context) {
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
        let size = self.fonts.px(points, ppp);
        let base_family = if mono { FamilyId::MONO } else { FamilyId::SANS };
        let base_color = match block.kind {
            BlockKind::Output => palette::GREEN,
            BlockKind::Error => palette::RED,
            _ => palette::FOREGROUND,
        };
        let spans: Vec<Span> = block
            .runs
            .iter()
            .map(|run| {
                let s = &run.style;
                let code = mono || s.code || s.chip;
                let family = match &s.font {
                    _ if code => FamilyId::MONO,
                    Some(name) => self.fonts.family_id(name),
                    None => base_family,
                };
                let size = match s.size {
                    _ if code && !mono => (size * 0.85).round(),
                    Some(points) => self.fonts.px(points as f32, ppp).round(),
                    None => size,
                };
                let mut style = SpanStyle {
                    font: FontStyle { family, bold: s.bold, italic: s.italic },
                    size,
                    color: rgba(base_color),
                    background: s.background,
                    underline: s.underline,
                    strike: s.strike,
                };
                if matches!(block.kind, BlockKind::Paragraph | BlockKind::Line(..)) {
                    // Text computed by code is told apart unless the document colors it.
                    if s.computed {
                        style.color = rgba(palette::BLUE);
                    }
                    if let Some(c) = s.color {
                        style.color = c;
                    }
                    // Code of an open cell shown inside text.
                    if s.code {
                        style.color = rgba(palette::ORANGE);
                        style.background = Some(rgba(palette::SURFACE));
                    }
                }
                if s.marker {
                    style.color = rgba(palette::COMMENT);
                }
                if s.chip {
                    style.color = rgba(palette::COMMENT);
                    style.background = Some(rgba(palette::CURRENT_LINE));
                }
                if s.link {
                    style.color = rgba(palette::AQUA);
                } else if s.button.is_some() && !s.marker {
                    style.color = rgba(palette::AQUA);
                    style.background = Some(rgba(palette::SELECTION));
                }
                if let Some(kind) = s.syntax {
                    style.color = rgba(syntax_color(kind));
                }
                Span { text: &run.text, style }
            })
            .collect();
        let spans = if spans.is_empty() {
            let font = FontStyle { family: base_family, bold: false, italic: false };
            let style = SpanStyle { font, size, color: rgba(base_color), background: None, underline: false, strike: false };
            vec![Span { text: "", style }]
        } else {
            spans
        };
        let layout = Rc::new(TextLayout::new(&mut self.fonts, &spans, width_px));
        next.insert(key, layout.clone());
        layout
    }

    fn document(&mut self, ui: &mut egui::Ui) {
        let view = self.editor.view().clone();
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
        // Clicks that land on no block are outside the document's text.
        let outside = ui.interact(ui.clip_rect(), ui.scope_id().with("outside"), Sense::click());
        // Whole physical pixels: glyphs must land on the pixel grid.
        let snap = |v: f32| (v * ppp).round() / ppp;
        for (i, block) in view.blocks.iter().enumerate() {
            let pad = if matches!(block.kind, BlockKind::Source | BlockKind::Code) { 8.0 } else { 0.0 };
            let layout = self.layout_block(&view, i, ((width - 2.0 * pad) * ppp).floor(), ppp, &mut next_cache);
            let size = Vec2::new(layout.width / ppp, layout.height / ppp) + Vec2::splat(2.0 * pad);
            let (rect, response) = ui.allocate_exact_size(Vec2::new(width.max(size.x), size.y.ceil()), Sense::click_and_drag());
            let origin = pos2(snap(rect.min.x + pad), snap(rect.min.y + pad));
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
            let painter = ui.painter();
            if block.kind == BlockKind::Source {
                painter.rect_filled(rect, 4.0, palette::SURFACE);
                painter.rect_stroke(rect, 4.0, Stroke::new(1.0, palette::SELECTION), egui::StrokeKind::Inside);
            }
            if block.kind == BlockKind::Code {
                painter.rect_filled(rect, 4.0, palette::SURFACE);
            }
            if block.kind == BlockKind::Output {
                painter.rect_filled(rect.expand(4.0), 3.0, palette::SURFACE);
            }
            if ui.is_rect_visible(rect) {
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
                let mesh = self.atlas.mesh(&self.fonts, ui.ctx(), &layout, origin, ppp);
                ui.painter().add(Shape::mesh(mesh));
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
                let (x, top, h) = layout.caret(d);
                let min = origin + Vec2::new(x / ppp, top / ppp);
                let caret = Rect::from_min_size(pos2(snap(min.x), min.y), Vec2::new(1.5, h / ppp));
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
            // A gap line takes the place of the space between blocks.
            let next_is_gap = view.blocks.get(i + 1).is_some_and(|b| b.kind == BlockKind::Gap);
            // The items of a list are on lines one after the other.
            let is_item = |k: BlockKind| {
                matches!(k, BlockKind::Line(Markup::Bullet { .. } | Markup::Numbered { .. } | Markup::Check { .. }, _))
            };
            let next_is_item = view.blocks.get(i + 1).is_some_and(|b| is_item(b.kind));
            ui.add_space(match block.kind {
                _ if next_is_gap => 0.0,
                k if is_item(k) && next_is_item => 0.0,
                BlockKind::Gap => 0.0,
                BlockKind::Chips => 6.0,
                _ => 12.0,
            });
            layouts.push(layout);
        }
        self.atlas.upload(ui.ctx());
        if let Some(at) = popup_at {
            self.suggestions(ui.ctx(), at);
        }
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
        } else if let Some((name, count)) = click_of(&outside, modifiers) {
            self.editor.pointer_outside(&name, count, &layout);
        }
    }
}

impl App {
    /// The expansions offered for what is typed at the main cursor, the
    /// selected one highlighted.
    fn suggestions(&self, ctx: &egui::Context, at: egui::Pos2) {
        let suggestions = self.editor.suggestions();
        if suggestions.is_empty() {
            return;
        }
        let selected = self.editor.suggestion_index().min(suggestions.len() - 1);
        egui::Area::new(egui::Id::unique("suggestions")).fixed_pos(at).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                for (i, e) in suggestions.iter().enumerate() {
                    let prefix = if e.prose { "\\" } else { "" };
                    let text = egui::RichText::new(format!("{prefix}{}   {}", e.name, e.template)).monospace();
                    let text = if i == selected { text.color(palette::FOREGROUND).background_color(palette::SELECTION) } else { text.color(palette::COMMENT) };
                    ui.label(text);
                }
            });
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.window(ui);
        if self.editor.quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        // Documents opened in new windows, by any window.
        let mut opened: Vec<std::path::PathBuf> = std::mem::take(&mut self.editor.new_windows);
        for (_, p) in &mut self.windows {
            opened.append(&mut p.editor.new_windows);
        }
        for path in opened {
            match Editor::open_or_new(&path) {
                Ok(editor) => {
                    self.next_window += 1;
                    let id = egui::ViewportId::from_hash_of(("window", self.next_window));
                    self.windows.push((id, Pane::new(editor)));
                }
                Err(e) => self.editor.status = e,
            }
        }
        let mut windows = std::mem::take(&mut self.windows);
        windows.retain_mut(|(id, pane)| {
            let title = format!("The Software — {}", pane.editor.short_name());
            let builder = egui::ViewportBuilder::default().with_inner_size([760.0, 640.0]).with_title(title);
            ctx.show_viewport_immediate(*id, builder, |ui, _| {
                self.swap(pane);
                self.window(ui);
                let close = ui.input(|i| i.viewport().close_requested()) || self.editor.quit;
                self.swap(pane);
                !close
            })
        });
        windows.append(&mut self.windows);
        self.windows = windows;
    }
}

impl App {
    /// Draws the window of the current pane and handles its input.
    fn window(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.editor.poll();
        self.handle_input(&ctx);

        let buttons: Vec<String> = self.editor.engine.document().buttons.iter().map(|(l, _)| l.to_string()).collect();
        if !buttons.is_empty() {
            Panel::top("buttons").show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for label in &buttons {
                        if ui.button(label).clicked() {
                            let layout = GuiLayout { layouts: &self.layouts };
                            self.editor.click(label, &layout);
                        }
                    }
                });
            });
        }

        if let Some(p) = &self.editor.prompt {
            // The line asked for, with its caret.
            Panel::bottom("prompt").show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(palette::YELLOW, &*p.question);
                    let (before, after) = p.text.split_at(p.cursor);
                    ui.colored_label(palette::FOREGROUND, egui::RichText::new(format!("{before}\u{258F}{after}")).monospace());
                });
            });
        }

        Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.colored_label(palette::FOREGROUND, self.editor.short_name());
                let engine = &self.editor.engine;
                let mut dates = vec![];
                if let Some(t) = engine.meta("creation") {
                    dates.push(format!("created {}", sw_core::docs::short_time(t)));
                }
                if let Some(t) = engine.meta("modification") {
                    dates.push(format!("modified {}", sw_core::docs::short_time(t)));
                }
                if !dates.is_empty() {
                    ui.colored_label(palette::COMMENT, dates.join(" · "));
                }
                let depth = self.editor.depth();
                if depth > 0 {
                    ui.colored_label(palette::COMMENT, format!("(visited, {depth} to return to)"));
                }
                let errors = self.editor.engine.diagnostics().len();
                if errors > 0 {
                    ui.colored_label(palette::RED, format!("{errors} error(s)"));
                }
                if self.editor.source.is_some() {
                    ui.colored_label(palette::YELLOW, "editing source");
                }
                if self.editor.structure.is_some() {
                    ui.colored_label(palette::YELLOW, "editing structure");
                }
                ui.colored_label(palette::AQUA, &self.editor.status);
            });
        });

        CentralPanel::default().show(ui, |ui| {
            ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
                ui.add_space(16.0);
                self.document(ui);
                if self.editor.view().blocks.is_empty() {
                    ui.painter().text(
                        ui.max_rect().center_top() + Vec2::new(0.0, 40.0),
                        Align2::CENTER_TOP,
                        "empty document",
                        FontId::proportional(16.0),
                        palette::COMMENT,
                    );
                }
            });
        });

        if std::mem::take(&mut self.editor.copied) {
            ctx.copy_text(self.editor.clipboard.clone());
        }
        // Output of shell commands arrives from other threads.
        ctx.request_repaint_after(Duration::from_millis(300));
    }
}

fn main() -> eframe::Result {
    if std::env::args().len() > 1 {
        eprintln!(
            "usage: sw-gui\n\nOpens ~/sw/first.sw (in $SW_HOME instead of $HOME, when set). The other\ndocuments live in ~/sw too, and are reached from it by links."
        );
        std::process::exit(2);
    }
    let path = sw_core::docs::first();
    let editor = match Editor::open_or_new(&path) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([900.0, 760.0]).with_title("The Software — first"),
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
                fonts,
                atlas: atlas::Atlas::new(),
                layouts: vec![],
                cache: HashMap::new(),
                last_cursor: None,
                drag: None,
                windows: vec![],
                next_window: 0,
            }))
        }),
    )
}
