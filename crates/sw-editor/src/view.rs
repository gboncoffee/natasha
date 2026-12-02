//! The visual model of a document: blocks of styled runs, plus *stops*, the
//! positions where the cursor can be, each mapped to a place in the graph.

use std::rc::Rc;

use sw_core::Engine;
use sw_core::ir::CellId;
use sw_core::value::{Block, Inline, Item, Origin, Value};
use sw_graph::Node;

use crate::editor::SourceView;

/// A cursor position in the document model (also the language's `Position`).
pub use sw_core::value::Pos;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
    pub italic: bool,
    pub bold: bool,
    /// Monospace text (inline code, outputs, source).
    pub code: bool,
    /// A compact marker standing for a cell without visible content.
    pub chip: bool,
    /// Text computed by code (not editable in place).
    pub computed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub text: String,
    pub style: Style,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockKind {
    Heading(u8),
    Paragraph,
    /// Value of an expression cell that is not document content.
    Output,
    Error,
    /// The editable source of a cell.
    Source,
    /// A row of chips standing for consecutive cells without visible content.
    Chips,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ViewBlock {
    pub kind: BlockKind,
    pub runs: Vec<Run>,
    /// Length in characters.
    pub len: usize,
}

impl ViewBlock {
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
}

/// A place the cursor can be: a character position in a block, and what it means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stop {
    pub block: usize,
    /// Character index in the block's text.
    pub display: usize,
    pub pos: Pos,
    pub cell: CellId,
}

/// Characters `start..end` of a block show content computed by `cell`
/// (values, chips, outputs): they are edited through the cell's source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellSpan {
    pub block: usize,
    pub start: usize,
    pub end: usize,
    pub cell: CellId,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub blocks: Vec<ViewBlock>,
    /// In document order.
    pub stops: Vec<Stop>,
    pub computed: Vec<CellSpan>,
}

impl View {
    /// Plain text of the whole view, one block per line (for tests and debugging).
    pub fn plain(&self) -> String {
        self.blocks.iter().map(|b| b.text()).collect::<Vec<_>>().join("\n")
    }

    /// Index of the stop best representing `pos`.
    pub fn locate(&self, pos: Pos) -> Option<usize> {
        if let Some(i) = self.stops.iter().position(|s| s.pos == pos) {
            return Some(i);
        }
        match pos {
            Pos::Prose { node, offset } => {
                let candidates = self.stops.iter().enumerate().filter_map(|(i, s)| match s.pos {
                    Pos::Prose { node: n, offset: o } if n == node => Some((i, o)),
                    _ => None,
                });
                let (before, after): (Vec<_>, Vec<_>) = candidates.partition(|(_, o)| *o <= offset);
                before.into_iter().max_by_key(|(_, o)| *o).or_else(|| after.into_iter().min_by_key(|(_, o)| *o)).map(|(i, _)| i)
            }
            Pos::Source(offset) => self
                .stops
                .iter()
                .enumerate()
                .filter_map(|(i, s)| match s.pos {
                    Pos::Source(o) if o <= offset => Some((i, o)),
                    _ => None,
                })
                .max_by_key(|(_, o)| *o)
                .map(|(i, _)| i),
            Pos::Cell(c) => self.stops.iter().position(|s| s.cell == c),
        }
    }

    /// The cell whose computed content is at a position (including the
    /// position just after it).
    pub fn cell_at(&self, block: usize, display: usize) -> Option<CellId> {
        self.computed.iter().find(|s| s.block == block && s.start <= display && display <= s.end).map(|s| s.cell)
    }

    /// The stop of `block` whose display position is closest to `display`.
    pub fn nearest(&self, block: usize, display: usize) -> Option<usize> {
        self.stops
            .iter()
            .enumerate()
            .filter(|(_, s)| s.block == block)
            .min_by_key(|(_, s)| (s.display as isize - display as isize).unsigned_abs())
            .map(|(i, _)| i)
    }
}

enum Piece {
    Text { text: Rc<str>, origin: Option<Origin>, style: Style, cell: CellId },
    Chip { label: String, cell: CellId },
    /// A zero-width stop on a cell.
    Mark(CellId),
}

#[derive(Default)]
struct Builder {
    view: View,
    para: Vec<Piece>,
}

/// Builds the view of the engine's document. If `source` is open, that cell
/// is shown as its editable source.
pub fn build(engine: &Engine, source: Option<&SourceView>) -> View {
    let mut b = Builder::default();
    for &cell in engine.items() {
        let errors = engine.cell_errors(cell);
        let error_text = (!errors.is_empty())
            .then(|| errors.iter().map(|d| engine.format_diagnostic(cell, d)).collect::<Vec<_>>().join("; "));
        if let Some(src) = source
            && src.cell == cell
        {
            b.source(cell, src, error_text);
            continue;
        }
        if let Some(text) = error_text {
            b.simple(BlockKind::Error, cell, text);
            continue;
        }
        match engine.graph().get(cell) {
            Node::LetItem(binding) => b.chip(format!("let {}", binding.name), cell),
            Node::TypeItem(d) => b.chip(format!("type {}", d.name), cell),
            Node::ExprItem(_) => {
                let Some(v) = engine.cell_value(cell) else { continue };
                if !b.content(cell, v) {
                    let ty = engine.cell_type(cell).map(|t| t.to_string()).unwrap_or_default();
                    b.simple(BlockKind::Output, cell, format!("{v} : {ty}"));
                }
            }
            _ => {}
        }
    }
    b.flush_any();
    b.view
}

