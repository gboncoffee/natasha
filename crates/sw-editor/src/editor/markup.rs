//! Editing the text of a document: one node per text cell, a string with
//! its formatting as ranges (see `sw_graph::text`). Typing, deleting and
//! line breaks are those of a plain text editor; markers typed in the text
//! are offered as expansions; deleting a marker removes its formatting.

use std::rc::Rc;

use sw_core::value::Expansion;
use sw_graph::text::{At, EMBED, RichText, Shift};
use sw_graph::{Edit, Markup, Node, NodeId, Slot};

use super::{Editor, Pos};
use crate::structure::StructView;

/// What a markup expansion does once its marker is taken out of the text.
enum Make {
    Span(Markup),
    /// A link: its target is asked for (`make_link`), then inserted there.
    Link,
    Code,
    Block,
    Line(Markup),
}

impl Editor {
    /// The text of a text cell.
    pub(super) fn text_of(&self, node: NodeId) -> Option<RichText> {
        self.engine.text_cell(node).cloned()
    }

    /// Edits the text of a text cell; the places of the cursors in it move
    /// along. `f` returns the shift its edit made.
    pub(super) fn edit_text(&mut self, node: NodeId, f: impl FnOnce(&mut RichText) -> Shift) -> Option<Shift> {
        let mut t = self.text_of(node)?;
        let shift = f(&mut t);
        self.engine.apply(Edit::Replace { id: node, node: Node::TextItem(t) });
        let sh = shift.clone();
        self.map(|q| match q {
            Pos::Text { node: n, at } if n == node => Pos::Text { node, at: sh.map(at) },
            Pos::Before { node: n, offset } if n == node => Pos::Before { node, offset: sh.map(At::new(offset, 0)).offset },
            q => q,
        });
        Some(shift)
    }

    /// Inserts text at a place of a text cell; returns the place after it.
    pub(super) fn text_insert(&mut self, node: NodeId, at: At, s: &str) -> Option<At> {
        let mut after = at;
        self.edit_text(node, |t| {
            let (p, sh) = t.insert(at, s);
            after = p;
            sh
        })?;
        Some(after)
    }

    /// Deletes bytes `from..to` of a text cell.
    pub(super) fn text_delete(&mut self, node: NodeId, from: At, to: usize) {
        self.edit_text(node, |t| t.delete(from, to).0);
    }

    /// Deleting next to the cursor in text, when it is a marker (Backspace
    /// right after one, Delete right before one; at the start of a
    /// formatted line, its marker) or a character: true when done.
    pub(super) fn text_delete_at(&mut self, node: NodeId, at: At, backward: bool) -> bool {
        let Some(t) = self.text_of(node) else { return false };
        let seq = t.boundaries(at.offset);
        if backward && at.depth > 0 {
            let mark = seq[at.depth as usize - 1].mark;
            self.edit_text(node, |t| t.remove_mark(mark));
            return true;
        }
        if !backward && (at.depth as usize) < seq.len() {
            let mark = seq[at.depth as usize].mark;
            self.edit_text(node, |t| t.remove_mark(mark));
            return true;
        }
        if backward
            && let Some(li) = t.line_mark(at.offset)
            && t.marks[li].start == at.offset
        {
            self.edit_text(node, |t| t.remove_mark(li));
            return true;
        }
        if backward {
            let Some(prev) = super::prev_boundary(&t.text, at.offset) else { return false };
            let depth = t.max_depth(prev) + at.depth;
            self.text_delete(node, At::new(prev, depth), at.offset);
            // The place where the character was: past the markers before it.
            let max = self.text_of(node).map_or(0, |t| t.max_depth(prev));
            self.map(|q| match q {
                Pos::Text { node: n, at: a } if n == node && a.offset == prev && a.depth > max => Pos::Text { node, at: At::new(prev, max) },
                q => q,
            });
        } else {
            let Some(next) = super::next_boundary(&t.text, at.offset) else { return false };
            self.text_delete(node, at, next);
        }
        true
    }

