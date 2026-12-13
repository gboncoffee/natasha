//! Code edited by its structure: its nodes as tree-sitter reads it in its
//! language (see `natasha_syntax::Tree`), its text staying what is edited.
//!
//! `Ctrl+Up` selects the node at each cursor (again, the one around it),
//! and the selections are then *on nodes*: the arrows go through the tree
//! (`Up` to the node around, `Down` to the first one in it, `Left` and
//! `Right` to those beside it, past the first and the last to the node
//! around; `Up` from the outermost leaves the tree), `Backspace` and
//! `Delete` delete the node with its separator, and `Enter` starts another
//! after it. Any other action leaves the nodes (typing replaces the node).
//! On nodes or not, `Ctrl+U` raises the node (replaces what is around it
//! with it), `Ctrl+Shift+Up` and `Ctrl+Shift+Down` swap it with the node
//! before or after it.
//!
//! A word typed in code that names a template of its language (`if`, then
//! `Tab`) expands to it (see `natasha_syntax::templates`); `Alt+W` wraps what is
//! selected in one. The holes of a template are kept as places to fill:
//! `Tab` selects the next one (`Shift+Tab` the one before), and typing
//! fills it. A hole is one while its text is its name.

use std::ops::Range;

use natasha_doc::Markup;
use natasha_doc::semantics;
use natasha_doc::text::At;
use natasha_syntax::{Lang, Template, Tree, rebase, templates};

use super::{Editor, Pos, Selection};
use crate::action::NodeMotion;

/// A hole of a template expanded: bytes of the text to fill, whose text is
/// its name until it is filled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Hole {
    pub range: Range<usize>,
    pub name: &'static str,
}

/// A block of code read in its language.
struct Code {
    /// Where its text starts in the document's.
    offset: usize,
    text: String,
    tree: Tree,
}

impl Code {
    /// Bytes `r` of the document, in the block (`None`: not all in it).
    fn local(&self, r: &Range<usize>) -> Option<Range<usize>> {
        (r.start >= self.offset && r.end <= self.offset + self.text.len()).then(|| r.start - self.offset..r.end - self.offset)
    }

    /// Bytes `r` of the block, in the document.
    fn global(&self, r: Range<usize>) -> Range<usize> {
        r.start + self.offset..r.end + self.offset
    }
}

/// A place of the text of a block of code.
fn place(offset: usize) -> Pos {
    Pos::Text(At::new(offset, 0))
}

/// A selection of bytes `r` of the text, its head at the end.
fn selecting(r: Range<usize>) -> Selection {
    Selection { anchor: place(r.start), head: place(r.end) }
}