fn items_label(items: &[&Item]) -> String {
    match items {
        [Item::Key(k, _)] => format!("key {k}"),
        [Item::Button(l, _)] => format!("button {l}"),
        [Item::Handler(_)] => "on_event".into(),
        _ => format!("{} bindings", items.len()),
    }
}

impl Builder {
    fn has_chips(&self) -> bool {
        self.para.iter().any(|p| matches!(p, Piece::Chip { .. }))
    }

    fn chip(&mut self, label: String, cell: CellId) {
        if !self.has_chips() {
            self.flush(BlockKind::Paragraph);
        }
        self.para.push(Piece::Chip { label, cell });
    }

    /// Adds a piece of text content, ending a row of chips first.
    fn push(&mut self, p: Piece) {
        if self.has_chips() {
            self.flush(BlockKind::Chips);
        }
        self.para.push(p);
    }

    fn flush_any(&mut self) {
        let kind = if self.has_chips() { BlockKind::Chips } else { BlockKind::Paragraph };
        self.flush(kind);
    }

    /// Adds the content of a value; false if it is not document content.
    fn content(&mut self, cell: CellId, v: &Value) -> bool {
        match v {
            Value::Unit => self.chip("()".into(), cell),
            Value::Item(i) => self.chip(items_label(&[i]), cell),
            Value::Inline(i) => {
                let start = self.para.len();
                self.inline(i, cell, Style::default(), true);
                self.ensure_stop(start, cell);
            }
            Value::Block(bl) => {
                self.flush_any();
                let (kind, inline) = match &**bl {
                    Block::Heading(l, i) => (BlockKind::Heading(*l), i),
                    Block::Paragraph(i) => (BlockKind::Paragraph, i),
                };
                self.inline(inline, cell, Style::default(), false);
                self.ensure_stop(0, cell);
                self.flush(kind);
            }
            other => {
                let Some(xs) = other.as_list() else { return false };
                if xs.is_empty() || !xs.iter().all(|x| matches!(x, Value::Inline(_) | Value::Block(_) | Value::Item(_))) {
                    return false;
                }
                if xs.iter().all(|x| matches!(x, Value::Item(_))) {
                    let items: Vec<&Item> = xs.iter().filter_map(|x| if let Value::Item(i) = x { Some(&**i) } else { None }).collect();
                    self.chip(items_label(&items), cell);
                } else {
                    for x in &xs {
                        self.content(cell, x);
                    }
                }
            }
        }
        true
    }

    /// Cells whose content has no editable text still get a stop.
    fn ensure_stop(&mut self, from: usize, cell: CellId) {
        let has_stop = self.para[from.min(self.para.len())..]
            .iter()
            .any(|p| matches!(p, Piece::Text { origin: Some(_), .. } | Piece::Mark(_) | Piece::Chip { .. }));
        if !has_stop {
            let at = from.min(self.para.len());
            if at == self.para.len() {
                self.push(Piece::Mark(cell));
            } else {
                self.para.insert(at, Piece::Mark(cell));
            }
        }
    }

    fn inline(&mut self, i: &Inline, cell: CellId, style: Style, breaks: bool) {
        match i {
            Inline::Text(t, origin) => {
                let style = Style { computed: origin.is_none(), ..style };
                self.push(Piece::Text { text: t.clone(), origin: *origin, style, cell });
            }
            Inline::Break => {
                if breaks {
                    self.flush_any();
                } else {
                    self.push(Piece::Text { text: " ".into(), origin: None, style, cell });
                }
            }
            Inline::Italic(xs) => xs.iter().for_each(|x| self.inline(x, cell, Style { italic: true, ..style }, breaks)),
            Inline::Bold(xs) => xs.iter().for_each(|x| self.inline(x, cell, Style { bold: true, ..style }, breaks)),
            Inline::Code(c) => {
                let style = Style { code: true, computed: true, ..style };
                self.push(Piece::Text { text: c.clone(), origin: None, style, cell });
            }
            Inline::Seq(xs) => xs.iter().for_each(|x| self.inline(x, cell, style, breaks)),
        }
    }

    /// A block with a single run and one stop at its start.
    fn simple(&mut self, kind: BlockKind, cell: CellId, text: String) {
        self.flush_any();
        let block = self.view.blocks.len();
        self.view.stops.push(Stop { block, display: 0, pos: Pos::Cell(cell), cell });
        let len = text.chars().count();
        let style = Style { code: kind == BlockKind::Output, computed: true, ..Style::default() };
        self.view.computed.push(CellSpan { block, start: 0, end: len, cell });
        self.view.blocks.push(ViewBlock { kind, runs: vec![Run { text, style }], len });
    }

