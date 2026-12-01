//! Canonical pretty printer: graph → text. Parsing the output yields a graph
//! with the same structure (round trip).

use std::fmt::Write;

use sw_graph::{Binding, Graph, Node, NodeId};

const PREC_OPEN: u8 = 0;
const PREC_UNARY: u8 = 6;
const PREC_CALL: u8 = 7;
const PREC_ATOM: u8 = 8;

pub struct Printer<'g> {
    g: &'g Graph,
    out: String,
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
    let mut p = Printer { g, out: String::new() };
    p.item(id);
    p.out
}

/// Prints any node (item, expression, pattern or type).
pub fn print_node(g: &Graph, id: NodeId) -> String {
    let mut p = Printer { g, out: String::new() };
    match g.get(id) {
        Node::Doc(_) => return print_document(g, id),
        n if n.is_item() => p.item(id),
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
        _ => p.expr(id, PREC_OPEN),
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

    fn item(&mut self, id: NodeId) {
        match self.g.get(id) {
            Node::LetItem(b) => {
                self.binding(b);
                self.s(";");
            }
            Node::TypeItem(d) => {
                write!(self.out, "type {}", d.name).unwrap();
                if !d.params.is_empty() {
                    write!(self.out, "<{}>", d.params.join(", ")).unwrap();
                }
                self.s(" =");
                for c in &d.ctors {
                    write!(self.out, " | {}", c.name).unwrap();
                    if !c.fields.is_empty() {
                        self.s("(");
                        self.sep(&c.fields, |p, f| p.ty(f));
                        self.s(")");
                    }
                }
                self.s(";");
            }
            Node::ExprItem(e) => {
                let e = *e;
                self.expr(e, PREC_OPEN);
                if !matches!(self.g.get(e), Node::Prose(_)) {
                    self.s(";");
                }
            }
            other => panic!("not an item: {other:?}"),
        }
    }

    fn binding(&mut self, b: &Binding) {
        self.s("let ");
        if b.rec {
            self.s("rec ");
        }
        self.s(&b.name);
        if let Some(t) = b.ann {
            self.s(": ");
            self.ty(t);
        }
        self.s(" = ");
        self.expr(b.value, PREC_OPEN);
    }

    fn expr(&mut self, id: NodeId, ctx: u8) {
        let n = self.g.get(id);
        let parens = expr_prec(n) < ctx;
        if parens {
            self.s("(");
        }
        match n {
            Node::Int(i) => write!(self.out, "{i}").unwrap(),
            Node::Str(s) => self.s(&escape_str(s)),
            Node::Bool(b) => self.s(if *b { "true" } else { "false" }),
            Node::Unit => self.s("()"),
            Node::Prose(t) => {
                self.s("/*");
                self.s(&escape_prose(t));
                self.s("*/");
            }
            Node::Var(v) => self.s(v),
            Node::Call(f, args) => {
                self.expr(*f, PREC_CALL);
                self.s("(");
                self.sep(args, |p, a| p.expr(a, PREC_OPEN));
                self.s(")");
            }
            Node::Fn(params, body) => {
                self.s("fn(");
                for (i, prm) in params.iter().enumerate() {
                    if i > 0 {
                        self.s(", ");
                    }
                    self.s(&prm.name);
                    if let Some(t) = prm.ann {
                        self.s(": ");
                        self.ty(t);
                    }
                }
                self.s(") ");
                self.expr(*body, PREC_OPEN);
                self.s(" end");
            }
            Node::LetIn(b, body) => {
                self.binding(b);
                self.s(" in ");
                self.expr(*body, PREC_OPEN);
            }
            Node::If(c, t, e) => {
                self.s("if ");
                self.expr(*c, PREC_OPEN);
                self.s(" then ");
                self.expr(*t, PREC_OPEN);
                self.s(" else ");
                self.expr(*e, PREC_OPEN);
            }
            Node::Match(s, arms) => {
                self.s("match ");
                self.expr(*s, PREC_OPEN);
                self.s(" with");
                for a in arms {
                    self.s(" | ");
                    self.pat(a.pat);
                    self.s(" => ");
                    self.expr(a.body, PREC_OPEN);
                }
                self.s(" end");
            }
            Node::Binary(op, l, r) => {
                let p = op.precedence();
                self.expr(*l, p);
                write!(self.out, " {} ", op.symbol()).unwrap();
                self.expr(*r, p + 1);
            }
            Node::Unary(op, e) => {
                self.s(op.symbol());
                self.expr(*e, PREC_UNARY);
            }
            Node::Tuple(xs) => {
                self.s("(");
                self.sep(xs, |p, x| p.expr(x, PREC_OPEN));
                self.s(")");
            }
            Node::List(xs) => {
                self.s("[");
                self.sep(xs, |p, x| p.expr(x, PREC_OPEN));
                self.s("]");
            }
            Node::Quote(e) => {
                self.s("quote { ");
                self.expr(*e, PREC_OPEN);
                self.s(" }");
            }
            Node::Splice(e) => {
                self.s("splice { ");
                self.expr(*e, PREC_OPEN);
                self.s(" }");
            }
            other => panic!("not an expression: {other:?}"),
        }
        if parens {
            self.s(")");
        }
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