    /// What a markup expansion would do at the caret, and how many bytes of
    /// the text before the caret its trigger takes: `\name` typed there, a
    /// prefix of the expansion's name (`\bo` for `bold`). Spans and code
    /// apply anywhere in the text; the kinds of a line and blocks of code
    /// only alone at the start of a line (after its indentation).
    fn markup_at(&self, e: &Expansion) -> Option<(Make, usize)> {
        let sel = self.selections.get(self.primary)?;
        let Pos::Text { node, at } = sel.head else { return None };
        if !sel.is_empty() {
            return None;
        }
        let (word, true) = self.typed_word()? else { return None };
        if !e.name.starts_with(&*word) {
            return None;
        }
        let t = self.engine.text_cell(node)?;
        let remove = word.len() + 1;
        let start = at.offset - remove;
        // What is before the trigger on its line, when it may start the line
        // (on a formatted line, its content does not start a line).
        let prefix = t.line_mark(start).is_none().then(|| &t.text[t.line_start(start)..start]);
        let alone = prefix.filter(|p| p.chars().all(|c| c == ' '));
        let indent = |p: &str| (p.len() / 2).min(u8::MAX as usize) as u8;
        let span = |m: Markup| {
            // Not inside a span of the same kind (nor a link in a link).
            let same = |k: Markup| std::mem::discriminant(&k) == std::mem::discriminant(&m);
            (!t.spans_at(At::new(start, 0)).iter().any(|&i| same(t.marks[i].kind))).then_some((Make::Span(m), remove))
        };
        match &*e.template {
            "bold" => span(Markup::Bold),
            "italic" => span(Markup::Italic),
            "link" => span(Markup::Link(sw_graph::LinkTarget::new("?"))).map(|_| (Make::Link, remove)),
            "code" => Some((Make::Code, remove)),
            "block" => (alone? == "").then_some((Make::Block, remove)),
            "bullet" => Some((Make::Line(Markup::Bullet { indent: indent(alone?) }), remove + alone?.len())),
            "numbered" => Some((Make::Line(Markup::Numbered { indent: indent(alone?), n: 1 }), remove + alone?.len())),
            "check" => Some((Make::Line(Markup::Check { indent: indent(alone?), done: false }), remove + alone?.len())),
            kind => {
                let level = match kind.strip_prefix("heading")? {
                    "" => 1,
                    l => l.parse().ok().filter(|l| (1..=6).contains(l))?,
                };
                (alone? == "").then_some((Make::Line(Markup::Heading(level)), remove))
            }
        }
    }

    /// The markup expansions that apply at the caret, in document order.
    pub(super) fn markup_suggestions(&self) -> Vec<Rc<Expansion>> {
        let mut seen: Vec<Rc<str>> = vec![];
        let mut out = vec![];
        for e in self.engine.document().expansions.iter().rev() {
            if e.markup && !seen.contains(&e.name) && self.markup_at(e).is_some() {
                seen.push(e.name.clone());
                out.push(e.clone());
            }
        }
        out.reverse();
        out
    }

    /// Accepts a markup expansion: takes its marker out of the text and
    /// formats the text there (a span, the line, or code).
    pub(super) fn expand_markup(&mut self, e: &Expansion) -> bool {
        let Some((make, remove)) = self.markup_at(e) else { return false };
        let Some(Pos::Text { node, at }) = self.cursor() else { return false };
        let start = At::new(at.offset - remove, 0);
        self.text_delete(node, start, at.offset);
        match make {
            Make::Span(m) => {
                let mut inside = start;
                self.edit_text(node, |t| {
                    let (p, sh) = t.add_span(start, m);
                    inside = p;
                    sh
                });
                self.set_caret(Pos::Text { node, at: inside });
            }
            Make::Link => {
                self.set_caret(Pos::Text { node, at: start });
                let callback = sw_core::value::Callback(sw_core::Value::Builtin(sw_core::builtins::Builtin::MakeLink));
                self.prompt = Some(super::Prompt { question: "Link to: ".into(), text: String::new(), cursor: 0, callback: Rc::new(callback) });
            }
            Make::Code => {
                let hole = self.engine.detached(|g| g.add(Node::Hole));
                self.edit_text(node, |t| t.insert_embed(start, hole).1);
                self.structure = Some(StructView { cell: hole, token: None, edge: None });
                self.set_caret(Pos::Slot(Slot::Node(hole)));
            }
            Make::Block => {
                let Some(cell) = self.split_text(node, start.offset, "?;") else { return false };
                let Node::ExprItem(hole) = *self.engine.graph().get(cell) else { return false };
                self.structure = Some(StructView { cell, token: None, edge: None });
                self.set_caret(Pos::Slot(Slot::Node(hole)));
            }
            Make::Line(m) => {
                self.edit_text(node, |t| {
                    t.set_line(start.offset, m);
                    Shift::None
                });
                self.set_caret(Pos::Text { node, at: start });
            }
        }
        self.refresh();
        self.normalize();
        true
    }

