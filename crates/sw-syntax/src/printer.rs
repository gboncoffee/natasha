//! Canonical pretty printer: graph → text. Parsing the output yields a graph
//! with the same structure (round trip).
//!
//! The graph keeps no formatting, so the printer decides it: an expression
//! stays on one line when it fits in [`WIDTH`] columns, otherwise its parts
//! (arguments, list elements, function bodies, match arms…) go on their own
//! lines, indented by [`INDENT`] spaces (Wadler's "prettier printer").

use std::fmt::Write;

use sw_graph::{Binding, Graph, Node, NodeId};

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
    out: String,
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
            Doc::Text(s) => {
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
            Doc::Nest(d) | Doc::Group(d) => stack.push((flat, d)),
            Doc::Cat(xs) => stack.extend(xs.iter().rev().map(|x| (flat, x))),
        }
        if room < 0 {
            return false;
        }
    }
}

fn render(doc: &Doc) -> String {
    let mut out = String::new();
    let mut col = 0usize;
    let mut stack: Vec<(usize, bool, &Doc)> = vec![(0, false, doc)];
    while let Some((indent, flat, d)) = stack.pop() {
        match d {
            Doc::Text(s) => {
                out.push_str(s);
                col = match s.rfind('\n') {
                    Some(i) => s[i + 1..].chars().count(),
                    None => col + s.chars().count(),
                };
            }
            Doc::HardLine => {
                out.push('\n');
                out.extend(std::iter::repeat_n(' ', indent));
                col = indent;
            }
            Doc::Line | Doc::SoftLine if !flat => {
                out.push('\n');
                out.extend(std::iter::repeat_n(' ', indent));
                col = indent;
            }
            Doc::Line => {
                out.push(' ');
                col += 1;
            }
            Doc::SoftLine => {}
            Doc::Nest(d) => stack.push((indent + INDENT, flat, d)),
            Doc::Group(d) => {
                let flat = flat || fits(WIDTH as isize - col as isize, d, &stack);
                stack.push((indent, flat, d));
            }
            Doc::Cat(xs) => stack.extend(xs.iter().rev().map(|x| (indent, flat, x))),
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
            c => s.push(c),
        }
    }
    s.push('"');
    s
}

/// Prints a whole document.
pub fn print_document(g: &Graph, doc: NodeId) -> String {
    let mut out = String::new();
    for &item in g.items(doc) {
        out.push_str(&print_item(g, item));
        out.push('\n');
    }
    out
}

/// Prints one item, including its terminating `;` when needed.
pub fn print_item(g: &Graph, id: NodeId) -> String {
    let p = Printer { g, out: String::new() };
    render(&p.item(id))
}

