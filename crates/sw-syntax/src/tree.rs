//! The structure of code, by tree-sitter: its nodes, by their byte ranges.
//!
//! Only named nodes count (an `if`, a call, an argument; not the keywords
//! and the punctuation between them), and never the root, the whole text.
//! Nodes one inside the other with the same range (a statement that is a
//! call, the `statement_or_null` → `statement` → `statement_item` of
//! SystemVerilog) are one node: what is beside it is beside the outermost
//! of them, what is in it is in the innermost.
//!
//! Text that does not parse still has a structure: its pieces that do, and
//! nodes of errors around those that do not.

use std::cell::RefCell;
use std::ops::Range;

use tree_sitter::{Node, Parser};

use crate::{Lang, langs};

thread_local! {
    static PARSER: RefCell<Parser> = RefCell::new(Parser::new());
}

/// Code read in its language.
pub struct Tree {
    tree: tree_sitter::Tree,
    lang: Lang,
}

/// The outermost node with the range of `n` (but the root).
fn outer(mut n: Node<'_>) -> Node<'_> {
    while let Some(p) = n.parent()
        && p.parent().is_some()
        && p.byte_range() == n.byte_range()
    {
        n = p;
    }
    n
}

/// The innermost named node with the range of `n`.
fn inner(mut n: Node<'_>) -> Node<'_> {
    while let Some(c) = named_children(n).find(|c| c.byte_range() == n.byte_range()) {
        n = c;
    }
    n
}

fn named_children(n: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    (0..n.named_child_count()).filter_map(move |i| n.named_child(i as u32))
}

fn children(n: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    (0..n.child_count()).filter_map(move |i| n.child(i as u32))
}

/// The named nodes with the range of `n`, from the outermost.
fn chain(n: Node<'_>) -> Vec<Node<'_>> {
    let mut out = vec![outer(n)];
    while let Some(c) = out.last().and_then(|&l| named_children(l).find(|c| c.byte_range() == l.byte_range())) {
        out.push(c);
    }
    out
}

/// The named sibling of `n` after it (before it), but those of no text (a
/// piece missing, put in by the parser).
fn named_sibling(n: Node<'_>, forward: bool) -> Option<Node<'_>> {
    let mut s = if forward { n.next_named_sibling() } else { n.prev_named_sibling() };
    while let Some(x) = s {
        if !x.byte_range().is_empty() {
            return Some(x);
        }
        s = if forward { x.next_named_sibling() } else { x.prev_named_sibling() };
    }
    None
}

/// The node `n` is the start of and alone in, as far as it goes (the
/// statement of a call ending in `;`): what is added after it, or deleted
/// with it.
fn alone_in(mut n: Node<'_>) -> Node<'_> {
    while named_sibling(n, true).is_none()
        && named_sibling(n, false).is_none()
        && let Some(p) = n.parent().filter(|p| p.parent().is_some() && p.start_byte() == n.start_byte())
    {
        n = outer(p);
    }
    n
}

/// Whether, between two siblings `a` and `b` (`a` first), there is a
/// separator of a list: a `,` or a `;` of their parent.
fn separated(a: Node<'_>, b: Node<'_>) -> bool {
    let mut s = a.next_sibling();
    while let Some(x) = s.filter(|x| x.start_byte() < b.start_byte()) {
        if !x.is_named() && matches!(x.kind(), "," | ";") {
            return true;
        }
        s = x.next_sibling();
    }
    false
}

/// The start of the line of `offset` in `text`.
fn line_start(text: &str, offset: usize) -> usize {
    text[..offset].rfind('\n').map_or(0, |i| i + 1)
}

/// The end of the line of `offset` in `text` (before its line break).
fn line_end(text: &str, offset: usize) -> usize {
    text[offset..].find('\n').map_or(text.len(), |i| offset + i)
}

/// The indentation of the line of `offset` in `text`.
pub(crate) fn indentation(text: &str, offset: usize) -> &str {
    let line = &text[line_start(text, offset)..line_end(text, offset)];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

impl Tree {
    /// `text` read as code in `lang`.
    pub fn parse(lang: Lang, text: &str) -> Option<Tree> {
        let language = lang.language();
        let tree = PARSER.with(|p| {
            let mut p = p.borrow_mut();
            p.set_language(&language).ok()?;
            p.parse(text, None)
        })?;
        Some(Tree { tree, lang })
    }

    pub fn lang(&self) -> Lang {
        self.lang
    }

    /// The tree, as tree-sitter writes it (for tests and debugging).
    pub fn sexp(&self) -> String {
        self.tree.root_node().to_sexp()
    }

    /// The smallest node holding `r` (the outermost of those with its range).
    fn smallest(&self, r: &Range<usize>) -> Option<Node<'_>> {
        let root = self.tree.root_node();
        if r.end > root.end_byte().max(r.start) {
            return None;
        }
        let mut n = root.named_descendant_for_byte_range(r.start, r.end)?;
        // A place right after a node (a name just typed, before a `)`) is
        // in it, rather than in what holds it.
        if r.is_empty()
            && r.start > 0
            && let Some(before) = root.named_descendant_for_byte_range(r.start - 1, r.start)
            && before.end_byte() >= r.start
            && before.byte_range().len() < n.byte_range().len()
        {
            n = before;
        }
        n.parent().is_some().then(|| outer(n))
    }

    /// The node exactly at `r`.
    fn exact(&self, r: &Range<usize>) -> Option<Node<'_>> {
        self.smallest(r).filter(|n| n.byte_range() == *r)
    }

    /// The smallest node holding `r`: for a place, the innermost node there.
    pub fn node(&self, r: Range<usize>) -> Option<Range<usize>> {
        self.smallest(&r).map(|n| n.byte_range())
    }

    /// Whether `r` is the range of a node.
    pub fn is_node(&self, r: Range<usize>) -> bool {
        self.exact(&r).is_some()
    }

    /// The node around `r`: the smallest holding more than it (`None`: it
    /// is a node of the whole text, the root alone is around it).
    pub fn parent(&self, r: Range<usize>) -> Option<Range<usize>> {
        let mut n = self.smallest(&r)?;
        if n.byte_range() == r {
            n = n.parent()?;
        }
        n.parent().is_some().then(|| outer(n).byte_range())
    }

    /// The first node in the node at `r` (`None`: it holds none, or `r`
    /// is no node).
    pub fn first_child(&self, r: Range<usize>) -> Option<Range<usize>> {
        let n = inner(self.exact(&r)?);
        named_children(n).find(|c| !c.byte_range().is_empty()).map(|c| c.byte_range())
    }

    /// The node after the node at `r` (before it), in what holds it.
    pub fn sibling(&self, r: Range<usize>, forward: bool) -> Option<Range<usize>> {
        named_sibling(self.exact(&r)?, forward).map(|s| s.byte_range())
    }

    /// How many pieces of the text do not parse (nodes of errors, and
    /// pieces missing).
    pub fn errors(&self) -> usize {
        let mut count = 0;
        let mut stack = vec![self.tree.root_node()];
        while let Some(n) = stack.pop() {
            if n.is_error() || n.is_missing() {
                count += 1;
            }
            if n.has_error() {
                stack.extend(children(n));
            }
        }
        count
    }

    /// The categories of the node at `n`, as its language groups its kinds
    /// (see `langs`): a set of bits, empty when it has none.
    fn categories(&self, n: Node<'_>) -> u64 {
        let Some(table) = langs::categories(self.lang) else { return 0 };
        chain(n).iter().fold(0, |c, m| c | table.get(m.kind()).copied().unwrap_or(0))
    }

    /// What the node at `r` (in `text`, the text read) replaces when it is
    /// raised: the nearest node around it that, replaced by it, parses as
    /// well as the text did, with it a node of its own there (the
    /// arguments of `f(x)` do not: `fx` is a name), those of a category
    /// of its own first (an expression around an expression, a statement
    /// around a statement: see `langs`). `None`: there is none (or `r` is
    /// no node).
    pub fn raise_target(&self, text: &str, r: Range<usize>) -> Option<Range<usize>> {
        let n = self.exact(&r)?;
        let own = self.categories(n);
        let errors = self.errors();
        let candidates = |by_category: bool| {
            let mut out = vec![];
            let mut a = n.parent();
            while let Some(anc) = a.filter(|a| a.parent().is_some()) {
                if anc.byte_range() != r {
                    if !by_category || self.categories(anc) & own != 0 {
                        out.push(outer(anc).byte_range());
                    }
                }
                a = anc.parent();
            }
            out.dedup();
            out
        };
        let mut tried = if own != 0 { candidates(true) } else { vec![] };
        tried.extend(candidates(false));
        tried.into_iter().find(|t| {
            let raised = format!("{}{}{}", &text[..t.start], &text[r.clone()], &text[t.end..]);
            let at = t.start..t.start + r.len();
            Tree::parse(self.lang, &raised).is_some_and(|tree| tree.errors() <= errors && tree.is_node(at))
        })
    }

    /// What deleting the node at `r` (in `text`) deletes: with it, the
    /// separator of the list it is in (`,`, `;`) after it, or else before
    /// it; a node alone on its lines, its lines; a node between spaces,
    /// the space after it. A node alone at the start of another (a call
    /// in its statement) goes with it. `None`: `r` is no node.
    pub fn removal(&self, text: &str, r: Range<usize>) -> Option<Range<usize>> {
        let n = alone_in(self.exact(&r)?);
        let r = n.byte_range();
        if let Some(next) = named_sibling(n, true).filter(|&s| separated(n, s)) {
            return Some(r.start..next.start_byte());
        }
        if let Some(prev) = named_sibling(n, false).filter(|&s| separated(s, n)) {
            return Some(prev.end_byte()..r.end);
        }
        let (start, end) = (line_start(text, r.start), line_end(text, r.end));
        if text[start..r.start].trim().is_empty() && text[r.end..end].trim().is_empty() {
            return Some(match (end < text.len(), start > 0) {
                (true, _) => start..end + 1,
                (false, true) => start - 1..end,
                (false, false) => start..end,
            });
        }
        let space = |c: Option<char>| c.is_some_and(|c| c == ' ' || c == '\t');
        if space(text[..r.start].chars().next_back()) {
            let after = text[r.end..].len() - text[r.end..].trim_start_matches([' ', '\t']).len();
            return Some(r.start..r.end + after);
        }
        Some(r)
    }

    /// Where a node is added after the node at `r` (in `text`), and what
    /// goes between them: after it (or after the node it is alone at the
    /// start of, see `removal`), what is between it and the node beside it
    /// when that is a separator of a list (`, `, `,\n    `); else, the
    /// separator of what holds it, as its language says (see `langs`), or
    /// a line break (with the indentation of its line) when it starts its
    /// line, or `, `. `None`: `r` is no node.
    pub fn separator(&self, text: &str, r: Range<usize>) -> Option<(usize, String)> {
        let n = alone_in(self.exact(&r)?);
        let r = n.byte_range();
        self.separator_of(text, n).map(|s| (r.end, s))
    }

    fn separator_of(&self, text: &str, n: Node<'_>) -> Option<String> {
        let r = n.byte_range();
        let indent = indentation(text, r.start);
        let on_line = |sep: &str| sep.replace('\n', &format!("\n{indent}"));
        let next = named_sibling(n, true);
        let prev = named_sibling(n, false);
        if let Some(s) = next.filter(|&s| separated(n, s)) {
            return Some(text[r.end..s.start_byte()].to_string());
        }
        if let Some(s) = prev.filter(|&s| separated(s, n)) {
            return Some(text[s.end_byte()..r.start].to_string());
        }
        // Beside others, apart by spaces: on lines of their own, or not.
        let between = next.map(|s| &text[r.end..s.start_byte()]).or(prev.map(|s| &text[s.end_byte()..r.start]));
        if let Some(b) = between.filter(|b| b.trim().is_empty() && !b.is_empty()) {
            return Some(if b.contains('\n') { on_line("\n") } else { " ".into() });
        }
        let parent = n.parent().map(|p| inner(outer(p)));
        if let Some(sep) = parent.and_then(|p| langs::list_separator(self.lang, p.kind())) {
            return Some(on_line(sep));
        }
        if text[line_start(text, r.start)..r.start].trim().is_empty() {
            return Some(on_line("\n"));
        }
        Some(", ".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ranges of `piece` in `text`: the `n`-th time it is there.
    fn find(text: &str, piece: &str, n: usize) -> Range<usize> {
        let start = text.match_indices(piece).nth(n).unwrap_or_else(|| panic!("{piece:?} in {text:?}")).0;
        start..start + piece.len()
    }

    fn of<'a>(text: &'a str, r: Option<Range<usize>>) -> Option<&'a str> {
        r.map(|r| &text[r])
    }

    #[test]
    fn nodes_around_in_and_beside() {
        let text = "fn main() {\n    foo(a, b);\n    bar();\n}";
        let t = Tree::parse(Lang::Rust, text).unwrap();
        let a = find(text, "a", 1);
        assert_eq!(of(text, t.node(a.start..a.start)), Some("a"));
        assert!(t.is_node(a.clone()));
        assert_eq!(of(text, t.parent(a.clone())), Some("(a, b)"));
        assert_eq!(of(text, t.sibling(a.clone(), true)), Some("b"));
        assert_eq!(t.sibling(a.clone(), false), None);
        // The call and its statement are one node: beside it, the next statement.
        let call = find(text, "foo(a, b);", 0);
        assert_eq!(of(text, t.parent(t.parent(a.clone()).unwrap())), Some("foo(a, b)"));
        assert_eq!(of(text, t.parent(call.start..call.end - 1)), Some("foo(a, b);"));
        assert_eq!(of(text, t.sibling(call.clone(), true)), Some("bar();"));
        assert_eq!(of(text, t.first_child(call.clone())), Some("foo(a, b)"));
        assert_eq!(of(text, t.first_child(call.start..call.end - 1)), Some("foo"));
        // The whole function is the outermost: nothing around it.
        let f = 0..text.len();
        assert!(t.is_node(f.clone()));
        assert_eq!(t.parent(f), None);
        // A place right after a node is in it.
        assert_eq!(of(text, t.node(text.len()..text.len())), Some("{\n    foo(a, b);\n    bar();\n}"));
        let end = find(text, "b", 0).end;
        assert_eq!(of(text, t.node(end..end)), Some("b"));
        // A place between nodes, in no node but the root.
        let two = "fn a() {}\n\nfn b() {}";
        let t = Tree::parse(Lang::Rust, two).unwrap();
        assert_eq!(t.node(10..10), None);
    }

    #[test]
    fn nodes_of_one_range_are_one() {
        let text = "module m;\n  always_comb begin\n    x = 1;\n    y = 2;\n  end\nendmodule";
        let t = Tree::parse(Lang::SystemVerilog, text).unwrap();
        let x = find(text, "x = 1;", 0);
        assert!(t.is_node(x.clone()), "{}", t.sexp());
        assert_eq!(of(text, t.sibling(x.clone(), true)), Some("y = 2;"));
    }

    #[test]
    fn raising_replaces_what_is_around_as_far_as_it_parses() {
        let text = "fn f() { let v = foo(x + 1); let w = a * (y); if a { b } else { c } }";
        let t = Tree::parse(Lang::Rust, text).unwrap();
        // An argument raised replaces the call, not the arguments.
        let x = find(text, "x + 1", 0);
        assert_eq!(of(text, t.raise_target(text, x)), Some("foo(x + 1)"));
        // In a block of an `if`, past the block, which it does not parse as.
        let b = find(text, "b", 0);
        assert_eq!(of(text, t.raise_target(text, b)), Some("if a { b } else { c }"));
        // A block raised out of an `if` among statements.
        let stmts = "fn f() {\n    if a {\n        b();\n    }\n    c();\n}";
        let s = Tree::parse(Lang::Rust, stmts).unwrap();
        let block = find(stmts, "{\n        b();\n    }", 0);
        assert_eq!(of(stmts, s.raise_target(stmts, block)), Some("if a {\n        b();\n    }"));
        // Out of parentheses.
        let y = find(text, "y", 0);
        assert_eq!(of(text, t.raise_target(text, y)), Some("(y)"));
        // Without categories (JSON): the nearest it parses in, as itself.
        let json = "{\"a\": [1, {\"b\": 2}]}";
        let t = Tree::parse(Lang::Json, json).unwrap();
        let two = find(json, "2", 0);
        assert_eq!(of(json, t.raise_target(json, two)), Some("{\"b\": 2}"));
        // Not in the arguments of a call, as a name with the function's.
        let c = "int f(void) { return g(x); }";
        let t = Tree::parse(Lang::Json, c).unwrap();
        let x = find(c, "x", 0);
        assert_eq!(of(c, t.raise_target(c, x.clone())), None);
        let t = Tree::parse(Lang::C, c).unwrap();
        assert_eq!(of(c, t.raise_target(c, x)), Some("g(x)"));
    }

    #[test]
    fn removal_takes_separators_and_lines() {
        let cases: &[(Lang, &str, &str, &str)] = &[
            (Lang::Rust, "fn f() { g(a, b, c); }", "b", "fn f() { g(a, c); }"),
            (Lang::Rust, "fn f() { g(a, b, c); }", "c", "fn f() { g(a, b); }"),
            (Lang::Rust, "struct S {\n    a: u8,\n    b: u8,\n}", "b: u8", "struct S {\n    a: u8,\n}"),
            (Lang::Rust, "fn f() {\n    x();\n    y();\n}", "y();", "fn f() {\n    x();\n}"),
            (Lang::Rust, "fn f() {\n    x();\n    y();\n}", "y()", "fn f() {\n    x();\n}"),
            (Lang::Go, "package p\n\nfunc f() {\n\tx()\n\ty()\n}", "x()", "package p\n\nfunc f() {\n\ty()\n}"),
            (Lang::C, "int a[] = {1, 2, 3};", "1", "int a[] = {2, 3};"),
        ];
        for &(lang, text, piece, after) in cases {
            let t = Tree::parse(lang, text).unwrap();
            let r = t.removal(text, find(text, piece, 0)).unwrap();
            assert_eq!(format!("{}{}", &text[..r.start], &text[r.end..]), after, "{piece:?} of {text:?}");
        }
    }

    #[test]
    fn separators_follow_the_list() {
        let cases: &[(Lang, &str, &str, &str)] = &[
            (Lang::Rust, "fn f() { g(a, b); }", "a", ", "),
            (Lang::Rust, "fn f() { g(a); }", "a", ", "),
            (Lang::Rust, "struct S {\n    a: u8,\n    b: u8,\n}", "b: u8", ",\n    "),
            (Lang::Rust, "struct S {\n    a: u8,\n}", "a: u8", ",\n    "),
            (Lang::Rust, "fn f() {\n    x();\n}", "x();", "\n    "),
            (Lang::Go, "package p\n\nfunc f(a int) {}", "a int", ", "),
            (Lang::C, "enum e {\n  A\n};", "A", ",\n  "),
            (Lang::SystemVerilog, "module m(\n  input a\n);\nendmodule", "input a", ",\n  "),
        ];
        for &(lang, text, piece, sep) in cases {
            let t = Tree::parse(lang, text).unwrap();
            let r = find(text, piece, 0);
            assert_eq!(t.separator(text, r.clone()).map(|(_, s)| s).as_deref(), Some(sep), "{piece:?} of {text:?}: {}", t.sexp());
        }
    }

    #[test]
    fn errors_are_counted() {
        assert_eq!(Tree::parse(Lang::Rust, "fn f() {}").unwrap().errors(), 0);
        assert!(Tree::parse(Lang::Rust, "fn f( {").unwrap().errors() > 0);
    }
}