    /// Splits a text cell at an offset around new code cells (parsed from
    /// `code`): the text before, the code, the text after (a line break at
    /// the split goes away: the code is on lines of its own). Returns the
    /// first new cell.
    pub(super) fn split_text(&mut self, node: NodeId, offset: usize, code: &str) -> Option<NodeId> {
        let t = self.text_of(node)?;
        let index = self.engine.cell_index(node)?;
        let (mut a, mut b) = split_rich(&t, offset);
        if a.text.ends_with('\n') && a.marks.iter().all(|m| m.end < a.text.len()) {
            a.text.pop();
        }
        let mut drop = 0;
        if b.text.starts_with('\n') && b.marks.iter().all(|m| m.start > 0) {
            let (_, rest) = split_rich(&b, 1);
            b = rest;
            drop = 1;
        }
        let cells = self.engine.detached(|g| sw_syntax::parse_items(g, code)).ok()?;
        let first = *cells.first()?;
        let a_len = a.text.len();
        self.engine.apply(Edit::Replace { id: node, node: Node::TextItem(a) });
        let rest = self.engine.detached(|g| g.add(Node::TextItem(b)));
        let mut new = cells;
        new.push(rest);
        self.engine.insert_cells(index + 1, &new);
        self.map(|q| match q {
            Pos::Text { node: n, at } if n == node && at.offset >= offset => {
                Pos::Text { node: rest, at: At::new(at.offset.saturating_sub(offset + drop), at.depth) }
            }
            Pos::Text { node: n, at } if n == node && at.offset > a_len => Pos::Text { node, at: At::new(a_len, 0) },
            q => q,
        });
        Some(first)
    }

    /// `unwrap()` in text: removes the innermost formatting around the
    /// cursor (a span, else the line's).
    pub(super) fn unwrap_markup(&mut self) -> bool {
        let Some(Pos::Text { node, at }) = self.cursor() else { return false };
        let Some(t) = self.text_of(node) else { return false };
        let inner = t.spans_at(at).into_iter().max_by_key(|&i| t.marks[i].start);
        let Some(i) = inner.or_else(|| t.line_mark(at.offset)) else { return false };
        self.edit_text(node, |t| t.remove_mark(i));
        true
    }

    /// Removes code embedded in text (a lone hole left behind, a deleted embed).
    pub(super) fn remove_embed(&mut self, unit: NodeId) -> bool {
        let g = self.engine.graph();
        let Some(node) = g.parent(unit).filter(|&p| matches!(g.get(p), Node::TextItem(_))) else { return false };
        let Some(t) = self.text_of(node) else { return false };
        let Some(k) = t.embeds.iter().position(|e| *e == unit) else { return false };
        let Some(o) = t.embed_offset(k) else { return false };
        self.text_delete(node, At::new(o, 0), o + EMBED.len_utf8());
        self.map(|q| match q {
            Pos::Cell(c) if c == unit => Pos::Text { node, at: At::new(o, 0) },
            q => q,
        });
        true
    }

    /// The place right after code embedded in text.
    pub(super) fn after_embed(&self, unit: NodeId) -> Option<Pos> {
        let node = self.engine.graph().parent(unit)?;
        let t = self.engine.text_cell(node)?;
        let k = t.embeds.iter().position(|e| *e == unit)?;
        let o = t.embed_offset(k)? + EMBED.len_utf8();
        Some(Pos::Text { node, at: At::new(o, 0) })
    }

    /// The plain text of a range of a text cell (code as it is written).
    pub(super) fn text_range(&self, node: NodeId, from: usize, to: usize) -> String {
        let Some(t) = self.engine.text_cell(node) else { return String::new() };
        let mut out = String::new();
        for (o, c) in t.text[from..to].char_indices() {
            if c == EMBED {
                if let Some(&e) = t.embed_at(from + o).and_then(|k| t.embeds.get(k)) {
                    out.push('`');
                    out.push_str(&sw_syntax::print_node(self.engine.graph(), e));
                    out.push('`');
                }
            } else {
                out.push(c);
            }
        }
        out
    }

}

/// Rich text cut at an offset: what is before and what is after (marks
/// across the cut are cut too; a line mark goes with its line's start).
pub fn split_rich(t: &RichText, offset: usize) -> (RichText, RichText) {
    let k = t.text[..offset].matches(EMBED).count();
    let mut a = RichText { text: t.text[..offset].to_string(), marks: vec![], embeds: t.embeds[..k].to_vec() };
    let mut b = RichText { text: t.text[offset..].to_string(), marks: vec![], embeds: t.embeds[k..].to_vec() };
    for m in &t.marks {
        if m.start < offset || (m.start == offset && m.end == offset && offset > 0 && !m.is_line()) {
            let mut x = *m;
            x.end = x.end.min(offset);
            if x.start < x.end || m.start == m.end || m.is_line() {
                a.marks.push(x);
            }
        }
        if m.end > offset || (m.start >= offset && (m.is_line() || m.start < m.end)) {
            if m.start < offset && m.is_line() {
                continue;
            }
            let mut x = *m;
            x.start = x.start.max(offset) - offset;
            x.end -= offset;
            if x.start < x.end || m.is_line() {
                b.marks.push(x);
            }
        }
    }
    (a, b)
}
