//! Canonical pretty printer: graph → text. Parsing the output yields a graph
//! with the same structure (round trip).
//!
//! The graph keeps no formatting, so the printer decides it: function bodies,
//! the branches of `if` and the arms of `match` always go on their own lines;
//! any other expression stays on one line when it fits in [`WIDTH`] columns,
//! otherwise its parts (arguments, list elements…) go on their own lines,
//! indented by [`INDENT`] spaces (Wadler's "prettier printer").

use sw_graph::{Binding, Graph, Node, NodeId, Slot};

const PREC_OPEN: u8 = 0;
const PREC_UNARY: u8 = 6;
const PREC_CALL: u8 = 7;
const PREC_ATOM: u8 = 8;

/// Line width the printer aims for.
pub const WIDTH: usize = 80;
/// Spaces per indentation level.
pub const INDENT: usize = 2;

pub struct Printer<'g> {
    g: &'g Graph,
}

/// A layout document: text with optional line breaks.
enum Doc {
    Text(String),
    /// A space when the enclosing group fits on one line, else a newline.
    Line,
    /// Nothing when the enclosing group fits on one line, else a newline.
    SoftLine,
    /// Always a newline (the enclosing groups break too).
    HardLine,
    /// The content with one more level of indentation after its newlines.
    Nest(Box<Doc>),
    /// Laid out on one line if it fits, else with its own lines broken.
    Group(Box<Doc>),
    Cat(Vec<Doc>),
    /// The text of the content comes from a slot of the graph (no width).
    Mark(Slot, Box<Doc>),
    /// Text of a syntactic kind (for coloring).
    Styled(Highlight, String),
}

/// What a piece of code is, for coloring it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Highlight {
    #[default]
    Keyword,
    /// A name being defined (definitions, parameters, pattern variables).
    Definition,
    /// A name being used.
    Variable,
    Constructor,
    Type,
    /// Integers and booleans.
    Constant,
    String,
    Prose,
    Operator,
    /// A hole, `?`.
    Hole,
}

/// Text of a syntactic kind.
fn hl(kind: Highlight, s: impl Into<String>) -> Doc {
    Doc::Styled(kind, s.into())
}

fn kw(s: &str) -> Doc {
    hl(Highlight::Keyword, s)
}

/// A name used in code: a constructor when its last segment is capitalized.
fn var_kind(name: &str) -> Highlight {
    let last = name.rsplit('.').next().unwrap_or(name);
    if last.starts_with(|c: char| c.is_ascii_uppercase()) { Highlight::Constructor } else { Highlight::Variable }
}

fn text(s: impl Into<String>) -> Doc {
    Doc::Text(s.into())
}

fn nest(d: Doc) -> Doc {
    Doc::Nest(Box::new(d))
}

fn group(d: Doc) -> Doc {
    Doc::Group(Box::new(d))
}

fn cat(xs: Vec<Doc>) -> Doc {
    Doc::Cat(xs)
}

fn mark(slot: Slot, d: Doc) -> Doc {
    Doc::Mark(slot, Box::new(d))
}

/// Characters `start..end` (byte offsets) of some code are of a kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HighlightSpan {
    pub start: usize,
    pub end: usize,
    pub kind: Highlight,
}

/// Characters `start..end` (byte offsets) of a projection show `slot`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotSpan {
    pub start: usize,
    pub end: usize,
    pub slot: Slot,
}

/// The printed text of an item and where each of its slots (nodes and
/// names) is in it. Spans are in the order their slots start, enclosing
/// slots before the ones they contain.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Projection {
    pub text: String,
    pub spans: Vec<SlotSpan>,
    /// The kind of each piece of code that is not punctuation, in order.
    pub highlights: Vec<HighlightSpan>,
}

/// `open` elements separated by commas `close`: on one line, or one element
/// per line, indented.
fn bracketed(open: &str, xs: Vec<Doc>, close: &str) -> Doc {
    if xs.is_empty() {
        return text(format!("{open}{close}"));
    }
    let mut inner = vec![Doc::SoftLine];
    let n = xs.len();
    for (i, x) in xs.into_iter().enumerate() {
        inner.push(x);
        if i + 1 < n {
            inner.push(text(","));
            inner.push(Doc::Line);
        }
    }
    group(cat(vec![text(open), nest(cat(inner)), Doc::SoftLine, text(close)]))
}

