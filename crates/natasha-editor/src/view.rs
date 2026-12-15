//! The view of a document: its text as styled blocks (a paragraph, which is
//! a line of text, a formatted line, a verse, a block of code), and every
//! place a cursor can be, in order, with where it is drawn.
//!
//! Formatting shows as such, its markers hidden: they show only while a
//! cursor is on them (inside a span or right next to it, anywhere on a
//! formatted line), except a list item's bullet, number or box.
//!
//! An image shows its picture above the text of its block, and its text
//! (what describes it) as such.
//!
//! A folded title, list item or block of code shows without what it holds
//! (see `natasha_doc::folds`): an ellipsis after it, a button unfolding it. A
//! line that holds others has a button to fold or unfold it
//! ([`ViewBlock::fold`]).
//!
//! A scanned verse shows its syllables apart (a dot between them, a place
//! for the cursor on each side of it), the letters of its stressed
//! syllables as such (the stress itself hidden, no place for the cursor
//! between it and its syllable), over each syllable counted its place in
//! its line, and, for each line, its count of syllables (see
//! `natasha_doc::verse`).
//!
//! The text of a block of code is highlighted in its language (see
//! `natasha_syntax`): each piece of it says what it is ([`Style::syntax`]).

use natasha_doc::folds::{self, Fold};
use natasha_doc::semantics;
use natasha_doc::text::{At, RichText};
use natasha_doc::verse::{self, SEPARATOR, STRESS};
use natasha_doc::{Markup, Name};
use natasha_syntax::Highlight;

use crate::action::Action;
use crate::editor::SourceView;

/// A place for a cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pos {
    /// In the text, at a place (see [`At`]).
    Text(At),
    /// Right before a formatted line (a title, a list item, a block of
    /// code), outside of it, at the byte offset where the line starts:
    /// typing there starts a plain line before it.
    Before(usize),
    /// Right after a block of code or a verse, outside of it, at the byte
    /// offset where its last line ends: typing there starts a plain line
    /// after it.
    After(usize),
    /// In the document's markup, while it is open (`toggle_source`), at a byte offset.
    Source(usize),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
    pub italic: bool,
    pub bold: bool,
    pub underline: bool,
    /// Code: monospace.
    pub code: bool,
    /// A link's text (clicking it follows it, in a window of its own, as a
    /// button).
    pub link: bool,
    /// A marker of markup (`*`, `/`, `# `, `- `…), shown while the cursor
    /// is on its text.
    pub marker: bool,
    /// Clicking it runs an action: the index of the action in [`View::actions`].
    pub button: Option<usize>,
    /// Letters of a stressed syllable of a verse.
    pub stress: bool,
    /// The text of an image (what describes it).
    pub image: bool,
    /// What a piece of code is, highlighted in its language.
    pub syntax: Option<Highlight>,
    /// A hole of a template of code, to fill (see `Editor::holes`).
    pub hole: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub text: String,
    pub style: Style,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockKind {
    /// A line of text, empty or not.
    Paragraph,
    /// A line formatted by markup (a title, a list item); `true` when its
    /// marker is shown as it is written (the cursor is on the line), else
    /// the window draws it (a bullet, a number, a box).
    Line(Markup, bool),
    /// A block of code, in a language (empty: none), tangled to a file
    /// (empty: as the document says; see `natasha_doc::tangle::effective`), with
    /// its tags (see `natasha_doc::tags`).
    Pre { lang: Name, tangle: Name, tags: Name },
    /// A verse: its lines, broken as written, each on the left; `quote`:
    /// in a quote.
    Verse { quote: bool },
    /// A paragraph of a quote (a line of it).
    Quote,
    /// The place before or after a block of code, a verse or a quote,
    /// between it and what is around it: no text, one stop (drawn as a line
    /// across the gap).
    Gap,
    /// The document's markup, open for editing.
    Source,
    /// Why the markup being edited does not read as a document.
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ViewBlock {
    pub kind: BlockKind,
    pub runs: Vec<Run>,
    /// Length in characters.
    pub len: usize,
    /// The counts of syllables of the scanned lines of a verse (see
    /// `natasha_doc::verse::count`): where each line ends (a character index)
    /// and its count.
    pub counts: Vec<(usize, usize)>,
    /// The syllables of the scanned lines of a verse that count (up to the
    /// last stressed one of their line): where their letters start and end
    /// (character indices) and their place in their line, from 1, to show
    /// over them.
    pub syllables: Vec<(usize, usize, usize)>,
    /// The paths of the images of its text, in order, with their tags (see
    /// `Markup::Image`): their pictures show above it.
    pub images: Vec<(Name, Name)>,
    /// Its line holds others (it is a title, a list item or a block of
    /// code): whether they are folded, and what its button does.
    pub fold: Option<Folding>,
    /// A block of code: how it is shown, as the `.editorconfig` files over
    /// its file say.
    pub code: Option<CodeLook>,
}

/// How a block of code is shown, as the `.editorconfig` files over its file
/// say (see `natasha_doc::editorconfig`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CodeLook {
    /// The columns of a tab.
    pub tab_width: usize,
    /// The column a line should not go past (`max_line_length`), shown.
    pub ruler: Option<usize>,
}