/// The indentation of the line of `offset` in `text`.
fn indentation(text: &str, offset: usize) -> &str {
    let start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    let line = &text[start..];
    let line = &line[..line.find('\n').unwrap_or(line.len())];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Editor {
    /// The bytes of the block of code holding `offset` (`None`: it is not
    /// code, or the markup is open).
    fn block_range(&self, offset: usize) -> Option<Range<usize>> {
        let t = &self.doc.text;
        if self.source.is_some() || !matches!(t.line_kind(offset), Some(Markup::Pre { .. })) {
            return None;
        }
        let lines = self.block_lines(offset);
        Some(*lines.first()?..t.line_end(*lines.last()?))
    }

    /// The language of the block of code holding `offset`, if it has a
    /// grammar.
    fn lang_at(&self, offset: usize) -> Option<Lang> {
        let first = self.block_range(offset)?.start;
        let b = semantics::code_blocks(&self.doc.text).into_iter().find(|b| b.offset == first)?;
        self.block_lang_and_file(&b).0
    }

    /// The block of code holding `offset`, read in its language (`None`:
    /// it is not code, or its language has no grammar).
    fn code_at(&self, offset: usize) -> Option<Code> {
        let lang = self.lang_at(offset)?;
        let r = self.block_range(offset)?;
        let text = self.doc.text.text[r.clone()].to_string();
        let tree = Tree::parse(lang, &text)?;
        Some(Code { offset: r.start, text, tree })
    }

    /// The bytes a selection selects, when both its ends are in the text.
    fn bytes(&self, s: Selection) -> Option<Range<usize>> {
        let (lo, hi) = self.ordered(s);
        match (lo, hi) {
            (Pos::Text(a), Pos::Text(b)) => Some(a.offset..b.offset),
            _ => None,
        }
    }

    /// The `i`-th selection, in its block of code read, and its bytes there.
    fn in_code(&self, i: usize) -> Option<(Code, Range<usize>)> {
        let r = self.bytes(self.selections[i])?;
        let code = self.code_at(r.start)?;
        let local = code.local(&r)?;
        Some((code, local))
    }

    /// The selections are on nodes (see the module's documentation), for
    /// this action and the next.
    fn on_nodes(&mut self) {
        self.on_nodes = true;
        self.nodes_kept = true;
    }

    /// The indices of the selections, the last in the text first: edits at
    /// each leave the places of those before it where they are.
    fn from_last(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.selections.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(self.bytes(self.selections[i]).map(|r| r.start)));
        order
    }

    /// Replaces bytes `r` of the text (of code: no formatting in them) with
    /// `s`.
    fn replace(&mut self, r: Range<usize>, s: &str) {
        if r.start < r.end {
            self.text_delete(At::new(r.start, 0), r.end);
        }
        if !s.is_empty() {
            self.edit_text(|t| t.insert(At::new(r.start, 0), s).1);
        }
    }

    /// Whether the main selection is in code read by its structure.
    pub(super) fn structured(&self) -> bool {
        self.selections.get(self.primary).is_some() && self.in_code(self.primary).is_some()
    }

    /// Whether `raise` raises the node of the main selection.
    pub(super) fn can_raise(&self) -> bool {
        let Some((code, r)) = self.selections.get(self.primary).and_then(|_| self.in_code(self.primary)) else { return false };
        let node = if self.on_nodes && code.tree.is_node(r.clone()) { Some(r) } else { code.tree.node(r) };
        node.is_some_and(|n| code.tree.raise_target(&code.text, n).is_some())
    }

    // ------------------------------------------------------------- nodes

    /// `Ctrl+Up`: selects the node at each cursor in code (the smallest
    /// holding its selection), or, on nodes, the one around each. False
    /// when no cursor is in code.
    pub(super) fn select_node(&mut self) -> bool {
        let mut any = false;
        for i in 0..self.selections.len() {
            let Some((code, r)) = self.in_code(i) else { continue };
            let to = if self.on_nodes && code.tree.is_node(r.clone()) { code.tree.parent(r) } else { code.tree.node(r) };
            if let Some(to) = to {
                self.selections[i] = selecting(code.global(to));
                any = true;
            }
        }
        if !any {
            self.status = "no node of code here".into();
            return false;
        }
        self.on_nodes();
        self.normalize();
        true
    }

    /// Moves the selections on nodes through the tree. False when they
    /// are not on nodes, or, going up, when no node is around them: what
    /// the key does otherwise is done.
    pub(super) fn node_motion(&mut self, m: NodeMotion) -> bool {
        if !self.on_nodes {
            return false;
        }
        let mut moved = false;
        let mut nodes = false;
        for i in 0..self.selections.len() {
            let Some((code, r)) = self.in_code(i) else { continue };
            let t = &code.tree;
            if !t.is_node(r.clone()) {
                continue;
            }
            nodes = true;
            let to = match m {
                NodeMotion::Parent => t.parent(r),
                NodeMotion::Child => t.first_child(r),
                NodeMotion::Next | NodeMotion::Prev => t.sibling(r.clone(), m == NodeMotion::Next).or_else(|| t.parent(r)),
            };
            if let Some(to) = to {
                self.selections[i] = selecting(code.global(to));
                moved = true;
            }
        }
        if !nodes || (m == NodeMotion::Parent && !moved) {
            return false;
        }
        if !moved {
            self.status = "no node there".into();
        }
        self.on_nodes();
        self.normalize();
        true
    }

    /// Deletes the nodes selected, each with the separator of the list it
    /// is in (or its lines, alone on them); the node before it is
    /// selected then (or after it). False when not on nodes.
    pub(super) fn delete_node(&mut self) -> bool {
        if !self.on_nodes {
            return false;
        }
        let mut any = false;
        let mut nodes = false;
        for i in self.from_last() {
            let Some((code, r)) = self.in_code(i) else { continue };
            let Some(gone) = code.tree.removal(&code.text, r.clone()) else { continue };
            let before = code.tree.sibling(r.clone(), false);
            let after = code.tree.sibling(r, true).map(|s| s.start - gone.len()..s.end - gone.len());
            let gone = code.global(gone);
            self.replace(gone.clone(), "");
            self.selections[i] = match before.or(after) {
                Some(s) => {
                    nodes = true;
                    selecting(code.global(s))
                }
                None => Selection::caret(place(gone.start)),
            };
            any = true;
        }
        if !any {
            return false;
        }
        if nodes {
            self.on_nodes();
        }
        self.refresh();
        self.normalize();
        true
    }

    /// Starts a node after each node selected: the separator of what holds
    /// it there, the cursor after it. False when not on nodes.
    pub(super) fn add_sibling(&mut self) -> bool {
        if !self.on_nodes {
            return false;
        }
        let mut any = false;
        for i in self.from_last() {
            let Some((code, r)) = self.in_code(i) else { continue };
            let Some((end, sep)) = code.tree.separator(&code.text, r) else { continue };
            let end = end + code.offset;
            self.replace(end..end, &sep);
            self.selections[i] = Selection::caret(place(end + sep.len()));
            any = true;
        }
        if any {
            self.refresh();
            self.normalize();
        }
        any
    }

    /// `Ctrl+U` in code: replaces what is around each node selected (on
    /// nodes) or at each cursor (the smallest holding its selection) with
    /// it, its lines moved to the indentation of what it replaces (see
    /// `Tree::raise_target`); it stays selected. False when no node can be
    /// raised (and, on nodes, says so: what the key does otherwise is not
    /// done).
    pub(super) fn raise(&mut self) -> bool {
        let mut any = false;
        let mut code_seen = false;
        for i in self.from_last() {
            let Some((code, r)) = self.in_code(i) else { continue };
            code_seen = true;
            let node = if self.on_nodes && code.tree.is_node(r.clone()) { Some(r) } else { code.tree.node(r) };
            let Some(node) = node else { continue };
            let Some(target) = code.tree.raise_target(&code.text, node.clone()) else { continue };
            let raised = rebase(&code.text[node.clone()], indentation(&code.text, node.start), indentation(&code.text, target.start));
            let target = code.global(target);
            self.replace(target.clone(), &raised);
            self.selections[i] = selecting(target.start..target.start + raised.len());
            any = true;
        }
        if !any {
            if self.on_nodes && code_seen {
                self.status = "nothing around it to replace".into();
                self.nodes_kept = true;
                return true;
            }
            return false;
        }
        self.on_nodes();
        self.refresh();
        self.normalize();
        true
    }

    /// Swaps each node selected with the one after it (`forward`) or before
    /// it; it stays selected, where it went. False when not on nodes.
    pub(super) fn swap_node(&mut self, forward: bool) -> bool {
        if !self.on_nodes {
            self.status = "select a node first (Ctrl+Up)".into();
            return false;
        }
        let mut any = false;
        for i in self.from_last() {
            let Some((code, r)) = self.in_code(i) else { continue };
            let Some(other) = code.tree.sibling(r.clone(), forward) else { continue };
            let (a, b) = if forward { (r.clone(), other) } else { (other, r.clone()) };
            let swapped = format!("{}{}{}", &code.text[b.clone()], &code.text[a.end..b.start], &code.text[a.clone()]);
            let start = code.global(a.clone()).start;
            self.replace(start..start + (b.end - a.start), &swapped);
            let at = if forward { start + swapped.len() - r.len() } else { start };
            self.selections[i] = selecting(at..at + r.len());
            any = true;
        }
        if !any {
            self.status = "no node beside it".into();
        }
        self.on_nodes();
        if any {
            self.refresh();
            self.normalize();
        }
        any
    }

    // ------------------------------------------------------- templates

    /// The language of the block of code of the main cursor, if it has
    /// templates.
    pub(super) fn templates_here(&self) -> &'static [Template] {
        let Some(r) = self.selections.get(self.primary).and_then(|s| self.bytes(*s)) else { return &[] };
        self.lang_at(r.start).map_or(&[], templates)
    }

    /// The names of the templates of the language of the main cursor's code
    /// (for `Wrap in: `).
    pub(super) fn template_names(&self) -> Vec<String> {
        self.templates_here().iter().map(|t| t.name.to_string()).collect()
    }

    /// The template whose name is the word typed right before the main
    /// cursor, in code, and where the word starts.
    pub(super) fn code_template(&self) -> Option<(Template, usize)> {
        let sel = self.selections.get(self.primary)?;
        let Pos::Text(at) = sel.head else { return None };
        if !sel.is_empty() || self.source.is_some() || !matches!(self.doc.text.line_kind(at.offset), Some(Markup::Pre { .. })) {
            return None;
        }
        let t = &self.doc.text.text;
        if t[at.offset..].chars().next().is_some_and(is_word) {
            return None;
        }
        let before = &t[self.doc.text.line_start(at.offset)..at.offset];
        let word = &before[before.trim_end_matches(is_word).len()..];
        // Most words name no template: the language is not looked for.
        let named = [Lang::Rust, Lang::Go, Lang::C, Lang::SystemVerilog].iter().any(|&l| templates(l).iter().any(|t| t.name == word));
        if word.is_empty() || !named {
            return None;
        }
        let found = self.templates_here().iter().find(|t| t.name == word)?;
        Some((*found, at.offset - word.len()))
    }

    /// Puts template `t` in place of bytes `r` of the code, what they hold
    /// wrapped in it when `wrap`, and keeps its holes. Returns the
    /// selection after it: its first hole, or the place after it.
    fn put_template(&mut self, t: &Template, r: Range<usize>, wrap: bool) -> Selection {
        let unit = self.code_config(r.start).map_or("  ".to_string(), |c| c.unit());
        let indent = indentation(&self.doc.text.text, r.start).to_string();
        let wrapped = self.doc.text.text[r.clone()].to_string();
        let e = t.expand(&unit, &indent, (wrap && !r.is_empty()).then_some((wrapped.as_str(), indent.as_str())));
        self.replace(r.clone(), &e.text);
        let holes: Vec<Hole> = e.holes.iter().map(|(h, name)| Hole { range: r.start + h.start..r.start + h.end, name }).collect();
        let first = holes.first().map(|h| selecting(h.range.clone()));
        self.holes.extend(holes);
        first.unwrap_or_else(|| Selection::caret(place(r.start + e.text.len())))
    }

    /// `Tab` after the name of a template, in code: the name becomes the
    /// template, its first hole selected. False when the word before the
    /// cursor names none.
    pub(super) fn expand_code(&mut self) -> bool {
        let Some((t, start)) = self.code_template() else { return false };
        let Some(Pos::Text(at)) = self.cursor() else { return false };
        let s = self.put_template(&t, start..at.offset, false);
        self.set_caret(s.anchor);
        self.selections[0] = s;
        self.refresh();
        self.normalize();
        true
    }

    /// Wraps the text selected (or, at a cursor, nothing) in template
    /// `name` of the language of its code, at every selection in code.
    pub(super) fn wrap(&mut self, name: &str) -> bool {
        let name = name.trim();
        let mut any = false;
        let mut known = false;
        for i in self.from_last() {
            let Some(r) = self.bytes(self.selections[i]) else { continue };
            let Some(lang) = self.lang_at(r.start) else { continue };
            if self.block_range(r.start).is_none_or(|b| r.end > b.end) {
                continue;
            }
            let Some(t) = templates(lang).iter().find(|t| t.name == name).copied() else { continue };
            known = true;
            self.selections[i] = self.put_template(&t, r, true);
            any = true;
        }
        if !known {
            self.status = format!("no template {name} here");
            return false;
        }
        self.refresh();
        self.normalize();
        any
    }

    // ----------------------------------------------------------- holes

    /// Forgets the holes filled (or gone).
    pub(super) fn prune_holes(&mut self) {
        let t = &self.doc.text.text;
        self.holes.retain(|h| t.get(h.range.clone()) == Some(h.name));
        self.holes.sort_by_key(|h| h.range.start);
        self.holes.dedup();
    }

    /// The holes of the text in bytes `r`.
    pub(super) fn holes_in(&self, r: Range<usize>) -> impl Iterator<Item = &Hole> {
        self.holes.iter().filter(move |h| r.start <= h.range.start && h.range.end <= r.end)
    }

    /// Selects the hole after each selection (`forward`) or before it, in
    /// its block of code (from its first or its last, past those). False
    /// when no block of a cursor has one.
    pub(super) fn goto_hole(&mut self, forward: bool) -> bool {
        self.prune_holes();
        let mut any = false;
        for i in 0..self.selections.len() {
            let Some(r) = self.bytes(self.selections[i]) else { continue };
            let Some(block) = self.block_range(r.start) else { continue };
            let holes: Vec<Range<usize>> = self.holes_in(block).map(|h| h.range.clone()).collect();
            let to = if forward {
                holes.iter().find(|h| h.start >= r.end && **h != r).or(holes.first())
            } else {
                holes.iter().rev().find(|h| h.end <= r.start && **h != r).or(holes.last())
            };
            if let Some(h) = to {
                self.selections[i] = selecting(h.clone());
                any = true;
            }
        }
        if any {
            self.normalize();
        }
        any
    }
}
