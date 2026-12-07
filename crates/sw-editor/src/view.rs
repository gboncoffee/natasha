//! The visual model of a document: blocks of styled runs, plus *stops*, the
//! positions where the cursor can be, each mapped to a place in the graph.

use std::rc::Rc;

use sw_core::Engine;
use sw_core::ir::CellId;
use sw_core::value::{Action, Attr, Block, Inline, Item, Origin, Value};
use sw_graph::text::{At, EMBED, RichText};
use sw_graph::{Markup, Node, NodeId, Slot};
use sw_syntax::{Highlight, HighlightSpan};

use crate::editor::SourceView;
use crate::structure::{self, Edge, StructView};

/// A cursor position in the document model (also the language's `Position`).
pub use sw_core::value::Pos;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
    // ---- typography, from the document (see `sw_core::value::Attr`)
    /// Font family (the window's default when `None`).
    pub font: Option<Rc<str>>,
    /// Size in points (the block's when `None`).
    pub size: Option<u16>,
    pub italic: bool,
    pub bold: bool,
    pub underline: bool,
    pub strike: bool,
    pub color: Option<[u8; 4]>,
    pub background: Option<[u8; 4]>,
    // ---- what the editor shows
    /// Code shown by the editor (outputs, sources, structures): monospace.
    pub code: bool,
    /// A compact marker standing for a cell without visible content.
    pub chip: bool,
    /// Text computed by code (not editable in place).
    pub computed: bool,
    /// What the text is, in code (open sources and structures).
    pub syntax: Option<Highlight>,
    /// A button in the text: the index of its action in [`View::actions`].
    pub button: Option<usize>,
    /// Text of a link (`[...](target)`; clicking it follows it, as a button).
    pub link: bool,
    /// A marker of markup (`*`, `/`, `# `, `- `…), shown while the cursor
    /// is on its text.
    pub marker: bool,
}

/// The kind of each character of some code, from its highlight spans
/// (byte offsets).
fn char_kinds(text: &str, spans: &[HighlightSpan]) -> Vec<Option<Highlight>> {
    let mut kinds = vec![None; text.chars().count()];
    let mut spans = spans.iter().peekable();
    for (i, (byte, _)) in text.char_indices().enumerate() {
        while spans.peek().is_some_and(|h| h.end <= byte) {
            spans.next();
        }
        if let Some(h) = spans.peek()
            && h.start <= byte
        {
            kinds[i] = Some(h.kind);
        }
    }
    kinds
}

