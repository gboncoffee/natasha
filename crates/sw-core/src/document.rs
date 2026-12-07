//! The evaluated document: what a user interface renders.

use std::rc::Rc;

use rustc_hash::FxHashMap;

use sw_graph::text::{EMBED, Mark, RichText};
use sw_graph::{Markup, NodeId};

use crate::value::{Action, Attr, Block, Expansion, Handler, Inline, Item, Origin, Value};

#[derive(Clone, Debug, PartialEq)]
pub enum DocBlock {
    Paragraph(Vec<Inline>),
    /// A heading or a list item.
    Line(Markup, Vec<Inline>),
    /// The value of an expression cell that is not document content.
    Output { value: String, ty: String },
    /// A cell with errors.
    Error(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Document {
    pub blocks: Vec<DocBlock>,
    pub keys: Vec<(Rc<str>, Action)>,
    pub buttons: Vec<(Rc<str>, Action)>,
    /// Event handlers, in document order.
    pub handlers: Vec<Rc<Handler>>,
    /// Expansions offered while typing, in document order.
    pub expansions: Vec<Rc<Expansion>>,
    /// How many of the first keys and expansions come from the editor every
    /// document gets (`std/editor`).
    pub implicit_keys: usize,
    pub implicit_expansions: usize,
}

impl Document {
    pub fn key(&self, key: &str) -> Option<&Action> {
        self.keys.iter().rev().find(|(k, _)| &**k == key).map(|(_, a)| a)
    }

    pub fn button(&self, label: &str) -> Option<&Action> {
        self.buttons.iter().rev().find(|(l, _)| &**l == label).map(|(_, a)| a)
    }

    /// The content as a value of the language (`List<Content>`), for render
    /// backends.
    pub fn content_value(&self) -> Value {
        let text = |t: &str| Value::Text(t.into());
        let rich = |xs: &[Inline]| Value::list(xs.iter().flat_map(Inline::to_rich).collect());
        Value::list(
            self.blocks
                .iter()
                .map(|b| match b {
                    DocBlock::Paragraph(xs) => Value::data("Paragraph", vec![rich(xs)]),
                    DocBlock::Line(Markup::Heading(l), xs) => Value::data("Heading", vec![Value::Int(*l as i64), rich(xs)]),
                    DocBlock::Line(m, xs) => {
                        let (indent, marker) = list_marker(*m);
                        Value::data("Item", vec![Value::Int(indent as i64), text(&marker), rich(xs)])
                    }
                    DocBlock::Output { value, ty } => Value::data("Output", vec![text(value), text(ty)]),
                    DocBlock::Error(e) => Value::data("Error", vec![text(e)]),
                })
                .collect(),
        )
    }

    /// Renders the document content as Markdown (bindings are not included).
    pub fn to_markdown(&self) -> String {
        let mut out = vec![];
        for b in &self.blocks {
            out.push(match b {
                DocBlock::Paragraph(xs) => render_inlines(xs).trim().to_string(),
                DocBlock::Line(m, xs) => format!("{}{}", m.marker(), render_inlines(xs).trim()),
                DocBlock::Output { value, ty } => format!("```\n{value} : {ty}\n```"),
                DocBlock::Error(e) => format!("> **error:** {e}"),
            });
        }
        out.join("\n\n")
    }
}

/// The indentation level of a list item and its marker as written
/// (`-`, `1.`, `[ ]`, `[X]`).
pub fn list_marker(m: Markup) -> (u8, String) {
    match m {
        Markup::Bullet { indent } => (indent, "-".into()),
        Markup::Numbered { indent, n } => (indent, format!("{n}.")),
        Markup::Check { indent, done } => (indent, if done { "[X]" } else { "[ ]" }.into()),
        _ => (0, String::new()),
    }
}

/// Accumulates cell results into a [`Document`]: consecutive inline content
/// forms a run of text (its newlines are kept); blocks end it.
#[derive(Default)]
pub struct DocumentBuilder {
    doc: Document,
    para: Vec<Inline>,
}

impl DocumentBuilder {
    pub fn inline(&mut self, i: &Inline) {
        match i {
            Inline::Seq(xs) => xs.iter().for_each(|x| self.inline(x)),
            other => self.para.push(other.clone()),
        }
    }

    pub fn block(&mut self, b: &Block) {
        self.flush();
        self.doc.blocks.push(match b {
            Block::Paragraph(i) => DocBlock::Paragraph(vec![i.clone()]),
            Block::Line(m, _, i) => DocBlock::Line(*m, vec![i.clone()]),
        });
    }

    pub fn other(&mut self, b: DocBlock) {
        self.flush();
        self.doc.blocks.push(b);
    }

    /// Marks the items added so far as those of the implicit editor; its
    /// event handlers go after the document's own (handlers are tried in
    /// order, keys looked up from the last one).
    pub fn end_implicit(&mut self) -> std::ops::Range<usize> {
        self.doc.implicit_keys = self.doc.keys.len();
        self.doc.implicit_expansions = self.doc.expansions.len();
        0..self.doc.handlers.len()
    }

    pub fn move_handlers_to_end(&mut self, range: std::ops::Range<usize>) {
        let moved: Vec<_> = self.doc.handlers.drain(range).collect();
        self.doc.handlers.extend(moved);
    }

    pub fn item(&mut self, i: &Item) {
        match i {
            Item::Key(k, a) => self.doc.keys.push((k.clone(), a.clone())),
            Item::Button(l, a) => self.doc.buttons.push((l.clone(), a.clone())),
            Item::Handler(h) => self.doc.handlers.push(h.clone()),
            Item::Expansion(e) => self.doc.expansions.push(e.clone()),
        }
    }

    fn flush(&mut self) {
        let para = std::mem::take(&mut self.para);
        if !render_inlines(&para).trim().is_empty() {
            self.doc.blocks.push(DocBlock::Paragraph(para));
        }
    }

    pub fn finish(mut self) -> Document {
        self.flush();
        self.doc
    }
}

fn render_inline(out: &mut String, i: &Inline) {
    match i {
        Inline::Text(t, _) => out.push_str(t),
        Inline::Styled(attr, xs) => {
            let marker = attr.markdown();
            out.push_str(marker);
            xs.iter().for_each(|x| render_inline(out, x));
            out.push_str(marker);
        }
        Inline::Seq(xs) => xs.iter().for_each(|x| render_inline(out, x)),
        Inline::Button(label, _) => out.push_str(&format!("[{label}]")),
        Inline::Anchor(_) => {}
    }
}

/// Renders rich text as Markdown. Text is kept as it is: its newlines are
/// the document's.
pub fn render_inlines(xs: &[Inline]) -> String {
    let mut out = String::new();
    xs.iter().for_each(|x| render_inline(&mut out, x));
    out
}

/// What code embedded in text gives: its value, or its errors (with the
/// interface items it had before them).
pub enum Embedded {
    Value(Value),
    Error(String, Vec<Item>),
}

/// The attribute a span of markup gives its text.
pub fn span_attr(m: Markup) -> Attr {
    match m {
        Markup::Italic => Attr::Italic,
        Markup::Link(_) => Attr::Underline,
        _ => Attr::Bold,
    }
}

/// Rich text for bytes `from..to` of a text item (`node`), its spans
/// styled; `embed(k, offset)` gives what the `k`-th embed shows.
pub fn text_inlines(t: &RichText, node: NodeId, from: usize, to: usize, embed: &mut dyn FnMut(usize) -> Option<Inline>) -> Vec<Inline> {
    let spans: Vec<Mark> = t.marks.iter().filter(|m| !m.is_line() && m.start < m.end && m.start >= from && m.end <= to).copied().collect();
    let mut out = vec![];
    inlines(t, node, from, to, &spans, embed, &mut out);
    out
}

fn inlines(t: &RichText, node: NodeId, from: usize, to: usize, spans: &[Mark], embed: &mut dyn FnMut(usize) -> Option<Inline>, out: &mut Vec<Inline>) {
    let mut pos = from;
    let mut i = 0;
    while i < spans.len() {
        let m = spans[i];
        plain(t, node, pos, m.start, embed, out);
        let inner: Vec<Mark> = spans[i + 1..].iter().take_while(|x| x.start >= m.start && x.end <= m.end).copied().collect();
        let mut kids = vec![];
        inlines(t, node, m.start, m.end, &inner, embed, &mut kids);
        out.push(Inline::Styled(span_attr(m.kind), kids));
        pos = m.end;
        i += 1 + inner.len();
    }
    plain(t, node, pos, to, embed, out);
}

fn plain(t: &RichText, node: NodeId, from: usize, to: usize, embed: &mut dyn FnMut(usize) -> Option<Inline>, out: &mut Vec<Inline>) {
    let mut start = from;
    for (o, _) in t.text[from..to].match_indices(EMBED) {
        let o = from + o;
        if o > start {
            out.push(Inline::Text(t.text[start..o].into(), Some(Origin { node, start })));
        }
        out.extend(embed(o));
        start = o + EMBED.len_utf8();
    }
    if to > start || from == to {
        out.push(Inline::Text(t.text[start..to].into(), Some(Origin { node, start })));
    }
}

/// Adds the content of a text item: its lines, formatted lines as blocks of
/// their own, and what its embedded code gives.
pub fn add_text(b: &mut DocumentBuilder, t: &RichText, node: NodeId, embedded: &dyn Fn(NodeId) -> Embedded) {
    let mut items = vec![];
    // Where the embeds are, and where the line marks start: found once, not
    // at every embed and line.
    let embeds: Vec<usize> = t.text.match_indices(EMBED).map(|(o, _)| o).collect();
    let mut lines: FxHashMap<usize, Markup> = FxHashMap::default();
    for m in t.marks.iter().filter(|m| m.is_line()) {
        lines.entry(m.start).or_insert(m.kind);
    }
    let mut embed = |o: usize| -> Option<Inline> {
        let k = embeds.binary_search(&o).ok()?;
        let e = *t.embeds.get(k)?;
        match embedded(e) {
            // Code in the text shows its value as `show_inline` does; the
            // interface items it makes (keys, buttons…) are the document's too.
            Embedded::Value(v) => {
                items_in(&v, &mut items);
                Some(crate::value::show_inline(&v))
            }
            Embedded::Error(e, last) => {
                items.extend(last);
                Some(Inline::Text(format!("[error: {e}]").into(), None))
            }
        }
    };
    // Runs of plain lines go together (their line breaks included, so a
    // blank line is seen as such); a formatted line is a block of its own.
    let mut pos = 0;
    let mut run = 0;
    loop {
        let end = t.text[pos..].find('\n').map_or(t.text.len(), |k| pos + k);
        if let Some(&kind) = lines.get(&pos) {
            if run < pos {
                // The line break before the formatted line ends the run.
                for x in text_inlines(t, node, run, pos - 1, &mut embed) {
                    b.inline(&x);
                }
            }
            let xs = text_inlines(t, node, pos, end, &mut embed);
            b.block(&Block::Line(kind, Some(node), Inline::Seq(xs)));
            run = (end + 1).min(t.text.len());
        }
        if end >= t.text.len() {
            break;
        }
        pos = end + 1;
    }
    if run < t.text.len() {
        for x in text_inlines(t, node, run, t.text.len(), &mut embed) {
            b.inline(&x);
        }
    }
    for i in &items {
        b.item(i);
    }
}

/// Adds the interface items a value is or holds (an item, or a list of them).
fn items_in(v: &Value, out: &mut Vec<Item>) {
    match v {
        Value::Item(i) => out.push((**i).clone()),
        _ => {
            if let Some(xs) = v.as_list() {
                xs.iter().for_each(|x| items_in(x, out));
            }
        }
    }
}