/// What the editor knows of a block of code beyond its text: what its
/// pieces are (byte ranges of its text, in order and apart) and how it is
/// shown.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockCode {
    pub highlights: std::rc::Rc<[(std::ops::Range<usize>, Highlight)]>,
    /// The holes of templates in it, to fill (byte ranges of its text, in
    /// order and apart).
    pub holes: std::rc::Rc<[std::ops::Range<usize>]>,
    pub look: CodeLook,
}

/// The blocks of code of a text, by where their first lines start.
pub type Code = std::collections::HashMap<usize, BlockCode>;

/// The button folding a line, or unfolding it.
#[derive(Clone, Debug, PartialEq)]
pub struct Folding {
    /// What the line holds is hidden.
    pub folded: bool,
    /// What clicking the button does: folds it, or unfolds it.
    pub toggle: Action,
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
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub blocks: Vec<ViewBlock>,
    /// In document order.
    pub stops: Vec<Stop>,
    /// Actions of the buttons in the text (links, boxes of checklist items).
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

    /// Plain text of the whole view, one block per line, gaps left out
    /// (for tests and debugging).
    pub fn plain(&self) -> String {
        self.blocks.iter().filter(|b| b.kind != BlockKind::Gap).map(|b| b.text()).collect::<Vec<_>>().join("\n")
    }

    /// Index of the stop best representing `pos`.
    pub fn locate(&self, pos: Pos) -> Option<usize> {
        // Stops are in document order: offsets only grow.
        let key = |p: Pos| match p {
            Pos::Text(a) => (a.offset, 1, a.depth),
            Pos::Before(o) => (o, 0, 0),
            Pos::After(o) => (o, 2, 0),
            Pos::Source(o) => (o, 0, 0),
        };
        let k = key(pos);
        let i = self.stops.partition_point(|s| key(s.pos) < k);
        if self.stops.get(i).is_some_and(|s| s.pos == pos) {
            return Some(i);
        }
        match pos {
            // Not a place of its own: the one before it.
            Pos::Text(_) | Pos::Source(_) => i.checked_sub(1).or((!self.stops.is_empty()).then_some(0)),
            Pos::Before(o) | Pos::After(o) => self.locate(Pos::Text(At::new(o, 0))),
        }
    }

