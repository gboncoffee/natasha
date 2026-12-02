//! The evaluated document: what a user interface renders.

use std::rc::Rc;

use crate::value::{Action, Block, Handler, Inline, Item};

#[derive(Clone, Debug, PartialEq)]
pub enum DocBlock {
    Heading(u8, Inline),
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
}

impl Document {
    pub fn key(&self, key: &str) -> Option<&Action> {
        self.keys.iter().rev().find(|(k, _)| &**k == key).map(|(_, a)| a)
    }

    pub fn button(&self, label: &str) -> Option<&Action> {
        self.buttons.iter().rev().find(|(l, _)| &**l == label).map(|(_, a)| a)
    }

    /// Renders the document content as Markdown (bindings are not included).
    pub fn to_markdown(&self) -> String {
        let mut out = vec![];
        for b in &self.blocks {
            out.push(match b {
                DocBlock::Heading(level, inline) => {
                    format!("{} {}", "#".repeat(*level as usize), render_inlines(std::slice::from_ref(inline)))
                }
                DocBlock::Paragraph(xs) => render_inlines(xs),
                DocBlock::Output { value, ty } => format!("```\n{value} : {ty}\n```"),
                DocBlock::Error(e) => format!("> **error:** {e}"),
            });
        }
        out.join("\n\n")
    }
}

/// Accumulates cell results into a [`Document`]: consecutive inline content
/// forms paragraphs; blocks and paragraph breaks end them.
#[derive(Default)]
pub struct DocumentBuilder {
    doc: Document,
    para: Vec<Inline>,
}

impl DocumentBuilder {
    pub fn inline(&mut self, i: &Inline) {
        match i {
            Inline::Seq(xs) => xs.iter().for_each(|x| self.inline(x)),
            Inline::Break => self.flush(),
            other => self.para.push(other.clone()),
        }
    }

    pub fn block(&mut self, b: &Block) {
        self.flush();
        self.doc.blocks.push(match b {
            Block::Heading(l, i) => DocBlock::Heading(*l, i.clone()),
            Block::Paragraph(i) => DocBlock::Paragraph(vec![i.clone()]),
        });
    }

    pub fn other(&mut self, b: DocBlock) {
        self.flush();
        self.doc.blocks.push(b);
    }

    pub fn item(&mut self, i: &Item) {
        match i {
            Item::Key(k, a) => self.doc.keys.push((k.clone(), a.clone())),
            Item::Button(l, a) => self.doc.buttons.push((l.clone(), a.clone())),
            Item::Handler(h) => self.doc.handlers.push(h.clone()),
        }
    }

    fn flush(&mut self) {
        let para = std::mem::take(&mut self.para);
        if !render_inlines(&para).is_empty() {
            self.doc.blocks.push(DocBlock::Paragraph(para));
        }
    }

    pub fn finish(mut self) -> Document {
        self.flush();
        self.doc
    }
}

struct Render {
    out: String,
    pending_space: bool,
    at_start: bool,
}

impl Render {
    fn text(&mut self, t: &str) {
        for c in t.chars() {
            if c.is_whitespace() {
                self.pending_space = true;
            } else {
                if self.pending_space && !self.at_start {
                    self.out.push(' ');
                }
                self.out.push(c);
                self.pending_space = false;
                self.at_start = false;
            }
        }
    }

    fn styled(&mut self, marker: &str, xs: &[Inline]) {
        if self.pending_space && !self.at_start {
            self.out.push(' ');
        }
        self.out.push_str(marker);
        self.pending_space = false;
        self.at_start = true;
        xs.iter().for_each(|x| self.inline(x));
        self.out.push_str(marker);
        self.at_start = false;
    }

    fn inline(&mut self, i: &Inline) {
        match i {
            Inline::Text(t, _) => self.text(t),
            Inline::Break => self.pending_space = true,
            Inline::Italic(xs) => self.styled("*", xs),
            Inline::Bold(xs) => self.styled("**", xs),
            Inline::Code(c) => {
                if self.pending_space && !self.at_start {
                    self.out.push(' ');
                }
                self.out.push('`');
                self.out.push_str(c);
                self.out.push('`');
                self.pending_space = false;
                self.at_start = false;
            }
            Inline::Seq(xs) => xs.iter().for_each(|x| self.inline(x)),
        }
    }
}

/// Renders rich text as Markdown, collapsing whitespace runs into one space.
pub fn render_inlines(xs: &[Inline]) -> String {
    let mut r = Render { out: String::new(), pending_space: false, at_start: true };
    xs.iter().for_each(|x| r.inline(x));
    r.out
}