/// Columns a piece of text takes (up to its first newline), and whether it
/// contains a newline.
fn measure(s: &str) -> (usize, bool) {
    match s.find('\n') {
        Some(i) => (s[..i].chars().count(), true),
        None => (s.chars().count(), false),
    }
}

/// Whether the rest of the current line fits in `room` columns: `next` laid
/// out flat, followed by what remains on the stack until its next newline.
fn fits(mut room: isize, next: &Doc, rest: &[(usize, bool, &Doc)]) -> bool {
    let mut stack: Vec<(bool, &Doc)> = vec![(true, next)];
    let mut rest = rest.iter().rev();
    loop {
        let (flat, d) = match stack.pop() {
            Some(x) => x,
            None => match rest.next() {
                Some(&(_, flat, d)) => (flat, d),
                None => return true,
            },
        };
        match d {
            Doc::Text(s) | Doc::Styled(_, s) => {
                let (w, newline) = measure(s);
                room -= w as isize;
                if room < 0 {
                    return false;
                }
                if newline {
                    return true;
                }
            }
            Doc::HardLine => return !flat,
            Doc::Line | Doc::SoftLine if !flat => return true,
            Doc::Line => room -= 1,
            Doc::SoftLine => {}
            Doc::Nest(d) | Doc::Group(d) | Doc::Mark(_, d) => stack.push((flat, d)),
            Doc::Cat(xs) => stack.extend(xs.iter().rev().map(|x| (flat, x))),
        }
        if room < 0 {
            return false;
        }
    }
}

/// What the layout stack holds: a document to lay out (indentation, flat),
/// or the end of a slot's span.
enum Task<'d> {
    Lay(usize, bool, &'d Doc),
    Close(usize),
}

/// The documents of the stack (what `fits` looks at).
fn rest<'d>(stack: &[Task<'d>]) -> Vec<(usize, bool, &'d Doc)> {
    stack.iter().filter_map(|t| if let Task::Lay(i, f, d) = t { Some((*i, *f, *d)) } else { None }).collect()
}

fn render(doc: &Doc) -> Projection {
    let mut out = Projection::default();
    let mut col = 0usize;
    let mut stack: Vec<Task> = vec![Task::Lay(0, false, doc)];
    while let Some(task) = stack.pop() {
        let (indent, flat, d) = match task {
            Task::Lay(i, f, d) => (i, f, d),
            Task::Close(span) => {
                out.spans[span].end = out.text.len();
                continue;
            }
        };
        match d {
            Doc::Styled(kind, s) => {
                let start = out.text.len();
                out.text.push_str(s);
                out.highlights.push(HighlightSpan { start, end: out.text.len(), kind: *kind });
                col = match s.rfind('\n') {
                    Some(i) => s[i + 1..].chars().count(),
                    None => col + s.chars().count(),
                };
            }
            Doc::Text(s) => {
                out.text.push_str(s);
                col = match s.rfind('\n') {
                    Some(i) => s[i + 1..].chars().count(),
                    None => col + s.chars().count(),
                };
            }
            Doc::HardLine => {
                out.text.push('\n');
                out.text.extend(std::iter::repeat_n(' ', indent));
                col = indent;
            }
            Doc::Line | Doc::SoftLine if !flat => {
                out.text.push('\n');
                out.text.extend(std::iter::repeat_n(' ', indent));
                col = indent;
            }
            Doc::Line => {
                out.text.push(' ');
                col += 1;
            }
            Doc::SoftLine => {}
            Doc::Nest(d) => stack.push(Task::Lay(indent + INDENT, flat, d)),
            Doc::Group(d) => {
                let flat = flat || fits(WIDTH as isize - col as isize, d, &rest(&stack));
                stack.push(Task::Lay(indent, flat, d));
            }
            Doc::Cat(xs) => stack.extend(xs.iter().rev().map(|x| Task::Lay(indent, flat, x))),
            Doc::Mark(slot, d) => {
                let at = out.text.len();
                out.spans.push(SlotSpan { start: at, end: at, slot: *slot });
                stack.push(Task::Close(out.spans.len() - 1));
                stack.push(Task::Lay(indent, flat, d));
            }
        }
    }
    out
}

pub fn escape_prose(text: &str) -> String {
    text.replace('\\', "\\\\").replace("*/", "*\\/")
}

