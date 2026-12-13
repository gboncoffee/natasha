//! The window's own text (menus, status bar, prompt, suggestions, panel,
//! labels of code) laid out and drawn by `natasha-text`, like the document's,
//! instead of by egui's text engine.
//!
//! egui still lays out the widgets: a piece of text takes the room its
//! layout needs, and is drawn from the glyph atlas on the pixel grid.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use egui::{self, Align2, Atom, Color32, CursorIcon, Painter, Pos2, Rect, Response, Sense, Shape, Ui, Vec2, pos2, vec2};
use natasha_text::{FamilyId, FontStyle, FontSystem, Span, SpanStyle, TextLayout};

use crate::atlas::Atlas;
use crate::theme::{self, palette};

/// Look of a piece of the window's text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// Size in points.
    pub points: f32,
    pub mono: bool,
    pub color: Color32,
    pub underline: bool,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    /// The color behind it, if any.
    pub background: Option<Color32>,
}

impl Look {
    /// The window's proportional text, in `color`.
    pub const fn new(color: Color32) -> Look {
        Look { points: theme::UI_POINTS, mono: false, color, underline: false, bold: false, italic: false, strike: false, background: None }
    }

    pub const fn mono(self) -> Look {
        Look { mono: true, ..self }
    }

    pub const fn points(self, points: f32) -> Look {
        Look { points, ..self }
    }

    fn span_style(self, fonts: &FontSystem, ppp: f32) -> SpanStyle {
        let family = if self.mono { FamilyId::MONO } else { FamilyId::SANS };
        SpanStyle {
            font: FontStyle { family, bold: self.bold, italic: self.italic },
            size: fonts.px(self.points, ppp),
            color: self.color.to_srgba_unmultiplied(),
            background: self.background.map(|c| c.to_srgba_unmultiplied()),
            underline: self.underline,
            strike: self.strike,
        }
    }
}

/// Fonts and glyph atlas of all the text of the window, with the layouts of
/// the window's own text kept while it is shown.
pub struct Text {
    pub fonts: FontSystem,
    pub atlas: Atlas,
    /// Layouts by content, look, width and scale: those of the last frame,
    /// and those used in this one.
    last: HashMap<u64, Rc<TextLayout>>,
    shown: HashMap<u64, Rc<TextLayout>>,
}

/// `p` moved to the nearest physical pixel.
fn snap(p: Pos2, ppp: f32) -> Pos2 {
    pos2((p.x * ppp).round() / ppp, (p.y * ppp).round() / ppp)
}

/// Size of a layout in points, in whole pixels: a box that shrinks to its
/// text gives it back at least the width it took.
fn size(layout: &TextLayout, ppp: f32) -> Vec2 {
    Vec2::new(layout.width.ceil(), layout.height.ceil()) / ppp
}

impl Text {
    pub fn new(fonts: FontSystem) -> Text {
        Text { fonts, atlas: Atlas::new(), last: HashMap::new(), shown: HashMap::new() }
    }

    /// `spans` laid out at `ppp` pixels per point, its lines wrapped at
    /// `width` points (an infinite width keeps it on one line).
    pub fn layout(&mut self, spans: &[(&str, Look)], width: f32, ppp: f32) -> Rc<TextLayout> {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (width.to_bits(), ppp.to_bits()).hash(&mut h);
        for (s, look) in spans {
            (s, look.points.to_bits(), look.mono, look.color, look.underline).hash(&mut h);
            (look.bold, look.italic, look.strike, look.background).hash(&mut h);
        }
        let key = h.finish();
        if let Some(l) = self.shown.get(&key).or_else(|| self.last.get(&key)) {
            let l = l.clone();
            self.shown.insert(key, l.clone());
            return l;
        }
        let spans: Vec<Span> = spans.iter().map(|&(text, look)| Span { text, style: look.span_style(&self.fonts, ppp) }).collect();
        // Rounded, not floored: text given back the width it took (see
        // `size`) must not wrap again, a pixel narrower each frame.
        let max_width = if width.is_finite() { (width * ppp).round() } else { f32::INFINITY };
        let layout = Rc::new(TextLayout::new(&mut self.fonts, &spans, max_width));
        self.shown.insert(key, layout.clone());
        layout
    }

    /// What draws `layout` with its top left corner at `origin`, moved to
    /// the pixel grid: its backgrounds, its glyphs and its underlines.
    pub fn shapes(&mut self, ctx: &egui::Context, layout: &TextLayout, origin: Pos2) -> Vec<Shape> {
        let ppp = ctx.pixels_per_point();
        let origin = snap(origin, ppp);
        let rect = |[x0, y0, x1, y1]: [f32; 4]| Rect::from_min_max(pos2(x0, y0) / ppp, pos2(x1, y1) / ppp).translate(origin.to_vec2());
        let color = |[r, g, b, a]: [u8; 4]| Color32::from_rgba_unmultiplied(r, g, b, a);
        let mut shapes: Vec<Shape> = layout.backgrounds.iter().map(|bg| Shape::rect_filled(rect(bg.rect), 0.0, color(bg.color))).collect();
        shapes.push(Shape::mesh(self.atlas.mesh(&self.fonts, ctx, layout, origin, ppp)));
        shapes.extend(layout.decorations.iter().map(|d| Shape::rect_filled(rect(d.rect), 0.0, color(d.color))));
        shapes
    }

