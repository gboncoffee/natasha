//! Resolved intermediate representation.
//!
//! The resolver turns the graph of one cell into an [`Expr`] tree where every
//! name is resolved: locals become [`Var`]s with unique ids, top-level names
//! become [`Expr::Global`] references to other cells. The same tree type is used
//! for *code values* (`Code<T>`): quoting produces an `Expr`, splicing inserts it.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use sw_graph::{BinOp, NodeId, UnOp};

use crate::builtins::Builtin;
use crate::value::Value;

/// Cells are identified by the [`NodeId`] of their top-level item.
pub type CellId = NodeId;

/// Graph node an IR node came from; `None` for generated code.
pub type Span = Option<NodeId>;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct VarId(pub u32);

/// Ids at or above this are generated at run time by quotation (hygiene).
pub const FRESH_BASE: u32 = 1 << 30;
static NEXT_FRESH: AtomicU32 = AtomicU32::new(FRESH_BASE);

pub fn fresh_var_id() -> VarId {
    VarId(NEXT_FRESH.fetch_add(1, Ordering::Relaxed))
}

/// A local variable. `stage` is the quotation level where it is bound:
/// 0 for ordinary code, 1 inside one `quote`, -1 inside a top-level `splice`.
#[derive(Clone, Debug)]
pub struct Var {
    pub id: VarId,
    pub name: Rc<str>,
    pub stage: i32,
}

impl PartialEq for Var {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Var {
    pub fn freshen(&self) -> Var {
        Var { id: fresh_var_id(), name: self.name.clone(), stage: self.stage }
    }
}

/// Type constructors.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum TyCon {
    Int,
    Bool,
    Text,
    Unit,
    Inline,
    Block,
    Item,
    Action,
    List,
    Code,
    /// Input events delivered to `on_event` handlers.
    Event,
    /// Cursor motions.
    Motion,
    /// Opaque positions in the document.
    Position,
    /// `None | Some(a)`.
    Option,
    /// `Ok(a) | Err(e)`.
    Result,
    /// A typographic attribute of rich text, as data.
    Attr,
    /// Rich text as data: `Plain(Text) | Styled(Attr, List<Rich>)`.
    Rich,
    /// Rendered document content, as data (what render backends get).
    Content,
    /// A document loaded with `load` (calling it visits it).
    Doc,
    /// User declared algebraic data type: the declaring cell and its name.
    User(CellId, Rc<str>),
}

impl TyCon {
    pub fn builtin(name: &str) -> Option<(TyCon, usize)> {
        Some(match name {
            "Int" => (TyCon::Int, 0),
            "Bool" => (TyCon::Bool, 0),
            "Text" => (TyCon::Text, 0),
            "Unit" => (TyCon::Unit, 0),
            "Inline" => (TyCon::Inline, 0),
            "Block" => (TyCon::Block, 0),
            "Item" => (TyCon::Item, 0),
            "Action" => (TyCon::Action, 0),
            "List" => (TyCon::List, 1),
            "Code" => (TyCon::Code, 1),
            "Event" => (TyCon::Event, 0),
            "Motion" => (TyCon::Motion, 0),
            "Position" => (TyCon::Position, 0),
            "Option" => (TyCon::Option, 1),
            "Result" => (TyCon::Result, 2),
            "Attr" => (TyCon::Attr, 0),
            "Rich" => (TyCon::Rich, 0),
            "Content" => (TyCon::Content, 0),
            "Doc" => (TyCon::Doc, 0),
            _ => return None,
        })
    }

    pub fn name(&self) -> &str {
        match self {
            TyCon::Int => "Int",
            TyCon::Bool => "Bool",
            TyCon::Text => "Text",
            TyCon::Unit => "Unit",
            TyCon::Inline => "Inline",
            TyCon::Block => "Block",
            TyCon::Item => "Item",
            TyCon::Action => "Action",
            TyCon::List => "List",
            TyCon::Code => "Code",
            TyCon::Event => "Event",
            TyCon::Motion => "Motion",
            TyCon::Position => "Position",
            TyCon::Option => "Option",
            TyCon::Result => "Result",
            TyCon::Attr => "Attr",
            TyCon::Rich => "Rich",
            TyCon::Content => "Content",
            TyCon::Doc => "Doc",
            TyCon::User(_, n) => n,
        }
    }
}

/// Constructors of `Attr`, in tag order, and whether they have a field.
pub const ATTRS: [(&str, bool); 8] = [
    ("Font", true),
    ("Size", true),
    ("Italic", false),
    ("Bold", false),
    ("Underline", false),
    ("Strike", false),
    ("Color", true),
    ("Background", true),
];

/// A reference to a data constructor.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct CtorRef {
    pub ty: TyCon,
    pub tag: u32,
    pub name: Rc<str>,
    pub arity: usize,
}

impl CtorRef {
    pub fn nil() -> CtorRef {
        CtorRef { ty: TyCon::List, tag: 0, name: "Nil".into(), arity: 0 }
    }