    /// The stop of `block` whose display position is closest to `display`.
    pub fn nearest(&self, block: usize, display: usize) -> Option<usize> {
        let first = self.stops.partition_point(|s| s.block < block);
        let end = self.stops.partition_point(|s| s.block <= block);
        (first..end).min_by_key(|&i| (self.stops[i].display as isize - display as isize).unsigned_abs())
    }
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

/// The marks whose markers show for cursors at `positions`: spans the
/// cursor is in or next to, the formatted line it is on.
pub fn revealed_marks(t: &RichText, positions: &[Pos]) -> Vec<usize> {
    let mut out = vec![];
    for p in positions {
        match *p {
            Pos::Before(offset) => {
                if let Some(i) = t.marks.iter().position(|m| m.is_line() && m.start == offset) {
                    out.push(i);
                }
            }
            Pos::Text(at) => {
                for (i, m) in t.marks.iter().enumerate() {
                    if m.start <= at.offset && at.offset <= m.end {
                        out.push(i);
                    }
                }
            }
            Pos::After(_) | Pos::Source(_) => {}
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

enum Piece {
    /// Shown text, not a place for the cursor.
    Text { text: String, style: Style },
    /// Text from byte `start`, with a stop before each of its characters but the first.
    Chars { text: String, start: usize, style: Style },
    /// A zero-width stop.
    Stop(Pos),
    /// The count of syllables of the line of a verse ending here.
    Count(usize),
    /// The letters of a syllable of a verse start here: its place in its line.
    Syllable(usize),
    /// The letters of the syllable started last end here.
    SyllableEnd,
}

/// Where the markup of a text changes, found once for its whole text.
struct TextIndex {
    /// The line mark starting at each offset.
    line_marks: std::collections::HashMap<usize, usize>,
    /// Offsets where a span starts or ends, in order.
    span_edges: Vec<usize>,
    /// The same, with the offsets of the anchors.
    changes: Vec<usize>,
}

impl TextIndex {
    fn new(t: &RichText) -> TextIndex {
        let mut line_marks = std::collections::HashMap::new();
        let mut span_edges = vec![];
        for (i, m) in t.marks.iter().enumerate() {
            if m.is_line() {
                line_marks.entry(m.start).or_insert(i);
            } else {
                span_edges.push(m.start);
                span_edges.push(m.end);
            }
        }
        span_edges.sort_unstable();
        span_edges.dedup();
        let mut changes: Vec<usize> = span_edges.iter().copied().chain(t.anchors.iter().map(|a| a.offset)).collect();
        changes.sort_unstable();
        changes.dedup();
        TextIndex { line_marks, span_edges, changes }
    }

    /// The first offset after `offset` where a span starts or ends or an
    /// anchor is.
    fn next_change(&self, offset: usize) -> usize {
        let i = self.changes.partition_point(|&c| c <= offset);
        self.changes.get(i).copied().unwrap_or(usize::MAX)
    }

    fn is_span_edge(&self, offset: usize) -> bool {
        self.span_edges.binary_search(&offset).is_ok()
    }

    fn line_mark(&self, offset: usize) -> Option<usize> {
        self.line_marks.get(&offset).copied()
    }
}

struct Builder<'a> {
    view: View,
    para: Vec<Piece>,
    t: &'a RichText,
    index: TextIndex,
    /// Marks whose markers are shown.
    reveal: &'a [usize],
    /// Offsets of the cursors: the anchors there show.
    cursors: &'a [usize],
    /// The images of the pending pieces.
    images: Vec<(Name, Name)>,
    /// The lines holding others, by where they start.
    folds: std::collections::HashMap<usize, Fold>,
    /// The fold of the pending pieces' line.
    fold: Option<Folding>,
    /// The blocks of code, as the editor knows them.
    code: &'a Code,
    /// How the pending pieces' block of code is shown.
    look: Option<CodeLook>,
    /// Blocks of code, verses and quotes have places before and after them.
    gaps: bool,
}

/// Builds the view of a text. With `source`, the document's markup is
/// shown instead, as it is being edited. `reveal`: the marks whose markers
/// show (see [`revealed_marks`]); `cursors`: the offsets of the cursors;
/// `code`: its blocks of code, highlighted; `gaps`: blocks of code, verses
/// and quotes have places before and after them, out of them (not in a file
/// of text, which is its block of code).
pub fn build(t: &RichText, source: Option<&SourceView>, reveal: &[usize], cursors: &[usize], code: &Code, gaps: bool) -> View {
    let folds = folds::all(t).into_iter().map(|f| (f.line, f)).collect();
    let mut b = Builder {
        view: View::default(),
        para: vec![],
        t,
        index: TextIndex::new(t),
        reveal,
        cursors,
        images: vec![],
        folds,
        fold: None,
        code,
        look: None,
        gaps,
    };
    match source {
        Some(src) => b.source(src),
        None => b.text(),
    }
    b.view
}

impl Builder<'_> {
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

    /// The kind of the line after the one ending at `end` (none for a
    /// plain line, or at the end of the text).
    fn kind_after(&self, end: usize) -> Option<Markup> {
        let t = self.t;
        (end < t.text.len()).then(|| self.index.line_mark(end + 1).map(|i| t.marks[i].kind)).flatten()
    }

    /// The fold of the line starting at `start`, if it holds others: the
    /// pending pieces' (an ellipsis after them when it is folded, a button
    /// unfolding it).
    fn fold(&mut self, start: usize, base: &Style) -> Option<Fold> {
        let f = self.folds.get(&start).copied()?;
        let toggle = Action::ToggleFold(Some(f.line));
        if f.folded {
            let button = Some(self.action(toggle.clone()));
            self.marker(" \u{2026}".into(), Style { button, ..base.clone() });
        }
        self.fold = Some(Folding { folded: f.folded, toggle });
        Some(f)
    }

    /// A marker of markup: shown, but not a place for the cursor.
    fn marker(&mut self, text: String, style: Style) {
        let style = Style { marker: true, bold: false, italic: false, ..style };
        self.para.push(Piece::Text { text, style });
    }

    /// The text: each line a block of its own (a paragraph, a formatted
    /// line), and each block of code and verse, a stop at every place of the
    /// text (several between the markers of spans), markers where the
    /// cursor is. A quote is its paragraphs and verses, blocks of their own
    /// between the same two gaps.
    fn text(&mut self) {
        let t = self.t;
        let mut pos = 0;
        loop {
            let mut end = t.line_end(pos);
            match self.index.line_mark(pos) {
                Some(li) if t.marks[li].kind.is_block() => {
                    // The places before and after a block of code, a verse
                    // or a quote are gaps of their own: with no marker,
                    // they would show as the start and the end of its text.
                    if self.gaps {
                        self.para.push(Piece::Stop(Pos::Before(pos)));
                        self.flush(BlockKind::Gap);
                    }
                    let first = t.marks[li].kind;
                    let mut kind = first;
                    loop {
                        let (base, block) = match kind {
                            Markup::Pre { lang, tangle, tags } => (Style { code: true, ..Style::default() }, BlockKind::Pre { lang, tangle, tags }),
                            Markup::Verse { quote } => (Style::default(), BlockKind::Verse { quote }),
                            _ => (Style::default(), BlockKind::Quote),
                        };
                        let scanned = kind.is_verse();
                        let first_line = pos;
                        let code = self.code.get(&first_line).filter(|_| matches!(kind, Markup::Pre { .. }));
                        self.look = code.map(|c| c.look);
                        let pieces = code.map(|c| (first_line, c.highlights.clone(), c.holes.clone()));
                        loop {
                            self.line_with(pos, end, &base, scanned, pieces.as_ref().map(|(o, h, k)| (*o, &h[..], &k[..])));
                            if scanned && let Some(n) = verse::count(&t.text[pos..end]) {
                                self.para.push(Piece::Count(n));
                            }
                            // Its first line holds the others: folded, they
                            // do not show.
                            if pos == first_line
                                && let Some(f) = self.fold(first_line, &base)
                                && f.folded
                            {
                                end = f.to;
                                break;
                            }
                            // The next line, when it is of the same block (a
                            // paragraph of a quote is one of its own).
                            if kind == Markup::Quote || self.kind_after(end) != Some(kind) {
                                break;
                            }
                            self.para.push(Piece::Text { text: "\n".into(), style: base.clone() });
                            pos = end + 1;
                            end = t.line_end(pos);
                        }
                        self.flush(block);
                        // The next paragraph or verse of the quote.
                        match self.kind_after(end) {
                            Some(k) if first.in_quote() && k.in_quote() => {
                                kind = k;
                                pos = end + 1;
                                end = t.line_end(pos);
                            }
                            _ => break,
                        }
                    }
                    if self.gaps {
                        self.para.push(Piece::Stop(Pos::After(end)));
                        self.flush(BlockKind::Gap);
                    }
                }
                Some(li) => {
                    // A place before the line (its marker), outside of it.
                    self.para.push(Piece::Stop(Pos::Before(pos)));
                    let m = t.marks[li];
                    let shown = self.reveal.contains(&li);
                    // A title's marker is its level; a bullet item keeps
                    // its dot and a checklist item its box, the cursor on
                    // it or not.
                    let marker = match m.kind {
                        Markup::Heading(l, _) if shown => Some(format!("#{l} ")),
                        Markup::Check { .. } | Markup::Bullet { .. } => list_glyph(m.kind),
                        _ if shown => Some(m.kind.marker()),
                        _ => list_glyph(m.kind),
                    };
                    if let Some(marker) = marker {
                        // Clicking a checklist item's box checks or unchecks it.
                        let button = matches!(m.kind, Markup::Check { .. }).then(|| self.action(Action::ToggleCheck(Some(pos))));
                        self.marker(marker, Style { button, ..Style::default() });
                    }
                    let base = Style { bold: matches!(m.kind, Markup::Heading(..)), ..Style::default() };
                    self.line(pos, end, &base, false);
                    // What it holds, folded, does not show.
                    let folded = self.fold(pos, &base).filter(|f| f.folded);
                    self.flush(BlockKind::Line(m.kind, shown));
                    if let Some(f) = folded {
                        end = f.to;
                    }
                }
                // A line of text is a paragraph (an empty one too).
                None => {
                    self.line(pos, end, &Style::default(), false);
                    self.flush(BlockKind::Paragraph);
                }
            }
            if end >= t.text.len() {
                break;
            }
            pos = end + 1;
        }
    }

    /// Bytes `from..to` of a line; `verse`: of a verse, scanned (see the
    /// module's documentation).
    fn line(&mut self, from: usize, to: usize, base: &Style, verse: bool) {
        self.line_with(from, to, base, verse, None);
    }

    /// Bytes `from..to` of a line, as [`Builder::line`]; `syntax`: of a
    /// block of code, where its text starts, what its pieces are and where
    /// its holes are.
    fn line_with(&mut self, from: usize, to: usize, base: &Style, verse: bool, syntax: Option<(usize, &[(std::ops::Range<usize>, Highlight)], &[std::ops::Range<usize>])>) {
        let t = self.t;
        let verse = verse && verse::is_scanned(&t.text[from..to]);
        let syllables = if verse { verse::syllables(&t.text, from, to) } else { vec![] };
        // The letters of the syllables that count (up to the last stressed
        // one), numbered over them: from their first letter to their last
        // (all of a syllable without one).
        let counted = if verse { verse::count(&t.text[from..to]).unwrap_or(0) } else { 0 };
        let numbered: Vec<(usize, usize)> = syllables[..counted.min(syllables.len())]
            .iter()
            .map(|s| {
                let text = &t.text[s.start..s.end];
                // A stress is a letter to Unicode (a modifier letter).
                let letter = |c: char| c.is_alphabetic() && c != STRESS;
                let first = text.find(letter);
                let last = text.rfind(letter).map(|k| k + text[k..].chars().next().map_or(0, char::len_utf8));
                match (first, last) {
                    (Some(a), Some(b)) => (s.start + a, s.start + b),
                    _ => (s.start, s.end),
                }
            })
            .collect();
        for m in t.marks.iter().filter(|m| from <= m.start && m.start < to && m.start < m.end) {
            if let Markup::Image(src, tags) = m.kind {
                self.images.push((src, tags));
            }
        }
        let mut o = from;
        // The style of the spans over `o`: it only changes where a span
        // starts or ends.
        let mut style: Option<Style> = None;
        loop {
            // Right after a stress, the place outside of the spans there is
            // the one before the stress.
            let hidden = verse && t.text[..o].ends_with(STRESS);
            // Anchors here show where a cursor is.
            if self.cursors.contains(&o) {
                for a in t.anchors.iter().filter(|a| a.offset == o) {
                    self.marker(format!("\u{2693}{} ", a.name), base.clone());
                }
            }
            let edge = self.index.is_span_edge(o);
            if edge {
                let seq = t.boundaries(o);
                for d in 0..=seq.len() {
                    if !(hidden && d == 0) {
                        self.para.push(Piece::Stop(Pos::Text(At::new(o, d as u8))));
                    }
                    if let Some(k) = seq.get(d)
                        && self.reveal.contains(&k.mark)
                    {
                        let kind = t.marks[k.mark].kind;
                        let c = if k.open { kind.marker() } else { kind.close_marker() };
                        self.marker(c, base.clone());
                    }
                }
            } else if !hidden {
                self.para.push(Piece::Stop(Pos::Text(At::new(o, 0))));
            }
            for &(a, b) in &numbered {
                if b == o && a < b {
                    self.para.push(Piece::SyllableEnd);
                }
            }
            for (k, &(a, b)) in numbered.iter().enumerate() {
                if a == o {
                    self.para.push(Piece::Syllable(k + 1));
                    if a == b {
                        self.para.push(Piece::SyllableEnd);
                    }
                }
            }
            if o >= to {
                break;
            }
            if edge || style.is_none() {
                let mut s = base.clone();
                for m in t.marks.iter().filter(|m| !m.is_line() && m.start <= o && o < m.end) {
                    match m.kind {
                        Markup::Italic => s.italic = true,
                        Markup::Bold => s.bold = true,
                        Markup::Code => s.code = true,
                        Markup::Link(target) => {
                            s.link = true;
                            s.underline = true;
                            s.button = Some(self.action(Action::GotoInWindow(target.get().to_string())));
                        }
                        Markup::Image(..) => s.image = true,
                        _ => {}
                    }
                }
                style = Some(s);
            }
            let mut style = style.clone().expect("computed above");
            // The characters up to where the markup changes (in a verse, a
            // separator or a stress is a piece of its own; in code, each
            // piece highlighted).
            let mut end = self.index.next_change(o).min(to);
            if let Some((start, highlights, holes)) = syntax {
                let here = o - start;
                let i = highlights.partition_point(|(r, _)| r.end <= here);
                match highlights.get(i) {
                    Some((r, h)) if r.start <= here => {
                        style.syntax = Some(*h);
                        end = end.min(start + r.end);
                    }
                    Some((r, _)) => end = end.min(start + r.start),
                    None => {}
                }
                let i = holes.partition_point(|r| r.end <= here);
                match holes.get(i) {
                    Some(r) if r.start <= here => {
                        style.hole = true;
                        end = end.min(start + r.end);
                    }
                    Some(r) => end = end.min(start + r.start),
                    None => {}
                }
            }
            if verse {
                match t.text[o..].chars().next() {
                    Some(c @ (SEPARATOR | STRESS)) => {
                        if c == SEPARATOR {
                            self.marker("\u{b7}".into(), style);
                        }
                        o += c.len_utf8();
                        continue;
                    }
                    Some(c) => {
                        end = t.text[o..end].find([SEPARATOR, STRESS]).map_or(end, |k| o + k);
                        // Of a stressed syllable, its letters show stressed
                        // (not its spaces nor its punctuation).
                        if syllables.iter().any(|s| s.stressed && s.start <= o && o < s.end) {
                            let letter = c.is_alphabetic();
                            end = t.text[o..end].find(|c: char| c.is_alphabetic() != letter).map_or(end, |k| o + k);
                            style.stress = letter;
                        }
                    }
                    None => {}
                }
            }
            // Up to where the letters of a syllable counted start or end.
            if let Some(x) = numbered.iter().flat_map(|&(a, b)| [a, b]).filter(|&x| o < x && x < end).min() {
                end = x;
            }
            self.para.push(Piece::Chars { text: t.text[o..end].into(), start: o, style });
            o = end;
        }
    }

    /// The document's markup, as it is being edited: a stop at every character.
    fn source(&mut self, src: &SourceView) {
        let style = Style { code: true, ..Style::default() };
        let mut runs = String::new();
        let mut stops = vec![];
        let block = 0;
        for (n, (i, c)) in src.buffer.char_indices().enumerate() {
            if i > 0 {
                stops.push(Stop { block, display: n, pos: Pos::Source(i) });
            }
            runs.push(c);
        }
        let len = src.buffer.chars().count();
        self.view.stops.push(Stop { block, display: 0, pos: Pos::Source(0) });
        self.view.stops.extend(stops);
        if len > 0 {
            self.view.stops.push(Stop { block, display: len, pos: Pos::Source(src.buffer.len()) });
        }
        self.view.blocks.push(ViewBlock {
            kind: BlockKind::Source,
            runs: vec![Run { text: runs, style }],
            len,
            counts: vec![],
            syllables: vec![],
            images: vec![],
            fold: None,
            code: None,
        });
        if let Some(e) = &src.error {
            let len = e.chars().count();
            self.view.blocks.push(ViewBlock {
                kind: BlockKind::Error,
                runs: vec![Run { text: e.clone(), style: Style::default() }],
                len,
                counts: vec![],
                syllables: vec![],
                images: vec![],
                fold: None,
                code: None,
            });
        }
    }

    /// Lays out the pending pieces as one block, recording the stops. Text
    /// is shown as it is: every space counts.
    fn flush(&mut self, kind: BlockKind) {
        let pieces = std::mem::take(&mut self.para);
        let images = std::mem::take(&mut self.images);
        let fold = self.fold.take();
        let code = self.look.take();
        let block = self.view.blocks.len();
        let mut runs: Vec<Run> = vec![];
        let mut stops = vec![];
        let mut counts = vec![];
        let mut syllables = vec![];
        let mut syllable = None;
        let mut len = 0;
        let push = |runs: &mut Vec<Run>, ch: char, style: &Style, len: &mut usize| {
            match runs.last_mut() {
                Some(r) if r.style == *style => r.text.push(ch),
                _ => runs.push(Run { text: ch.to_string(), style: style.clone() }),
            }
            *len += 1;
        };
        for p in &pieces {
            match p {
                Piece::Text { text, style } => text.chars().for_each(|ch| push(&mut runs, ch, style, &mut len)),
                Piece::Chars { text, start, style } => {
                    for (i, ch) in text.char_indices() {
                        if i > 0 {
                            stops.push(Stop { block, display: len, pos: Pos::Text(At::new(start + i, 0)) });
                        }
                        push(&mut runs, ch, style, &mut len);
                    }
                }
                Piece::Stop(pos) => stops.push(Stop { block, display: len, pos: *pos }),
                Piece::Count(n) => counts.push((len, *n)),
                Piece::Syllable(n) => syllable = Some((len, *n)),
                Piece::SyllableEnd => {
                    if let Some((start, n)) = syllable.take() {
                        syllables.push((start, len, n));
                    }
                }
            }
        }
        if len > 0 || !stops.is_empty() {
            self.view.stops.extend(stops);
            self.view.blocks.push(ViewBlock { kind, runs, len, counts, syllables, images, fold, code });
        }
    }
}

/// The headings of a text, for the outline panel: level, text and where each is.
pub fn outline(t: &RichText) -> Vec<(u8, String, Pos)> {
    semantics::outline(t).into_iter().map(|h| (h.level, h.text, Pos::Text(At::new(h.offset, 0)))).collect()
}