    /// Width text wraps at in `ui`: what is left of a vertical layout; none
    /// in a horizontal one, where it stays on one line.
    fn wrap_width(ui: &Ui) -> f32 {
        if ui.layout().is_horizontal() { f32::INFINITY } else { ui.available_width() }
    }

    /// A label showing `spans`.
    pub fn label(&mut self, ui: &mut Ui, spans: &[(&str, Look)]) -> Response {
        self.laid_out_label(ui, spans).0
    }

    /// A label showing `spans`, and its layout (its top left corner at the
    /// label's): what is where in it.
    pub fn laid_out_label(&mut self, ui: &mut Ui, spans: &[(&str, Look)]) -> (Response, Rc<TextLayout>) {
        let ppp = ui.ctx().pixels_per_point();
        let layout = self.layout(spans, Self::wrap_width(ui), ppp);
        let (rect, response) = ui.allocate_exact_size(size(&layout, ppp), Sense::hover());
        if ui.is_rect_visible(rect) {
            ui.painter().extend(self.shapes(ui.ctx(), &layout, rect.min));
        }
        (response, layout)
    }

    /// A link: `s` in the link color, underlined under the pointer.
    pub fn link(&mut self, ui: &mut Ui, s: &str) -> Response {
        let ppp = ui.ctx().pixels_per_point();
        let width = Self::wrap_width(ui);
        let look = Look::new(ui.visuals().hyperlink_color);
        let layout = self.layout(&[(s, look)], width, ppp);
        let (rect, response) = ui.allocate_exact_size(size(&layout, ppp), Sense::click());
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        if ui.is_rect_visible(rect) {
            let layout = match response.hovered() {
                true => self.layout(&[(s, Look { underline: true, ..look })], width, ppp),
                false => layout,
            };
            ui.painter().extend(self.shapes(ui.ctx(), &layout, rect.min));
        }
        response
    }

    /// Rows of text one under the other, each a thing to click as wide as
    /// `ui` (as the widest row, unless `ui` was given a width): the
    /// `selected` one on a bar, the one under the pointer on a fainter one.
    /// The row clicked, if any.
    pub fn list(&mut self, ui: &mut Ui, rows: &[Vec<(String, Look)>], selected: Option<usize>) -> Option<usize> {
        let bars = ui.painter().add(Shape::Noop);
        let ys: Vec<_> = rows
            .iter()
            .map(|row| {
                let spans: Vec<(&str, Look)> = row.iter().map(|(s, look)| (s.as_str(), *look)).collect();
                self.label(ui, &spans).rect.y_range()
            })
            .collect();
        // A little wider than the text, into the margin around it.
        let x = ui.min_rect().x_range();
        let mut shapes = vec![];
        let mut clicked = None;
        for (i, y) in ys.into_iter().enumerate() {
            let bar = Rect::from_x_y_ranges(x, y).expand2(vec2(4.0, 0.0));
            let response = ui.interact(bar, ui.scope_id().with(("row", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if selected == Some(i) {
                shapes.push(Shape::rect_filled(bar, 2.0, palette::SELECTION));
            } else if response.hovered() {
                shapes.push(Shape::rect_filled(bar, 2.0, palette::CURRENT_LINE));
            }
            if response.clicked() {
                clicked = Some(i);
            }
        }
        ui.painter().set(bars, Shape::Vec(shapes));
        clicked
    }

    /// An atom of a widget (the title or an item of a menu) showing `s` on
    /// one line.
    pub fn atom<'a>(&mut self, ctx: &egui::Context, s: &str, look: Look) -> Atom<'a> {
        let ppp = ctx.pixels_per_point();
        let layout = self.layout(&[(s, look)], f32::INFINITY, ppp);
        let shapes = self.shapes(ctx, &layout, Pos2::ZERO);
        Atom::paint(size(&layout, ppp), move |ui, args| {
            let at = snap(args.rect.min, ppp).to_vec2();
            ui.painter().extend(shapes.iter().cloned().map(|mut s| {
                s.translate(at);
                s
            }));
        })
    }

    /// Draws `spans` on one line, placed by `align` around `at`.
    pub fn paint_at(&mut self, painter: &Painter, at: Pos2, align: Align2, spans: &[(&str, Look)]) {
        let ppp = painter.ctx().pixels_per_point();
        let layout = self.layout(spans, f32::INFINITY, ppp);
        let rect = align.anchor_size(at, size(&layout, ppp));
        painter.extend(self.shapes(painter.ctx(), &layout, rect.min));
    }

    /// Sends new glyphs to the GPU and forgets the layouts not shown in this
    /// frame. Call once per frame, after everything is drawn.
    pub fn end_frame(&mut self, ctx: &egui::Context) {
        self.atlas.upload(ctx);
        self.last = std::mem::take(&mut self.shown);
    }
}