    fn source(&mut self, cell: CellId, src: &SourceView, errors: Option<String>) {
        self.flush_any();
        let block = self.view.blocks.len();
        let mut n = 0;
        for (byte, _) in src.buffer.char_indices() {
            self.view.stops.push(Stop { block, display: n, pos: Pos::Source(byte), cell });
            n += 1;
        }
        self.view.stops.push(Stop { block, display: n, pos: Pos::Source(src.buffer.len()), cell });
        let style = Style { code: true, ..Style::default() };
        self.view.blocks.push(ViewBlock { kind: BlockKind::Source, runs: vec![Run { text: src.buffer.clone(), style }], len: n });
        // Parse errors of the buffer, or errors of the cell's last valid version.
        let message = match (&src.error, errors) {
            (Some(e), _) => Some(format!("parse error: {e}")),
            (None, e) => e,
        };
        if let Some(text) = message {
            let len = text.chars().count();
            let style = Style { computed: true, ..Style::default() };
            self.view.blocks.push(ViewBlock { kind: BlockKind::Error, runs: vec![Run { text, style }], len });
        }
    }

    /// Lays out the pending pieces as one block, collapsing whitespace runs
    /// into one space and recording the stops.
    fn flush(&mut self, kind: BlockKind) {
        let pieces = std::mem::take(&mut self.para);
        let block = self.view.blocks.len();
        let mut out = Layout { block, runs: vec![], stops: vec![], computed: vec![], len: 0, pending: None, at_start: true };
        for p in &pieces {
            match p {
                Piece::Text { text, origin, style, cell } => {
                    for (i, ch) in text.char_indices() {
                        let pos = origin.map(|o| Pos::Prose { node: o.node, offset: o.start + i });
                        if ch.is_whitespace() {
                            if out.pending.is_none() && !out.at_start {
                                out.pending = Some((*style, pos, *cell));
                            }
                        } else {
                            out.emit_pending();
                            out.char(ch, *style, pos, *cell);
                            out.at_start = false;
                        }
                    }
                    if let Some(o) = origin {
                        out.stop(Pos::Prose { node: o.node, offset: o.start + text.len() }, *cell);
                    }
                }
                Piece::Chip { label, cell } => {
                    out.emit_pending();
                    out.stop(Pos::Cell(*cell), *cell);
                    // Padded inside (the chip's background) and separated by a plain space.
                    for ch in format!(" {label} ").chars() {
                        out.char(ch, Style { chip: true, code: true, computed: true, ..Style::default() }, None, *cell);
                    }
                    out.at_start = false;
                    out.pending = Some((Style::default(), None, *cell));
                }
                Piece::Mark(cell) => {
                    out.emit_pending();
                    out.stop(Pos::Cell(*cell), *cell);
                }
            }
        }
        if out.len > 0 || !out.stops.is_empty() {
            self.view.stops.extend(out.stops);
            self.view.computed.extend(out.computed);
            self.view.blocks.push(ViewBlock { kind, runs: out.runs, len: out.len });
        }
    }
}

struct Layout {
    block: usize,
    runs: Vec<Run>,
    stops: Vec<Stop>,
    computed: Vec<CellSpan>,
    len: usize,
    pending: Option<(Style, Option<Pos>, CellId)>,
    at_start: bool,
}

impl Layout {
    fn stop(&mut self, pos: Pos, cell: CellId) {
        let new = Stop { block: self.block, display: self.len, pos, cell };
        // Cell stops always count: they select a cell even where a text
        // position is at the same place.
        if let Some(last) = self.stops.last_mut()
            && last.display == self.len
            && !matches!(pos, Pos::Cell(_))
            && !matches!(last.pos, Pos::Cell(_))
        {
            // Two stops at the same place: keep the earliest source position.
            if let (Pos::Prose { node: a, offset: x }, Pos::Prose { node: b, offset: y }) = (last.pos, pos)
                && a == b
                && y < x
            {
                *last = new;
            }
            return;
        }
        self.stops.push(new);
    }

    fn char(&mut self, ch: char, style: Style, pos: Option<Pos>, cell: CellId) {
        if let Some(p) = pos {
            self.stop(p, cell);
        }
        if style.computed && !ch.is_whitespace() || style.chip {
            match self.computed.last_mut() {
                Some(s) if s.cell == cell && s.end == self.len => s.end += 1,
                _ => self.computed.push(CellSpan { block: self.block, start: self.len, end: self.len + 1, cell }),
            }
        }
        match self.runs.last_mut() {
            Some(r) if r.style == style => r.text.push(ch),
            _ => self.runs.push(Run { text: ch.to_string(), style }),
        }
        self.len += 1;
    }

    fn emit_pending(&mut self) {
        if let Some((style, pos, cell)) = self.pending.take() {
            self.char(' ', style, pos, cell);
        }
    }
}