pub fn escape_str(text: &str) -> String {
    let mut s = String::with_capacity(text.len() + 2);
    s.push('"');
    for c in text.chars() {
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            '\n' => s.push_str("\\n"),
            '\t' => s.push_str("\\t"),
            '\r' => s.push_str("\\r"),
            c => s.push(c),
        }
    }
    s.push('"');
    s
}

/// Prints a whole document (in the markup format).
pub fn print_document(g: &Graph, doc: NodeId) -> String {
    crate::markup::print_document_items(g, g.items(doc))
}

/// Prints items as code, one after the other.
pub fn print_code(g: &Graph, items: &[NodeId]) -> String {
    let mut out = String::new();
    for &item in items {
        out.push_str(&print_item(g, item));
        out.push('\n');
    }
    out
}

/// Prints one item, including its terminating `;` when needed.
pub fn print_item(g: &Graph, id: NodeId) -> String {
    project_item(g, id).text
}

/// Prints one item like [`print_item`], recording where each slot is.
pub fn project_item(g: &Graph, id: NodeId) -> Projection {
    let p = Printer { g };
    render(&p.item(id))
}

/// Projects an item, or an expression on its own (code embedded in text).
pub fn project_node(g: &Graph, id: NodeId) -> Projection {
    if g.get(id).is_item() {
        return project_item(g, id);
    }
    let p = Printer { g };
    render(&p.expr(id, PREC_OPEN))
}

/// Prints any node (item, expression, pattern or type).
pub fn print_node(g: &Graph, id: NodeId) -> String {
    let p = Printer { g };
    let doc = match g.get(id) {
        Node::Doc(_) => return print_document(g, id),
        n if n.is_item() => return print_item(g, id),
        n if is_pattern(n) => p.pat(id),
        n if is_type(n) => p.ty(id),
        _ => p.expr(id, PREC_OPEN),
    };
    render(&doc).text
}

fn is_pattern(n: &Node) -> bool {
    matches!(
        n,
        Node::PWild
            | Node::PVar(_)
            | Node::PInt(_)
            | Node::PStr(_)
            | Node::PBool(_)
            | Node::PUnit
            | Node::PTuple(_)
            | Node::PList(_)
            | Node::PCtor(..)
    )
}

fn is_type(n: &Node) -> bool {
    matches!(n, Node::TCon(..) | Node::TVar(_) | Node::TFn(..) | Node::TTuple(_) | Node::TUnit)
}

fn expr_prec(n: &Node) -> u8 {
    match n {
        Node::LetIn(..) | Node::If(..) => PREC_OPEN,
        Node::Binary(op, ..) => op.precedence(),
        Node::Unary(..) => PREC_UNARY,
        Node::Call(..) => PREC_CALL,
        _ => PREC_ATOM,
    }
}

/// A binder's name; an empty one is a hole.
fn binder(n: &str) -> Doc {
    if n.is_empty() { hl(Highlight::Hole, "?") } else { hl(Highlight::Definition, n) }
}

/// Elements separated by `", "`, on one line (patterns and types).
fn sep(xs: Vec<Doc>) -> Doc {
    let mut out = vec![];
    for (i, x) in xs.into_iter().enumerate() {
        if i > 0 {
            out.push(text(", "));
        }
        out.push(x);
    }
    cat(out)
}