    pub fn cons() -> CtorRef {
        CtorRef { ty: TyCon::List, tag: 1, name: "Cons".into(), arity: 2 }
    }

    /// Constructors of the data types provided by the language.
    pub fn builtin(name: &str) -> Option<CtorRef> {
        let make = |ty: TyCon, tag: usize, arity: usize| Some(CtorRef { ty, tag: tag as u32, name: name.into(), arity });
        match name {
            "Nil" => Some(CtorRef::nil()),
            "Cons" => Some(CtorRef::cons()),
            "Key" => make(TyCon::Event, 0, 1),
            "Click" => make(TyCon::Event, 1, 3),
            "ClickOutside" => make(TyCon::Event, 2, 2),
            "Drag" => make(TyCon::Event, 3, 3),
            "None" => make(TyCon::Option, 0, 0),
            "Some" => make(TyCon::Option, 1, 1),
            "Ok" => make(TyCon::Result, 0, 1),
            "Err" => make(TyCon::Result, 1, 1),
            "Plain" => make(TyCon::Rich, 0, 1),
            "Styled" => make(TyCon::Rich, 1, 2),
            "Paragraph" => make(TyCon::Content, 0, 1),
            "Output" => make(TyCon::Content, 1, 2),
            "Error" => make(TyCon::Content, 2, 1),
            "Heading" => make(TyCon::Content, 3, 2),
            "Item" => make(TyCon::Content, 4, 3),
            _ if ATTRS.iter().any(|(n, _)| *n == name) => {
                let tag = ATTRS.iter().position(|(n, _)| *n == name)?;
                make(TyCon::Attr, tag, usize::from(ATTRS[tag].1))
            }
            _ => {
                let tag = crate::value::Motion::NAMES.iter().position(|n| *n == name)?;
                make(TyCon::Motion, tag, usize::from(name == "To"))
            }
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Lit {
    Int(i64),
    Str(Rc<str>),
    Bool(bool),
    Unit,
    Prose(Rc<str>),
}

#[derive(Clone, Debug)]
pub struct LetExpr {
    pub var: Var,
    pub rec: bool,
    pub ann: Option<TyAnn>,
    pub value: Expr,
    pub body: Expr,
}

/// The type a use of a loaded document's definition (`d.foo`) needs, set
/// by the type checker and checked against the definition when it runs.
pub type FieldTy = Rc<RefCell<Option<crate::types::Ty>>>;

#[derive(Clone, Debug)]
pub enum Expr {
    Lit(Lit, Span),
    Local(Var, Span),
    Global(CellId, Rc<str>, Span),
    /// A definition of a loaded document (`d.foo`, `d` of type `Doc`).
    Field(Box<Expr>, Rc<str>, FieldTy, Span),
    Builtin(Builtin, Span),
    Ctor(CtorRef, Span),
    Call(Box<Expr>, Vec<Expr>, Span),
    Fn(Vec<(Var, Option<TyAnn>)>, Box<Expr>, Span),
    Let(Box<LetExpr>, Span),
    If(Box<Expr>, Box<Expr>, Box<Expr>, Span),
    Match(Box<Expr>, Vec<(Pat, Expr)>, Span),
    Binary(BinOp, Box<Expr>, Box<Expr>, Span),
    Unary(UnOp, Box<Expr>, Span),
    Tuple(Vec<Expr>, Span),
    List(Vec<Expr>, Span),
    Quote(Box<Expr>, Span),
    Splice(Box<Expr>, Span),
    /// A run-time value embedded in generated code (cross-stage persistence).
    Lifted(Value),
    /// Placeholder inside a compiled quotation template.
    Hole(u32),
}

impl Expr {
    pub fn span(&self) -> Span {
        match self {
            Expr::Lit(_, s)
            | Expr::Local(_, s)
            | Expr::Global(_, _, s)
            | Expr::Field(_, _, _, s)
            | Expr::Builtin(_, s)
            | Expr::Ctor(_, s)
            | Expr::Call(_, _, s)
            | Expr::Fn(_, _, s)
            | Expr::Let(_, s)
            | Expr::If(_, _, _, s)
            | Expr::Match(_, _, s)
            | Expr::Binary(_, _, _, s)
            | Expr::Unary(_, _, s)
            | Expr::Tuple(_, s)
            | Expr::List(_, s)
            | Expr::Quote(_, s)
            | Expr::Splice(_, s) => *s,
            Expr::Lifted(_) | Expr::Hole(_) => None,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Pat {
    Wild,
    Var(Var),
    Lit(Lit),
    Tuple(Vec<Pat>),
    Ctor(CtorRef, Vec<Pat>),
}

impl Pat {
    pub fn vars(&self, out: &mut Vec<Var>) {
        match self {
            Pat::Var(v) => out.push(v.clone()),
            Pat::Tuple(ps) | Pat::Ctor(_, ps) => ps.iter().for_each(|p| p.vars(out)),
            Pat::Wild | Pat::Lit(_) => {}
        }
    }
}

/// A resolved type annotation.
#[derive(Clone, Debug, PartialEq)]
pub enum TyAnn {
    Con(TyCon, Vec<TyAnn>),
    Var(Rc<str>),
    Fn(Vec<TyAnn>, Box<TyAnn>),
    Tuple(Vec<TyAnn>),
    Unit,
}

/// The resolved content of a cell.
#[derive(Clone, Debug)]
pub enum CellIr {
    Def { name: Rc<str>, rec: bool, ann: Option<TyAnn>, value: Expr },
    TypeDef { name: Rc<str>, params: Vec<Rc<str>>, ctors: Vec<(Rc<str>, Vec<TyAnn>)> },
    Expr(Expr),
}

// ------------------------------------------------------------------ printing

fn var_name(v: &Var) -> String {
    if v.id.0 >= FRESH_BASE { format!("{}_{}", v.name, v.id.0 - FRESH_BASE) } else { v.name.to_string() }
}

fn lit(f: &mut fmt::Formatter<'_>, l: &Lit) -> fmt::Result {
    match l {
        Lit::Int(i) => write!(f, "{i}"),
        Lit::Str(s) => write!(f, "{}", sw_syntax::escape_str(s)),
        Lit::Bool(b) => write!(f, "{b}"),
        Lit::Unit => write!(f, "()"),
        Lit::Prose(p) => write!(f, "/*{}*/", sw_syntax::escape_prose(p)),
    }
}

fn comma<T>(f: &mut fmt::Formatter<'_>, xs: &[T], mut g: impl FnMut(&mut fmt::Formatter<'_>, &T) -> fmt::Result) -> fmt::Result {
    for (i, x) in xs.iter().enumerate() {
        if i > 0 {
            write!(f, ", ")?;
        }
        g(f, x)?;
    }
    Ok(())
}

/// Surface-like rendering of code, used to show macro expansions.
/// Binary operations are fully parenthesized.
impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Expr::Lit(l, _) => lit(f, l),
            Expr::Local(v, _) => write!(f, "{}", var_name(v)),
            Expr::Global(_, n, _) => write!(f, "{n}"),
            Expr::Field(d, n, _, _) => write!(f, "{d}.{n}"),
            Expr::Builtin(b, _) => write!(f, "{}", b.name()),
            Expr::Ctor(c, _) => write!(f, "{}", c.name),
            Expr::Call(g, args, _) => {
                write!(f, "{g}(")?;
                comma(f, args, |f, a| write!(f, "{a}"))?;
                write!(f, ")")
            }
            Expr::Fn(params, body, _) => {
                write!(f, "fn(")?;
                comma(f, params, |f, (v, _)| write!(f, "{}", var_name(v)))?;
                write!(f, ") {body} end")
            }
            Expr::Let(l, _) => {
                write!(f, "(let {}{} = {} in {})", if l.rec { "rec " } else { "" }, var_name(&l.var), l.value, l.body)
            }
            Expr::If(c, t, e, _) => write!(f, "(if {c} then {t} else {e})"),
            Expr::Match(s, arms, _) => {
                write!(f, "match {s} with")?;
                for (p, e) in arms {
                    write!(f, " | {p} => {e}")?;
                }
                write!(f, " end")
            }
            Expr::Binary(op, l, r, _) => write!(f, "({l} {} {r})", op.symbol()),
            Expr::Unary(op, e, _) => write!(f, "{}{e}", op.symbol()),
            Expr::Tuple(xs, _) => {
                write!(f, "(")?;
                comma(f, xs, |f, x| write!(f, "{x}"))?;
                write!(f, ")")
            }
            Expr::List(xs, _) => {
                write!(f, "[")?;
                comma(f, xs, |f, x| write!(f, "{x}"))?;
                write!(f, "]")
            }
            Expr::Quote(e, _) => write!(f, "quote {{ {e} }}"),
            Expr::Splice(e, _) => write!(f, "splice {{ {e} }}"),
            Expr::Lifted(v) => write!(f, "%{v}"),
            Expr::Hole(i) => write!(f, "?hole{i}"),
        }
    }
}

impl fmt::Display for Pat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Pat::Wild => write!(f, "_"),
            Pat::Var(v) => write!(f, "{}", var_name(v)),
            Pat::Lit(l) => lit(f, l),
            Pat::Tuple(ps) => {
                write!(f, "(")?;
                comma(f, ps, |f, p| write!(f, "{p}"))?;
                write!(f, ")")
            }
            Pat::Ctor(c, ps) => {
                write!(f, "{}", c.name)?;
                if !ps.is_empty() {
                    write!(f, "(")?;
                    comma(f, ps, |f, p| write!(f, "{p}"))?;
                    write!(f, ")")?;
                }
                Ok(())
            }
        }
    }
}
