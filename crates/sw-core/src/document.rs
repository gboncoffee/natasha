//! The evaluated document: what a user interface renders.

use std::rc::Rc;

use crate::value::{Action, Block, Expansion, Handler, Inline, Item, Value};

#[derive(Clone, Debug, PartialEq)]
pub enum DocBlock {
    Paragraph(Vec<Inline>),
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
    /// document gets (`std/editor`, unless `#no_editor`).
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
        Value::list(
            self.blocks
                .iter()
                .map(|b| match b {
                    DocBlock::Paragraph(xs) => Value::data("Paragraph", vec![Value::list(xs.iter().flat_map(Inline::to_rich).collect())]),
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
                DocBlock::Output { value, ty } => format!("```\n{value} : {ty}\n```"),
                DocBlock::Error(e) => format!("> **error:** {e}"),
            });
        }
        out.join("\n\n")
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
    }
}

/// Renders rich text as Markdown. Text is kept as it is: its newlines are
/// the document's.
pub fn render_inlines(xs: &[Inline]) -> String {
    let mut out = String::new();
    xs.iter().for_each(|x| render_inline(&mut out, x));
    out
}