impl Printer<'_> {
    fn item(&self, id: NodeId) -> Doc {
        let doc = match self.g.get(id) {
            Node::LetItem(b) => cat(vec![self.binding(id, b), text(";")]),
            Node::TypeItem(d) => {
                let mut head = vec![kw("type"), text(" "), hl(Highlight::Type, d.name.clone())];
                if !d.params.is_empty() {
                    head.push(text("<"));
                    head.push(sep(d.params.iter().map(|p| hl(Highlight::Type, p.clone())).collect()));
                    head.push(text(">"));
                }
                head.push(text(" ="));
                let head = cat(head);
                let mut ctors = vec![];
                for c in &d.ctors {
                    let mut ctor = vec![hl(Highlight::Constructor, c.name.clone())];
                    if !c.fields.is_empty() {
                        ctor.push(text("("));
                        ctor.push(sep(c.fields.iter().map(|&f| self.ty(f)).collect()));
                        ctor.push(text(")"));
                    }
                    ctors.push(cat(vec![Doc::Line, text("| "), cat(ctor)]));
                }
                cat(vec![group(cat(vec![head, nest(cat(ctors))])), text(";")])
            }
            Node::ExprItem(e) => {
                let e = *e;
                let doc = self.expr(e, PREC_OPEN);
                if matches!(self.g.get(e), Node::Prose(_)) { doc } else { cat(vec![doc, text(";")]) }
            }
            Node::ImportItem(i) => {
                // Its names are slots: the path (0) and the name it is bound to (1).
                let path = mark(Slot::Name(id, 0), hl(Highlight::String, escape_str(&i.path)));
                let mut parts = vec![];
                if let Some(n) = &i.name {
                    parts.extend([kw("let"), text(" "), mark(Slot::Name(id, 1), binder(n)), text(" = ")]);
                }
                parts.extend([kw("import"), text(" "), path, text(";")]);
                cat(parts)
            }
            Node::DirectiveItem(d) => kw(&format!("#{d}")),
            // Text is not code: written as code, it is a prose literal of its markup.
            Node::TextItem(_) => hl(Highlight::Prose, format!("/*{}*/", escape_prose(&crate::markup::markup_text(self.g, id)))),
            other => panic!("not an item: {other:?}"),
        };
        mark(Slot::Node(id), doc)
    }

    /// A `let` binding of node `owner` (its name is the slot `Name(owner, 0)`).
    fn binding(&self, owner: NodeId, b: &Binding) -> Doc {
        let mut head = vec![kw("let"), text(" ")];
        if b.rec {
            head.extend([kw("rec"), text(" ")]);
        }
        head.push(mark(Slot::Name(owner, 0), binder(&b.name)));
        if let Some(t) = b.ann {
            head.push(text(": "));
            head.push(self.ty(t));
        }
        head.push(text(" = "));
        cat(vec![cat(head), self.expr(b.value, PREC_OPEN)])
    }

    fn exprs(&self, xs: &[NodeId]) -> Vec<Doc> {
        xs.iter().map(|&x| self.expr(x, PREC_OPEN)).collect()
    }

    fn expr(&self, id: NodeId, ctx: u8) -> Doc {
        let n = self.g.get(id);
        let doc = match n {
            Node::Int(i) => hl(Highlight::Constant, i.to_string()),
            Node::Str(s) => hl(Highlight::String, escape_str(s)),
            Node::Bool(b) => hl(Highlight::Constant, if *b { "true" } else { "false" }),
            Node::Unit => text("()"),
            Node::Hole => hl(Highlight::Hole, "?"),
            Node::Prose(t) => hl(Highlight::Prose, format!("/*{}*/", escape_prose(t))),
            Node::Var(v) => hl(var_kind(v), v.clone()),
            Node::Call(f, args) => {
                let f = self.expr(*f, PREC_CALL);
                let args = self.exprs(args);
                cat(vec![f, bracketed("(", args, ")")])
            }
            Node::Fn(params, body) => {
                let mut head = vec![kw("fn"), text("(")];
                for (i, prm) in params.iter().enumerate() {
                    if i > 0 {
                        head.push(text(", "));
                    }
                    head.push(mark(Slot::Name(id, i), binder(&prm.name)));
                    if let Some(t) = prm.ann {
                        head.push(text(": "));
                        head.push(self.ty(t));
                    }
                }
                head.push(text(")"));
                let body = self.expr(*body, PREC_OPEN);
                // A function's body always goes on its own lines.
                cat(vec![cat(head), nest(cat(vec![Doc::HardLine, body])), Doc::HardLine, kw("end")])
            }
            Node::LetIn(b, body) => {
                let b = self.binding(id, b);
                let body = self.expr(*body, PREC_OPEN);
                group(cat(vec![b, text(" "), kw("in"), Doc::Line, body]))
            }
            Node::If(c, t, e) => {
                let c = self.expr(*c, PREC_OPEN);
                let t = self.expr(*t, PREC_OPEN);
                let e = self.expr(*e, PREC_OPEN);
                // Branches always go on their own lines.
                cat(vec![
                    group(cat(vec![kw("if"), text(" "), c, text(" "), kw("then")])),
                    nest(cat(vec![Doc::HardLine, t])),
                    Doc::HardLine,
                    kw("else"),
                    nest(cat(vec![Doc::HardLine, e])),
                ])
            }
            Node::Match(s, arms) => {
                let s = self.expr(*s, PREC_OPEN);
                let mut parts = vec![kw("match"), text(" "), s, text(" "), kw("with")];
                // Arms always go one per line.
                let line = || Doc::HardLine;
                for a in arms {
                    let pat = self.pat(a.pat);
                    let body = self.expr(a.body, PREC_OPEN);
                    parts.push(line());
                    let arrow = hl(Highlight::Operator, "=>");
                    parts.push(group(cat(vec![text("| "), pat, text(" "), arrow, nest(cat(vec![Doc::Line, body]))])));
                }
                parts.push(line());
                parts.push(kw("end"));
                group(cat(parts))
            }
            Node::Binary(op, l, r) => {
                let p = op.precedence();
                let l = self.expr(*l, p);
                let r = self.expr(*r, p + 1);
                group(cat(vec![l, nest(cat(vec![Doc::Line, hl(Highlight::Operator, op.symbol()), text(" "), r]))]))
            }
            Node::Unary(op, e) => cat(vec![hl(Highlight::Operator, op.symbol()), self.expr(*e, PREC_UNARY)]),
            Node::Tuple(xs) => bracketed("(", self.exprs(xs), ")"),
            Node::List(xs) => bracketed("[", self.exprs(xs), "]"),
            Node::Quote(e) | Node::Splice(e) => {
                let word = if matches!(n, Node::Quote(_)) { "quote" } else { "splice" };
                let e = self.expr(*e, PREC_OPEN);
                group(cat(vec![kw(word), text(" {"), nest(cat(vec![Doc::Line, e])), Doc::Line, text("}")]))
            }
            other => panic!("not an expression: {other:?}"),
        };
        let doc = if expr_prec(n) < ctx { cat(vec![text("("), doc, text(")")]) } else { doc };
        mark(Slot::Node(id), doc)
    }

    /// A pattern, on one line.
    fn pat(&self, id: NodeId) -> Doc {
        let pats = |xs: &[NodeId]| sep(xs.iter().map(|&x| self.pat(x)).collect());
        let doc = match self.g.get(id) {
            Node::Hole => hl(Highlight::Hole, "?"),
            Node::PWild => hl(Highlight::Operator, "_"),
            Node::PVar(v) => hl(Highlight::Definition, v.clone()),
            Node::PInt(i) => hl(Highlight::Constant, i.to_string()),
            Node::PStr(s) => hl(Highlight::String, escape_str(s)),
            Node::PBool(b) => hl(Highlight::Constant, if *b { "true" } else { "false" }),
            Node::PUnit => text("()"),
            Node::PTuple(xs) => cat(vec![text("("), pats(xs), text(")")]),
            Node::PList(xs) => cat(vec![text("["), pats(xs), text("]")]),
            Node::PCtor(name, args) if args.is_empty() => hl(Highlight::Constructor, name.clone()),
            Node::PCtor(name, args) => cat(vec![hl(Highlight::Constructor, name.clone()), text("("), pats(args), text(")")]),
            other => panic!("not a pattern: {other:?}"),
        };
        mark(Slot::Node(id), doc)
    }

    /// A type, on one line.
    fn ty(&self, id: NodeId) -> Doc {
        let tys = |xs: &[NodeId]| sep(xs.iter().map(|&x| self.ty(x)).collect());
        let doc = match self.g.get(id) {
            Node::Hole => hl(Highlight::Hole, "?"),
            Node::TCon(name, args) if args.is_empty() => hl(Highlight::Type, name.clone()),
            Node::TCon(name, args) => cat(vec![hl(Highlight::Type, name.clone()), text("<"), tys(args), text(">")]),
            Node::TVar(v) => hl(Highlight::Type, v.clone()),
            Node::TUnit => text("()"),
            Node::TTuple(xs) => cat(vec![text("("), tys(xs), text(")")]),
            Node::TFn(params, ret) => {
                let simple =
                    params.len() == 1 && matches!(self.g.get(params[0]), Node::TCon(..) | Node::TVar(_) | Node::Hole);
                let params = if simple { self.ty(params[0]) } else { cat(vec![text("("), tys(params), text(")")]) };
                cat(vec![params, text(" "), hl(Highlight::Operator, "->"), text(" "), self.ty(*ret)])
            }
            other => panic!("not a type: {other:?}"),
        };
        mark(Slot::Node(id), doc)
    }
}