/// Runs of code, one per change of style.
fn code_runs(text: &str, style: impl Fn(usize) -> Style) -> Vec<Run> {
    let mut runs: Vec<Run> = vec![];
    for (i, ch) in text.chars().enumerate() {
        let style = style(i);
        match runs.last_mut() {
            Some(r) if r.style == style => r.text.push(ch),
            _ => runs.push(Run { text: ch.to_string(), style }),
        }
    }
    runs
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub text: String,
    pub style: Style,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockKind {
    Paragraph,
    /// Value of an expression cell that is not document content.
    Output,
    Error,
    /// The editable source of a cell.
    Source,
    /// The code of a cell shown while it is not being edited (see
    /// `toggle_code`): moving onto it opens its structure.
    Code,
    /// A row of chips standing for consecutive cells without visible content.
    Chips,
    /// An empty line between two cells shown as blocks, where text can be
    /// started (its only stop is a [`Pos::Gap`]).
    Gap,
    /// A line formatted by markup (a heading, a list item); `true` when its
    /// marker is shown as it is written (the cursor is on the line), else
    /// the window draws it (a bullet, a number, a box).
    Line(Markup, bool),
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

/// Characters `start..end` of a block show a slot of the cell open for
/// structural editing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotRange {
    pub block: usize,
    pub start: usize,
    pub end: usize,
    pub slot: Slot,
    /// A leaf (a name, a literal, a hole…: where the cursor stops), or the
    /// token being typed.
    pub leaf: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub blocks: Vec<ViewBlock>,
    /// In document order.
    pub stops: Vec<Stop>,
    pub computed: Vec<CellSpan>,
    /// Slots of the structural view, enclosing ones first.
    pub slots: Vec<SlotRange>,
    /// Actions of the buttons in the text.
    pub actions: Vec<Action>,
}

impl View {
    /// The action of the button at character `display` of `block`, if any.
    pub fn button_at(&self, block: usize, display: usize) -> Option<&Action> {
        let mut n = 0;
        for run in &self.blocks.get(block)?.runs {
            let len = run.text.chars().count();
            if display >= n && display < n + len {
                return run.style.button.and_then(|i| self.actions.get(i));
            }
            n += len;
        }
        None
    }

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
            Pos::Text { node, at } => {
                let candidates = self.stops.iter().enumerate().filter_map(|(i, s)| match s.pos {
                    Pos::Text { node: n, at: a } if n == node => Some((i, a)),
                    _ => None,
                });
                let (before, after): (Vec<_>, Vec<_>) = candidates.partition(|(_, a)| *a <= at);
                before.into_iter().max_by_key(|(_, a)| *a).or_else(|| after.into_iter().min_by_key(|(_, a)| *a)).map(|(i, _)| i)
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
            Pos::Before { node, offset } => self.locate(Pos::Text { node, at: At::new(offset, 0) }),
            Pos::Gap(_) => None,
            Pos::Token(offset) => self
                .stops
                .iter()
                .enumerate()
                .filter_map(|(i, s)| match s.pos {
                    Pos::Token(o) if o <= offset => Some((i, o)),
                    _ => None,
                })
                .max_by_key(|(_, o)| *o)
                .map(|(i, _)| i),
            // A slot without a stop of its own: the first stop inside it.
            Pos::Slot(slot) => {
                let r = self.slot_range(slot)?;
                self.stops.iter().position(|s| (s.block, s.display) >= (r.block, r.start))
            }
        }
    }

    /// The node whose own text (a keyword, an operator, punctuation) is at a
    /// position of the structural view, not one of its leaves: the innermost
    /// slot containing it. `display` is a caret position: the character after
    /// it counts, or the one before it when that one is a space.
    pub fn slot_at(&self, block: usize, display: usize) -> Option<Slot> {
        let text: Vec<char> = self.blocks.get(block)?.text().chars().collect();
        let at = match text.get(display) {
            Some(c) if !c.is_whitespace() => display,
            _ => display.checked_sub(1).filter(|&i| text.get(i).is_some_and(|c| !c.is_whitespace()))?,
        };
        let inside = |r: &&SlotRange| r.block == block && r.start <= at && at < r.end;
        if self.slots.iter().filter(inside).any(|r| r.leaf) {
            return None;
        }
        self.slots.iter().filter(inside).min_by_key(|r| r.end - r.start).map(|r| r.slot)
    }

    /// Where a slot of the structural view is shown.
    pub fn slot_range(&self, slot: Slot) -> Option<SlotRange> {
        self.slots.iter().find(|r| r.slot == slot).copied()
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

/// How a cell shows: as a chip, inside the running text, or as blocks.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Chip,
    Inline,
    Block,
}

/// How a list item's marker is drawn while the cursor is not on it.
fn list_glyph(m: Markup) -> Option<String> {
    let pad = |indent: u8| "    ".repeat(indent as usize);
    match m {
        Markup::Bullet { indent } => Some(format!("{}\u{2022} ", pad(indent))),
        Markup::Numbered { indent, n } => Some(format!("{}{n}. ", pad(indent))),
        Markup::Check { indent, done } => Some(format!("{}{} ", pad(indent), if done { '\u{2611}' } else { '\u{2610}' })),
        _ => None,
    }
}

/// The marks of text cells whose markers show, for cursors at `positions`:
/// spans the cursor is in or next to, the formatted line it is on.
pub fn revealed_marks(engine: &Engine, positions: &[Pos]) -> Vec<(NodeId, usize)> {
    let mut out = vec![];
    for p in positions {
        // Before a formatted line, its marker shows (the cursor before it).
        if let Pos::Before { node, offset } = *p
            && let Some(t) = engine.text_cell(node)
            && let Some(i) = t.marks.iter().position(|m| m.is_line() && m.start == offset)
            && !out.contains(&(node, i))
        {
            out.push((node, i));
        }
        let Pos::Text { node, at } = *p else { continue };
        let Some(t) = engine.text_cell(node) else { continue };
        for (i, m) in t.marks.iter().enumerate() {
            if m.start <= at.offset && at.offset <= m.end && !out.contains(&(node, i)) {
                out.push((node, i));
            }
        }
    }
    out.sort();
    out
}

fn shape(engine: &Engine, cell: CellId, source: Option<&SourceView>, open: Option<&StructView>, hidden: &[CellId]) -> Shape {
    if source.is_some_and(|s| s.cell == cell)
        || open.is_some_and(|s| s.cell == cell)
        || !engine.cell_errors(cell).is_empty()
        || !hidden.contains(&cell)
    {
        return Shape::Block;
    }
    match engine.graph().get(cell) {
        Node::LetItem(_) | Node::TypeItem(_) | Node::ImportItem(_) => Shape::Chip,
        _ => match engine.cell_value(cell) {
            Some(Value::Unit | Value::Item(_)) => Shape::Chip,
            Some(Value::Inline(_)) => Shape::Inline,
            Some(v) => match v.as_list() {
                Some(xs) if !xs.is_empty() && xs.iter().all(|x| matches!(x, Value::Item(_))) => Shape::Chip,
                Some(xs) if !xs.is_empty() && xs.iter().all(|x| matches!(x, Value::Inline(_))) => Shape::Inline,
                _ => Shape::Block,
            },
            None => Shape::Block,
        },
    }
}

enum Piece {
    Text { text: Rc<str>, origin: Option<Origin>, style: Style, cell: CellId },
    /// Text of a text cell from byte `start`, with a stop before each of its
    /// characters but the first.
    Chars { text: Rc<str>, start: usize, style: Style, cell: CellId },
    /// A zero-width stop.
    Stop(Pos, CellId),
    Chip { label: String, cell: CellId },
    /// A zero-width stop on a cell.
    Mark(CellId),
    /// A zero-width stop between two cells.
    Gap(Option<CellId>),
}

#[derive(Default)]
struct Builder {
    view: View,
    para: Vec<Piece>,
    /// Whether `para` is a row of chips (it holds a [`Piece::Chip`]).
    chips: bool,
    /// Marks of text cells whose markers are shown.
    reveal: Vec<(NodeId, usize)>,
    /// The directory of the document, where the documents its links name are.
    base: Option<std::path::PathBuf>,
}

/// Builds the view of the engine's document. If `source` is open, that cell
/// is shown as its editable source; if `open` is, that cell is shown as its
/// structure, with `selected` (the main cursor's slot) given a stop. Cells
/// of code show their code above their result, except those in `hidden`.
pub fn build(
    engine: &Engine,
    source: Option<&SourceView>,
    open: Option<&StructView>,
    selected: Option<Slot>,
    hidden: &[CellId],
    reveal: &[(NodeId, usize)],
) -> View {
    let mut b = Builder { reveal: reveal.to_vec(), base: engine.base_dir().map(Into::into), ..Builder::default() };
    // Between two cells that are not text (and at the ends of the document)
    // the cursor can stop, to start new text there.
    let mut prev: Option<CellId> = None;
    let mut prev_text = false;
    for &cell in engine.items() {
        let text = engine.text_cell(cell);
        if text.is_none() && !prev_text {
            b.gap(prev, shape(engine, cell, source, open, hidden));
        }
        prev = Some(cell);
        prev_text = text.is_some();
        if let Some(t) = text
            && !source.is_some_and(|s| s.cell == cell)
        {
            b.text(engine, cell, t, source, open, selected);
            continue;
        }
        let errors = engine.cell_errors(cell);
        let error_text = (!errors.is_empty())
            .then(|| errors.iter().map(|d| engine.format_diagnostic(cell, d)).collect::<Vec<_>>().join("; "));
        // A cell being edited shows its result below it, as it changes.
        if let Some(src) = source
            && src.cell == cell
        {
            let ok = error_text.is_none();
            b.source(cell, src, error_text);
            if ok {
                b.result(engine, cell);
            }
            continue;
        }
        if let Some(sv) = open
            && sv.cell == cell
        {
            let ok = error_text.is_none();
            b.structure(engine, sv, selected, error_text);
            if ok {
                b.result(engine, cell);
            }
            continue;
        }
        let code = !hidden.contains(&cell);
        if code {
            b.code(engine, cell);
        }
        if let Some(text) = error_text {
            b.simple(BlockKind::Error, cell, text);
            continue;
        }
        match engine.graph().get(cell) {
            // The code says what the chip would.
            Node::LetItem(_) | Node::TypeItem(_) | Node::ImportItem(_) if code => {}
            Node::LetItem(binding) => b.chip(format!("let {}", binding.name), cell),
            Node::TypeItem(d) => b.chip(format!("type {}", d.name), cell),
            Node::ImportItem(i) => b.chip(
                match &i.name {
                    Some(n) => format!("{n} = import {:?}", i.path),
                    None => format!("import {:?}", i.path),
                },
                cell,
            ),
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
    if !prev_text {
        b.gap(prev, Shape::Block);
    }
    b.flush_any();
    b.view
}

fn items_label(items: &[&Item]) -> String {
    match items {
        [Item::Key(k, _)] => format!("key {k}"),
        [Item::Button(l, _)] => format!("button {l}"),
        [Item::Handler(_)] => "on_event".into(),
        [Item::Expansion(e)] => format!("expansion {}", e.name),
        _ => format!("{} bindings", items.len()),
    }
}

impl Builder {
    /// A gap stop before a cell of the given shape: inside the current row
    /// of chips or text when the cell continues it, else a line of its own.
    fn gap(&mut self, after: Option<CellId>, next: Shape) {
        let continues = match next {
            Shape::Chip => self.has_chips(),
            Shape::Inline => !self.para.is_empty() && !self.has_chips(),
            Shape::Block => false,
        };
        if continues {
            self.para.push(Piece::Gap(after));
            return;
        }
        self.flush_any();
        let block = self.view.blocks.len();
        let cell = after.unwrap_or_default();
        self.view.stops.push(Stop { block, display: 0, pos: Pos::Gap(after), cell });
        self.view.blocks.push(ViewBlock { kind: BlockKind::Gap, runs: vec![], len: 0 });
    }

    fn has_chips(&self) -> bool {
        self.chips
    }

    fn chip(&mut self, label: String, cell: CellId) {
        if !self.has_chips() {
            self.flush(BlockKind::Paragraph);
        }
        self.para.push(Piece::Chip { label, cell });
        self.chips = true;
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
                // Text ends a row of chips: flush it first, so that `start`
                // indexes this text's pieces.
                if self.has_chips() {
                    self.flush(BlockKind::Chips);
                }
                let start = self.para.len();
                self.inline(i, cell, Style::default());
                self.ensure_stop(start, cell);
            }
            Value::Block(bl) => {
                self.flush_any();
                match &**bl {
                    Block::Paragraph(inline) => {
                        self.inline(inline, cell, Style::default());
                        self.ensure_stop(0, cell);
                        self.flush(BlockKind::Paragraph);
                    }
                    Block::Line(m, _, inline) => {
                        let shown = false;
                        if let Some(glyph) = list_glyph(*m) {
                            self.marker(glyph, cell, Style::default());
                        }
                        let style = match m {
                            Markup::Heading(_) => Style { bold: true, ..Style::default() },
                            _ => Style::default(),
                        };
                        self.inline(inline, cell, style);
                        self.ensure_stop(0, cell);
                        self.flush(BlockKind::Line(*m, shown));
                    }
                }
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

    fn inline(&mut self, i: &Inline, cell: CellId, style: Style) {
        match i {
            Inline::Text(t, origin) => {
                let style = Style { computed: origin.is_none(), ..style };
                self.push(Piece::Text { text: t.clone(), origin: *origin, style, cell });
            }
            Inline::Styled(attr, xs) => {
                let mut style = style;
                match attr {
                    Attr::Font(f) => style.font = Some(f.clone()),
                    Attr::Size(s) => style.size = Some(*s),
                    Attr::Italic => style.italic = true,
                    Attr::Bold => style.bold = true,
                    Attr::Underline => style.underline = true,
                    Attr::Strike => style.strike = true,
                    Attr::Color(c) => style.color = Some(*c),
                    Attr::Background(c) => style.background = Some(*c),
                }
                xs.iter().for_each(|x| self.inline(x, cell, style.clone()));
            }
            Inline::Seq(xs) => xs.iter().for_each(|x| self.inline(x, cell, style.clone())),
            Inline::Button(label, action) => {
                self.view.actions.push((**action).clone());
                let style = Style { computed: true, button: Some(self.view.actions.len() - 1), ..style };
                self.push(Piece::Text { text: format!("\u{2009}{label}\u{2009}").into(), origin: None, style, cell });
            }
            Inline::Anchor(_) => {}
        }
    }

    /// A text cell: its lines, formatted lines as blocks of their own, a stop
    /// at every place of the text (several between the markers of spans),
    /// markers where the cursor is, and the code embedded in it.
    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, engine: &Engine, cell: CellId, t: &RichText, source: Option<&SourceView>, open: Option<&StructView>, selected: Option<Slot>) {
        self.flush_any();
        let index = TextIndex::new(t);
        let mut pos = 0;
        loop {
            let end = t.line_end(pos);
            match index.line_mark(pos) {
                Some(li) => {
                    self.flush(BlockKind::Paragraph);
                    // A place before the line (its marker), outside of it.
                    self.para.push(Piece::Stop(Pos::Before { node: cell, offset: pos }, cell));
                    let m = t.marks[li];
                    let shown = self.reveal.contains(&(cell, li));
                    // A title's marker is its level; a bullet item keeps
                    // its dot and a checklist item its box, the cursor on
                    // it or not.
                    let marker = match m.kind {
                        Markup::Heading(l) if shown => Some(format!("#{l} ")),
                        Markup::Check { .. } | Markup::Bullet { .. } => list_glyph(m.kind),
                        _ if shown => Some(m.kind.marker()),
                        _ => list_glyph(m.kind),
                    };
                    if let Some(marker) = marker {
                        // Clicking a checklist item's box checks or unchecks it.
                        let button = matches!(m.kind, Markup::Check { .. })
                            .then(|| self.action(Action::ToggleCheck(Some(Pos::Text { node: cell, at: At::new(pos, 0) }))));
                        self.marker(marker, cell, Style { button, ..Style::default() });
                    }
                    let base = Style { bold: matches!(m.kind, Markup::Heading(_)), ..Style::default() };
                    self.line(engine, cell, (t, &index), pos, end, &base, source, open, selected);
                    self.flush(BlockKind::Line(m.kind, shown));
                }
                None => {
                    self.line(engine, cell, (t, &index), pos, end, &Style::default(), source, open, selected);
                    if end < t.text.len() {
                        if index.line_mark(end + 1).is_some() {
                            self.flush(BlockKind::Paragraph);
                        } else {
                            self.push(Piece::Text { text: "\n".into(), origin: None, style: Style::default(), cell });
                        }
                    }
                }
            }
            if end >= t.text.len() {
                break;
            }
            pos = end + 1;
        }
        self.flush(BlockKind::Paragraph);
    }

    /// Bytes `from..to` of a line of a text cell.
    #[allow(clippy::too_many_arguments)]
    fn line(
        &mut self,
        engine: &Engine,
        cell: CellId,
        (t, index): (&RichText, &TextIndex),
        from: usize,
        to: usize,
        base: &Style,
        source: Option<&SourceView>,
        open: Option<&StructView>,
        selected: Option<Slot>,
    ) {
        let mut o = from;
        // The style of the spans over `o`: it only changes where a span
        // starts or ends.
        let mut style: Option<Style> = None;
        loop {
            let edge = index.span_edges.contains(&o);
            if edge {
                let seq = t.boundaries(o);
                for d in 0..=seq.len() {
                    self.para.push(Piece::Stop(Pos::Text { node: cell, at: At::new(o, d as u8) }, cell));
                    if let Some(k) = seq.get(d)
                        && self.reveal.contains(&(cell, k.mark))
                    {
                        let kind = t.marks[k.mark].kind;
                        let c = if k.open { kind.marker() } else { kind.close_marker() };
                        self.marker(c, cell, base.clone());
                    }
                }
            } else {
                self.para.push(Piece::Stop(Pos::Text { node: cell, at: At::new(o, 0) }, cell));
            }
            if o >= to {
                break;
            }
            if edge || style.is_none() {
                let mut s = Style { computed: false, ..base.clone() };
                for m in t.marks.iter().filter(|m| !m.is_line() && m.start <= o && o < m.end) {
                    match m.kind {
                        Markup::Italic => s.italic = true,
                        Markup::Link(target) => {
                            s.link = true;
                            s.underline = true;
                            if let Ok(a) = sw_core::docs::goto(&target.target(), self.base.as_deref()) {
                                s.button = Some(self.action(a));
                            }
                        }
                        _ => s.bold = true,
                    }
                }
                style = Some(s);
            }
            let style = style.as_ref().expect("computed above");
            if t.text[o..].starts_with(EMBED) {
                if let Some(k) = index.embed_at(o)
                    && let Some(&unit) = t.embeds.get(k)
                {
                    self.embed(engine, unit, style.clone(), source, open, selected);
                }
                o += EMBED.len_utf8();
            } else {
                // The characters up to where the markup changes, or an embed.
                let end = index.next_change(o).min(to);
                self.push(Piece::Chars { text: t.text[o..end].into(), start: o, style: style.clone(), cell });
                o = end;
            }
        }
    }

    /// Code embedded in text: what it shows (computed text, a chip, its
    /// value or its errors), or its structure or source when it is open.
    fn embed(&mut self, engine: &Engine, unit: CellId, style: Style, source: Option<&SourceView>, open: Option<&StructView>, selected: Option<Slot>) {
        let errors = engine.cell_errors(unit);
        let error_text =
            (!errors.is_empty()).then(|| errors.iter().map(|d| engine.format_diagnostic(unit, d)).collect::<Vec<_>>().join("; "));
        if let Some(src) = source.filter(|s| s.cell == unit) {
            self.flush(BlockKind::Paragraph);
            let ok = error_text.is_none();
            self.source(unit, src, error_text);
            if ok {
                self.result(engine, unit);
            }
            return;
        }
        if let Some(sv) = open.filter(|s| s.cell == unit) {
            self.flush(BlockKind::Paragraph);
            let ok = error_text.is_none();
            self.structure(engine, sv, selected, error_text);
            if ok {
                self.result(engine, unit);
            }
            return;
        }
        self.para.push(Piece::Mark(unit));
        if let Some(e) = error_text {
            let style = Style { computed: true, color: Some([0xd5, 0x4e, 0x53, 0xff]), ..style };
            self.push(Piece::Text { text: format!("\u{2009}{e}\u{2009}").into(), origin: None, style, cell: unit });
            return;
        }
        // Its value, as `show_inline` shows it.
        let Some(v) = engine.cell_value(unit) else { return };
        self.inline(&sw_core::value::show_inline(v), unit, style);
    }

    /// The index of an action of the view (one per different action).
    fn action(&mut self, a: Action) -> usize {
        match self.view.actions.iter().position(|x| *x == a) {
            Some(i) => i,
            None => {
                self.view.actions.push(a);
                self.view.actions.len() - 1
            }
        }
    }

    /// A marker of markup: shown, but not a place for the cursor.
    fn marker(&mut self, text: String, cell: CellId, style: Style) {
        let style = Style { marker: true, bold: false, italic: false, ..style };
        self.push(Piece::Text { text: text.into(), origin: None, style, cell });
    }

    /// The code of a cell, not being edited: a block of its own, with a stop
    /// on the cell.
    fn code(&mut self, engine: &Engine, cell: CellId) {
        self.flush_any();
        let proj = sw_syntax::project_node(engine.graph(), cell);
        let block = self.view.blocks.len();
        let kinds = char_kinds(&proj.text, &proj.highlights);
        let runs = code_runs(&proj.text, |i| Style { code: true, computed: true, syntax: kinds[i], ..Style::default() });
        let len = proj.text.chars().count();
        self.view.stops.push(Stop { block, display: 0, pos: Pos::Cell(cell), cell });
        self.view.computed.push(CellSpan { block, start: 0, end: len, cell });
        self.view.blocks.push(ViewBlock { kind: BlockKind::Code, runs, len });
    }

    /// The result of an expression cell being edited, below its code: as it
    /// shows in the document (or as an output, when it is not document
    /// content). It is only shown: the cursor does not stop in it.
    fn result(&mut self, engine: &Engine, cell: CellId) {
        let node = engine.graph().get(cell);
        if node.is_item() && !matches!(node, Node::ExprItem(_)) {
            return;
        }
        let Some(v) = engine.cell_value(cell) else { return };
        self.flush_any();
        let mut sub = Builder::default();
        if sub.content(cell, v) {
            sub.flush_any();
        } else {
            let ty = engine.cell_type(cell).map(|t| t.to_string()).unwrap_or_default();
            let text = format!("{v} : {ty}");
            let len = text.chars().count();
            let style = Style { code: true, computed: true, ..Style::default() };
            sub.view.blocks.push(ViewBlock { kind: BlockKind::Output, runs: vec![Run { text, style }], len });
        }
        // Its buttons still work; its text is not a place for the cursor.
        let offset = self.view.actions.len();
        self.view.actions.extend(sub.view.actions);
        for mut block in sub.view.blocks {
            for run in &mut block.runs {
                run.style.button = run.style.button.map(|i| i + offset);
                run.style.computed = true;
            }
            self.view.blocks.push(block);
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
        let kinds = char_kinds(&src.buffer, &sw_syntax::highlight_text(&src.buffer));
        let runs = code_runs(&src.buffer, |i| Style { code: true, syntax: kinds[i], ..Style::default() });
        self.view.blocks.push(ViewBlock { kind: BlockKind::Source, runs, len: n });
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

    /// The cell open for structural editing: its projection, with a stop at
    /// each leaf slot (and at the selected slot), the token being typed in
    /// place of its slot, holes shown as chips.
    fn structure(&mut self, engine: &Engine, sv: &StructView, selected: Option<Slot>, errors: Option<String>) {
        self.flush_any();
        let g = engine.graph();
        let cell = sv.cell;
        let proj = sw_syntax::project_node(g, cell);
        let block = self.view.blocks.len();
        // What is being typed that does not parse says so, over the cell's errors.
        let errors = match sv.token.as_ref().and_then(|t| t.error.as_ref()) {
            Some(e) => Some(format!("parse error: {e}")),
            None => errors,
        };
        // A token typed next to its slot is shown there, not in its place.
        let token = sv.token.as_ref().and_then(|t| {
            let span = proj.spans.iter().find(|s| s.slot == t.slot).copied()?;
            let span = match t.edge {
                Some(Edge::Before) => sw_syntax::SlotSpan { end: span.start, ..span },
                Some(Edge::After) => sw_syntax::SlotSpan { start: span.end, ..span },
                None => span,
            };
            Some((span, t))
        });
        // The text shown, and the display index of a byte offset of the projection.
        let chars = |s: &str| s.chars().count();
        let text = match token {
            Some((span, t)) => format!("{}{}{}", &proj.text[..span.start], t.text, &proj.text[span.end..]),
            None => proj.text.clone(),
        };
        let display = |off: usize| match token {
            Some((span, t)) if off >= span.end => chars(&proj.text[..span.start]) + chars(&t.text) + chars(&proj.text[span.end..off]),
            _ => chars(&proj.text[..off]),
        };
        let mut stops = vec![];
        let mut holes = vec![];
        for span in &proj.spans {
            if let Some((tok, t)) = token {
                if span.slot == tok.slot {
                    let start = display(tok.start);
                    self.view.slots.push(SlotRange { block, start, end: start + chars(&t.text), slot: span.slot, leaf: true });
                    let mut n = start;
                    for (byte, _) in t.text.char_indices() {
                        stops.push(Stop { block, display: n, pos: Pos::Token(byte), cell });
                        n += 1;
                    }
                    stops.push(Stop { block, display: n, pos: Pos::Token(t.text.len()), cell });
                    if t.edge.is_none() {
                        continue;
                    }
                }
                // Inside the slot being replaced: not shown.
                if span.start >= tok.start && span.end <= tok.end {
                    continue;
                }
            }
            let (start, end) = (display(span.start), display(span.end));
            let leaf = structure::is_leaf(g, span.slot);
            self.view.slots.push(SlotRange { block, start, end, slot: span.slot, leaf });
            if structure::is_hole(g, span.slot) {
                holes.push((start, end));
            }
            if structure::is_leaf(g, span.slot) || selected == Some(span.slot) {
                stops.push(Stop { block, display: start, pos: Pos::Slot(span.slot), cell });
            }
        }
        // Enclosing slots come first: a selected node's stop precedes the
        // leaf starting at the same place.
        stops.sort_by_key(|s| s.display);
        self.view.stops.extend(stops);
        // Kinds from the graph; the token being typed, from its text.
        let mut kinds = char_kinds(&proj.text, &proj.highlights);
        if let Some((span, t)) = token {
            let (a, b) = (chars(&proj.text[..span.start]), chars(&proj.text[..span.end]));
            kinds.splice(a..b, char_kinds(&t.text, &sw_syntax::highlight_text(&t.text)));
        }
        let runs = code_runs(&text, |i| {
            let hole = holes.iter().any(|&(a, b)| a <= i && i < b);
            Style { code: true, chip: hole, syntax: kinds.get(i).copied().flatten(), ..Style::default() }
        });
        let len = chars(&text);
        self.view.blocks.push(ViewBlock { kind: BlockKind::Source, runs, len });
        if let Some(text) = errors {
            let len = text.chars().count();
            let style = Style { computed: true, ..Style::default() };
            self.view.blocks.push(ViewBlock { kind: BlockKind::Error, runs: vec![Run { text, style }], len });
        }
    }

    /// Lays out the pending pieces as one block, recording the stops. Text
    /// is shown as it is, like in a plain text editor: every space and
    /// newline counts.
    fn flush(&mut self, kind: BlockKind) {
        let pieces = std::mem::take(&mut self.para);
        self.chips = false;
        let block = self.view.blocks.len();
        let mut out = Layout { block, runs: vec![], stops: vec![], computed: vec![], len: 0 };
        for p in &pieces {
            match p {
                Piece::Text { text, origin, style, cell } => {
                    for (i, ch) in text.char_indices() {
                        let pos = origin.map(|o| Pos::Prose { node: o.node, offset: o.start + i });
                        out.char(ch, style, pos, *cell);
                    }
                    if let Some(o) = origin {
                        out.stop(Pos::Prose { node: o.node, offset: o.start + text.len() }, *cell);
                    }
                }
                Piece::Chars { text, start, style, cell } => {
                    for (i, ch) in text.char_indices() {
                        if i > 0 {
                            out.stop(Pos::Text { node: *cell, at: At::new(start + i, 0) }, *cell);
                        }
                        out.char(ch, style, None, *cell);
                    }
                }
                Piece::Chip { label, cell } => {
                    // Chips are separated by a plain space.
                    if out.len > 0 {
                        out.char(' ', &Style::default(), None, *cell);
                    }
                    out.stop(Pos::Cell(*cell), *cell);
                    // Padded inside (the chip's background).
                    for ch in format!(" {label} ").chars() {
                        out.char(ch, &Style { chip: true, code: true, computed: true, ..Style::default() }, None, *cell);
                    }
                }
                Piece::Mark(cell) => out.stop(Pos::Cell(*cell), *cell),
                Piece::Stop(pos, cell) => out.stop(*pos, *cell),
                Piece::Gap(after) => out.stop(Pos::Gap(*after), after.unwrap_or_default()),
            }
        }
        if out.len > 0 || !out.stops.is_empty() {
            self.view.stops.extend(out.stops);
            self.view.computed.extend(out.computed);
            self.view.blocks.push(ViewBlock { kind, runs: out.runs, len: out.len });
        }
    }
}

/// Where the markup of a text cell changes, found once for its whole text.
struct TextIndex {
    /// The first line mark starting at each offset.
    line_marks: std::collections::HashMap<usize, usize>,
    /// Offsets where a span starts or ends.
    span_edges: std::collections::HashSet<usize>,
    /// The same, in order, with the offsets of the embeds.
    changes: Vec<usize>,
    /// Offsets of the embeds, in order.
    embeds: Vec<usize>,
}

impl TextIndex {
    fn new(t: &RichText) -> TextIndex {
        let mut line_marks = std::collections::HashMap::new();
        let mut span_edges = std::collections::HashSet::new();
        for (i, m) in t.marks.iter().enumerate() {
            if m.is_line() {
                line_marks.entry(m.start).or_insert(i);
            } else {
                span_edges.insert(m.start);
                span_edges.insert(m.end);
            }
        }
        let embeds: Vec<usize> = t.text.match_indices(EMBED).map(|(o, _)| o).collect();
        let mut changes: Vec<usize> = span_edges.iter().chain(&embeds).copied().collect();
        changes.sort_unstable();
        TextIndex { line_marks, span_edges, changes, embeds }
    }

    /// The first offset after `offset` where a span starts or ends or an
    /// embed is (the text's length when none is).
    fn next_change(&self, offset: usize) -> usize {
        let i = self.changes.partition_point(|&c| c <= offset);
        self.changes.get(i).copied().unwrap_or(usize::MAX)
    }

    fn line_mark(&self, offset: usize) -> Option<usize> {
        self.line_marks.get(&offset).copied()
    }

    /// Index of the embed at an offset.
    fn embed_at(&self, offset: usize) -> Option<usize> {
        self.embeds.binary_search(&offset).ok()
    }
}

struct Layout {
    block: usize,
    runs: Vec<Run>,
    stops: Vec<Stop>,
    computed: Vec<CellSpan>,
    len: usize,
}

impl Layout {
    fn stop(&mut self, pos: Pos, cell: CellId) {
        let new = Stop { block: self.block, display: self.len, pos, cell };
        // Cell stops always count: they select a cell even where a text
        // position is at the same place. So do the ends of two different
        // pieces of prose (plain text and italic text after it): the cursor
        // can be in either, and an empty one is only reachable this way.
        let other_prose = |a: Pos, b: Pos| {
            matches!((a, b), (Pos::Prose { node: x, .. }, Pos::Prose { node: y, .. }) if x != y)
                || matches!((a, b), (Pos::Text { .. }, Pos::Text { .. }))
        };
        if let Some(last) = self.stops.last_mut()
            && last.display == self.len
            && !matches!(pos, Pos::Cell(_) | Pos::Gap(_))
            && !matches!(last.pos, Pos::Cell(_) | Pos::Gap(_))
            && !other_prose(last.pos, pos)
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

    fn char(&mut self, ch: char, style: &Style, pos: Option<Pos>, cell: CellId) {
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
            Some(r) if r.style == *style => r.text.push(ch),
            _ => self.runs.push(Run { text: ch.to_string(), style: style.clone() }),
        }
        self.len += 1;
    }
}