/// Prints any node (item, expression, pattern or type).
pub fn print_node(g: &Graph, id: NodeId) -> String {
    let mut p = Printer { g, out: String::new() };
    match g.get(id) {
        Node::Doc(_) => return print_document(g, id),
        n if n.is_item() => return print_item(g, id),
        Node::PWild
        | Node::PVar(_)
        | Node::PInt(_)
        | Node::PStr(_)
        | Node::PBool(_)
        | Node::PUnit
        | Node::PTuple(_)
        | Node::PList(_)
        | Node::PCtor(..) => p.pat(id),
        Node::TCon(..) | Node::TVar(_) | Node::TFn(..) | Node::TTuple(_) | Node::TUnit => p.ty(id),
        _ => return render(&p.expr(id, PREC_OPEN)),
    }
    p.out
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

impl Printer<'_> {
    fn s(&mut self, s: &str) {
        self.out.push_str(s);
    }

    fn sep<T: Copy>(&mut self, xs: &[T], mut f: impl FnMut(&mut Self, T)) {
        for (i, x) in xs.iter().enumerate() {
            if i > 0 {
                self.s(", ");
            }
            f(self, *x);
        }
    }

    /// A pattern or type, printed on one line.
    fn flat(&mut self, f: impl FnOnce(&mut Self)) -> Doc {
        let saved = std::mem::take(&mut self.out);
        f(self);
        text(std::mem::replace(&mut self.out, saved))
    }

    fn item(mut self, id: NodeId) -> Doc {
        match self.g.get(id) {
            Node::LetItem(b) => cat(vec![self.binding(b), text(";")]),
            Node::TypeItem(d) => {
                let mut head = format!("type {}", d.name);
                if !d.params.is_empty() {
                    write!(head, "<{}>", d.params.join(", ")).unwrap();
                }
                head.push_str(" =");
                let mut ctors = vec![];
                for c in &d.ctors {
                    let ctor = self.flat(|p| {
                        p.s(&c.name);
                        if !c.fields.is_empty() {
                            p.s("(");
                            p.sep(&c.fields, |p, f| p.ty(f));
                            p.s(")");
                        }
                    });
                    ctors.push(cat(vec![Doc::Line, text("| "), ctor]));
                }
                cat(vec![group(cat(vec![text(head), nest(cat(ctors))])), text(";")])
            }
            Node::ExprItem(e) => {
                let e = *e;
                let doc = self.expr(e, PREC_OPEN);
                if matches!(self.g.get(e), Node::Prose(_)) { doc } else { cat(vec![doc, text(";")]) }
            }
            Node::ImportItem(i) => {
                let mut s = format!("import {}", i.path.join("."));
                if let Some(a) = &i.alias {
                    write!(s, " as {a}").unwrap();
                }
                if let Some(names) = &i.names {
                    write!(s, " ({})", names.join(", ")).unwrap();
                }
                s.push(';');
                text(s)
            }
            Node::DirectiveItem(d) => text(format!("#{d}")),
            other => panic!("not an item: {other:?}"),
        }
    }

    fn binding(&mut self, b: &Binding) -> Doc {
        let head = self.flat(|p| {
            p.s("let ");
            if b.rec {
                p.s("rec ");
            }
            p.s(&b.name);
            if let Some(t) = b.ann {
                p.s(": ");
                p.ty(t);
            }
            p.s(" = ");
        });
        cat(vec![head, self.expr(b.value, PREC_OPEN)])
    }

    fn exprs(&mut self, xs: &[NodeId]) -> Vec<Doc> {
        xs.iter().map(|&x| self.expr(x, PREC_OPEN)).collect()
    }

    fn expr(&mut self, id: NodeId, ctx: u8) -> Doc {
        let n = self.g.get(id);
        let doc = match n {
            Node::Int(i) => text(i.to_string()),
            Node::Str(s) => text(escape_str(s)),
            Node::Bool(b) => text(if *b { "true" } else { "false" }),
            Node::Unit => text("()"),
            Node::Prose(t) => text(format!("/*{}*/", escape_prose(t))),
            Node::Var(v) => text(v.clone()),
            Node::Call(f, args) => {
                let f = self.expr(*f, PREC_CALL);
                let args = self.exprs(args);
                cat(vec![f, bracketed("(", args, ")")])
            }
            Node::Fn(params, body) => {
                let head = self.flat(|p| {
                    p.s("fn(");
                    for (i, prm) in params.iter().enumerate() {
                        if i > 0 {
                            p.s(", ");
                        }
                        p.s(&prm.name);
                        if let Some(t) = prm.ann {
                            p.s(": ");
                            p.ty(t);
                        }
                    }
                    p.s(")");
                });
                let body = self.expr(*body, PREC_OPEN);
                group(cat(vec![head, nest(cat(vec![Doc::Line, body])), Doc::Line, text("end")]))
            }
            Node::LetIn(b, body) => {
                let b = self.binding(b);
                let body = self.expr(*body, PREC_OPEN);
                group(cat(vec![b, text(" in"), Doc::Line, body]))
            }
            Node::If(c, t, e) => {
                let c = self.expr(*c, PREC_OPEN);
                let t = self.expr(*t, PREC_OPEN);
                let e = self.expr(*e, PREC_OPEN);
                group(cat(vec![
                    text("if "),
                    c,
                    text(" then"),
                    nest(cat(vec![Doc::Line, t])),
                    Doc::Line,
                    text("else"),
                    nest(cat(vec![Doc::Line, e])),
                ]))
            }
            Node::Match(s, arms) => {
                let s = self.expr(*s, PREC_OPEN);
                let mut parts = vec![text("match "), s, text(" with")];
                // Several arms always go one per line.
                let line = || if arms.len() > 1 { Doc::HardLine } else { Doc::Line };
                for a in arms {
                    let pat = self.flat(|p| p.pat(a.pat));
                    let body = self.expr(a.body, PREC_OPEN);
                    parts.push(line());
                    parts.push(group(cat(vec![text("| "), pat, text(" =>"), nest(cat(vec![Doc::Line, body]))])));
                }
                parts.push(line());
                parts.push(text("end"));
                group(cat(parts))
            }
            Node::Binary(op, l, r) => {
                let p = op.precedence();
                let l = self.expr(*l, p);
                let r = self.expr(*r, p + 1);
                group(cat(vec![l, nest(cat(vec![Doc::Line, text(format!("{} ", op.symbol())), r]))]))
            }
            Node::Unary(op, e) => cat(vec![text(op.symbol()), self.expr(*e, PREC_UNARY)]),
            Node::Tuple(xs) => {
                let xs = self.exprs(xs);
                bracketed("(", xs, ")")
            }
            Node::List(xs) => {
                let xs = self.exprs(xs);
                bracketed("[", xs, "]")
            }
            Node::Quote(e) | Node::Splice(e) => {
                let kw = if matches!(n, Node::Quote(_)) { "quote {" } else { "splice {" };
                let e = self.expr(*e, PREC_OPEN);
                group(cat(vec![text(kw), nest(cat(vec![Doc::Line, e])), Doc::Line, text("}")]))
            }
            other => panic!("not an expression: {other:?}"),
        };
        if expr_prec(n) < ctx { cat(vec![text("("), doc, text(")")]) } else { doc }
    }

    fn pat(&mut self, id: NodeId) {
        match self.g.get(id) {
            Node::PWild => self.s("_"),
            Node::PVar(v) => self.s(v),
            Node::PInt(i) => write!(self.out, "{i}").unwrap(),
            Node::PStr(s) => self.s(&escape_str(s)),
            Node::PBool(b) => self.s(if *b { "true" } else { "false" }),
            Node::PUnit => self.s("()"),
            Node::PTuple(xs) => {
                self.s("(");
                self.sep(xs, |p, x| p.pat(x));
                self.s(")");
            }
            Node::PList(xs) => {
                self.s("[");
                self.sep(xs, |p, x| p.pat(x));
                self.s("]");
            }
            Node::PCtor(name, args) => {
                self.s(name);
                if !args.is_empty() {
                    self.s("(");
                    self.sep(args, |p, x| p.pat(x));
                    self.s(")");
                }
            }
            other => panic!("not a pattern: {other:?}"),
        }
    }

    fn ty(&mut self, id: NodeId) {
        match self.g.get(id) {
            Node::TCon(name, args) => {
                self.s(name);
                if !args.is_empty() {
                    self.s("<");
                    self.sep(args, |p, x| p.ty(x));
                    self.s(">");
                }
            }
            Node::TVar(v) => self.s(v),
            Node::TUnit => self.s("()"),
            Node::TTuple(xs) => {
                self.s("(");
                self.sep(xs, |p, x| p.ty(x));
                self.s(")");
            }
            Node::TFn(params, ret) => {
                let simple =
                    params.len() == 1 && matches!(self.g.get(params[0]), Node::TCon(..) | Node::TVar(_));
                if simple {
                    self.ty(params[0]);
                } else {
                    self.s("(");
                    self.sep(params, |p, x| p.ty(x));
                    self.s(")");
                }
                self.s(" -> ");
                self.ty(*ret);
            }
            other => panic!("not a type: {other:?}"),
        }
    }
}
