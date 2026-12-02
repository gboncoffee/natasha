//! Run-time values.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use rustc_hash::FxHasher;

use sw_graph::NodeId;

use crate::builtins::Builtin;
use crate::eval::Closure;
use crate::ir::{CtorRef, Expr, TyCon, Var};

/// Where a piece of rich text comes from: a prose node and the byte offset
/// of the text inside it. Text with an origin is editable in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Origin {
    pub node: NodeId,
    pub start: usize,
}

/// Rich text.
#[derive(Clone, Debug, PartialEq, Hash)]
pub enum Inline {
    Text(Rc<str>, Option<Origin>),
    /// Paragraph break (a blank line inside prose).
    Break,
    Italic(Vec<Inline>),
    Bold(Vec<Inline>),
    Code(Rc<str>),
    Seq(Vec<Inline>),
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub enum Block {
    Heading(u8, Inline),
    Paragraph(Inline),
}

/// A place in the document where a cursor can be (the `Position` type of
/// the language: opaque, made by the host, for instance in click events).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pos {
    /// Inside the text of a prose node, at a byte offset.
    Prose { node: NodeId, offset: usize },
    /// On a cell as a whole (code, computed content).
    Cell(NodeId),
    /// Inside the open source buffer, at a byte offset.
    Source(usize),
}

/// Where a cursor goes (the `Motion` type of the language).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    LineStart,
    LineEnd,
    DocStart,
    DocEnd,
    To(Pos),
}

impl Motion {
    /// Constructor names of the language's `Motion`, in tag order.
    pub const NAMES: [&'static str; 9] = ["Left", "Right", "Up", "Down", "LineStart", "LineEnd", "DocStart", "DocEnd", "To"];

    pub fn from_value(v: &Value) -> Option<Motion> {
        let Value::Data(d) = v else { return None };
        if d.ctor.ty != TyCon::Motion {
            return None;
        }
        Some(match (&*d.ctor.name, d.fields.as_slice()) {
            ("Left", []) => Motion::Left,
            ("Right", []) => Motion::Right,
            ("Up", []) => Motion::Up,
            ("Down", []) => Motion::Down,
            ("LineStart", []) => Motion::LineStart,
            ("LineEnd", []) => Motion::LineEnd,
            ("DocStart", []) => Motion::DocStart,
            ("DocEnd", []) => Motion::DocEnd,
            ("To", [Value::Pos(p)]) => Motion::To(*p),
            _ => return None,
        })
    }
}

impl fmt::Display for Motion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Motion::To(_) => write!(f, "To(<position>)"),
            m => write!(f, "{m:?}"),
        }
    }
}

/// Something the host should do. Evaluation is pure: actions are data.
#[derive(Clone, Debug, PartialEq, Hash)]
pub enum Action {
    /// Run a shell command.
    Command(Rc<str>),
    /// Insert text at every cursor (replacing selected text).
    Insert(Rc<str>),
    Seq(Vec<Action>),
    DeleteBackward,
    DeleteForward,
    /// Move every cursor, dropping selections.
    Move(Motion),
    /// Move the head of every selection, keeping its anchor.
    Extend(Motion),
    /// Add a cursor where the motion takes the main cursor; it becomes the main one.
    AddCursor(Motion),
    /// Keep only the main cursor.
    SingleCursor,
    /// An event handler declines the event: the next handler, then the key
    /// bindings, get it.
    Pass,
    Undo,
    Redo,
    Save,
    Quit,
    /// Show or hide the source of the cell at the cursor.
    ToggleSource,
    /// Insert an empty code cell after the cursor and show its source.
    NewCodeCell,
}

/// Interface bindings declared by a document.
#[derive(Clone, Debug, PartialEq, Hash)]
pub enum Item {
    Key(Rc<str>, Action),
    Button(Rc<str>, Action),
    Handler(Rc<Handler>),
}

/// An event handler (`on_event`): its initial state and a function from the
/// state and an `Event` to the new state and an `Action`. The host keeps the
/// state in memory between events.
#[derive(Debug)]
pub struct Handler {
    pub init: Value,
    pub handle: Value,
}

/// Handlers are compared by identity: a re-evaluated handler is a new one.
impl PartialEq for Handler {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Hash for Handler {
    fn hash<H: Hasher>(&self, h: &mut H) {
        (self as *const Handler).hash(h)
    }
}

#[derive(Clone, Debug)]
pub struct Data {
    pub ctor: CtorRef,
    pub fields: Vec<Value>,
}

#[derive(Clone)]
pub enum Value {
    Int(i64),
    Bool(bool),
    Unit,
    Text(Rc<str>),
    Inline(Rc<Inline>),
    Block(Rc<Block>),
    Item(Rc<Item>),
    Action(Rc<Action>),
    Tuple(Rc<[Value]>),
    Data(Rc<Data>),
    Closure(Rc<Closure>),
    Builtin(Builtin),
    /// A constructor used as a function value.
    Ctor(CtorRef),
    /// A piece of code (`Code<T>`).
    Code(Rc<Expr>),
    /// A code-level variable name, used while building quotations.
    Name(Var),
    /// A position in the document (`Position`).
    Pos(Pos),
}

impl Value {
    pub fn text(s: &str) -> Value {
        Value::Text(s.into())
    }

    pub fn list(items: Vec<Value>) -> Value {
        let mut acc = Value::Data(Rc::new(Data { ctor: CtorRef::nil(), fields: vec![] }));
        for v in items.into_iter().rev() {
            acc = Value::Data(Rc::new(Data { ctor: CtorRef::cons(), fields: vec![v, acc] }));
        }
        acc
    }

    /// If this is a `List`, its elements.
    pub fn as_list(&self) -> Option<Vec<Value>> {
        let mut out = vec![];
        let mut cur = self;
        loop {
            let Value::Data(d) = cur else { return None };
            if d.ctor.ty != TyCon::List {
                return None;
            }
            if d.ctor.tag == 0 {
                return Some(out);
            }
            out.push(d.fields[0].clone());
            cur = &d.fields[1];
        }
    }

    /// Structural equality. Functions and code cannot be compared.
    pub fn equals(&self, other: &Value) -> Result<bool, String> {
        Ok(match (self, other) {
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Unit, Value::Unit) => true,
            (Value::Text(a), Value::Text(b)) => a == b,
            (Value::Inline(a), Value::Inline(b)) => a == b,
            (Value::Block(a), Value::Block(b)) => a == b,
            (Value::Item(a), Value::Item(b)) => a == b,
            (Value::Action(a), Value::Action(b)) => a == b,
            (Value::Pos(a), Value::Pos(b)) => a == b,
            (Value::Tuple(a), Value::Tuple(b)) => {
                for (x, y) in a.iter().zip(b.iter()) {
                    if !x.equals(y)? {
                        return Ok(false);
                    }
                }
                true
            }
            (Value::Data(a), Value::Data(b)) => {
                if a.ctor != b.ctor {
                    return Ok(false);
                }
                for (x, y) in a.fields.iter().zip(b.fields.iter()) {
                    if !x.equals(y)? {
                        return Ok(false);
                    }
                }
                true
            }
            _ => return Err("cannot compare functions or code for equality".into()),
        })
    }

    /// Structural fingerprint, or `None` when the value contains functions or
    /// code (whose behaviour cannot be fingerprinted structurally).
    pub fn fingerprint(&self) -> Option<u64> {
        let mut h = FxHasher::default();
        self.hash_into(&mut h).then(|| h.finish())
    }

    fn hash_into(&self, h: &mut FxHasher) -> bool {
        std::mem::discriminant(self).hash(h);
        match self {
            Value::Int(i) => i.hash(h),
            Value::Bool(b) => b.hash(h),
            Value::Unit => {}
            Value::Text(t) => t.hash(h),
            Value::Inline(i) => i.hash(h),
            Value::Block(b) => b.hash(h),
            Value::Item(i) => i.hash(h),
            Value::Action(a) => a.hash(h),
            Value::Pos(p) => p.hash(h),
            Value::Tuple(xs) => {
                for x in xs.iter() {
                    if !x.hash_into(h) {
                        return false;
                    }
                }
            }
            Value::Data(d) => {
                d.ctor.hash(h);
                for x in &d.fields {
                    if !x.hash_into(h) {
                        return false;
                    }
                }
            }
            Value::Builtin(b) => b.hash(h),
            Value::Ctor(c) => c.hash(h),
            Value::Closure(_) | Value::Code(_) | Value::Name(_) => return false,
        }
        true
    }
}

impl fmt::Display for Inline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let seq = |f: &mut fmt::Formatter<'_>, xs: &[Inline]| xs.iter().try_for_each(|x| write!(f, "{x}"));
        match self {
            Inline::Text(t, _) => write!(f, "{t}"),
            Inline::Break => write!(f, "\n\n"),
            Inline::Italic(xs) => {
                write!(f, "*")?;
                seq(f, xs)?;
                write!(f, "*")
            }
            Inline::Bold(xs) => {
                write!(f, "**")?;
                seq(f, xs)?;
                write!(f, "**")
            }
            Inline::Code(c) => write!(f, "`{c}`"),
            Inline::Seq(xs) => seq(f, xs),
        }
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Action::Command(c) => return write!(f, "command({})", sw_syntax::escape_str(c)),
            Action::Insert(t) => return write!(f, "insert({})", sw_syntax::escape_str(t)),
            Action::Seq(xs) => {
                write!(f, "seq([")?;
                for (i, x) in xs.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{x}")?;
                }
                return write!(f, "])");
            }
            Action::DeleteBackward => "delete_backward",
            Action::DeleteForward => "delete_forward",
            Action::Move(m) => return write!(f, "move({m})"),
            Action::Extend(m) => return write!(f, "extend({m})"),
            Action::AddCursor(m) => return write!(f, "add_cursor({m})"),
            Action::SingleCursor => "single_cursor",
            Action::Pass => "pass",
            Action::Undo => "undo",
            Action::Redo => "redo",
            Action::Save => "save",
            Action::Quit => "quit",
            Action::ToggleSource => "toggle_source",
            Action::NewCodeCell => "new_code_cell",
        };
        write!(f, "{name}()")
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(items) = self.as_list() {
            write!(f, "[")?;
            for (i, x) in items.iter().enumerate() {
                if i > 0 {
                    write!(f, ", ")?;
                }
                write!(f, "{x}")?;
            }
            return write!(f, "]");
        }
        match self {
            Value::Int(i) => write!(f, "{i}"),
            Value::Bool(b) => write!(f, "{b}"),
            Value::Unit => write!(f, "()"),
            Value::Text(t) => write!(f, "{}", sw_syntax::escape_str(t)),
            Value::Inline(i) => write!(f, "/*{}*/", sw_syntax::escape_prose(&i.to_string())),
            Value::Block(b) => match &**b {
                Block::Heading(l, i) => write!(f, "title({l}, /*{}*/)", sw_syntax::escape_prose(&i.to_string())),
                Block::Paragraph(i) => write!(f, "paragraph(/*{}*/)", sw_syntax::escape_prose(&i.to_string())),
            },
            Value::Item(i) => match &**i {
                Item::Key(k, a) => write!(f, "key({}, {a})", sw_syntax::escape_str(k)),
                Item::Button(l, a) => write!(f, "button({}, {a})", sw_syntax::escape_str(l)),
                Item::Handler(h) => write!(f, "on_event({}, {})", h.init, h.handle),
            },
            Value::Action(a) => write!(f, "{a}"),
            Value::Tuple(xs) => {
                write!(f, "(")?;
                for (i, x) in xs.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{x}")?;
                }
                write!(f, ")")
            }
            Value::Data(d) => {
                write!(f, "{}", d.ctor.name)?;
                if !d.fields.is_empty() {
                    write!(f, "(")?;
                    for (i, x) in d.fields.iter().enumerate() {
                        if i > 0 {
                            write!(f, ", ")?;
                        }
                        write!(f, "{x}")?;
                    }
                    write!(f, ")")?;
                }
                Ok(())
            }
            Value::Closure(c) => write!(f, "<fn {}>", c.code.name),
            Value::Builtin(b) => write!(f, "<builtin {}>", b.name()),
            Value::Ctor(c) => write!(f, "<constructor {}>", c.name),
            Value::Code(e) => write!(f, "quote {{ {e} }}"),
            Value::Name(v) => write!(f, "<name {}>", v.name),
            Value::Pos(_) => write!(f, "<position>"),
        }
    }
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}

/// Converts the text of a prose literal into rich text: blank lines become
/// paragraph breaks; other whitespace is kept (collapsed when rendering).
/// `node` is the prose node, recorded as the origin of each text piece.
pub fn prose_to_inline(text: &str, node: Option<NodeId>) -> Inline {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut parts = vec![];
    let mut cur = String::new();
    let mut cur_start = 0;
    let mut in_break = false;
    let mut line_start = 0;
    let piece = |s: String, start: usize| Inline::Text(s.into(), node.map(|node| Origin { node, start }));
    for (i, line) in lines.iter().enumerate() {
        let this_start = line_start;
        line_start += line.len() + 1;
        let interior = i > 0 && i + 1 < lines.len();
        if interior && line.trim().is_empty() {
            if !in_break {
                if !cur.is_empty() {
                    parts.push(piece(std::mem::take(&mut cur), cur_start));
                }
                parts.push(Inline::Break);
                in_break = true;
            }
            continue;
        }
        if cur.is_empty() {
            cur_start = if i > 0 { this_start - 1 } else { this_start };
        }
        if i > 0 {
            cur.push('\n');
        }
        cur.push_str(line);
        in_break = false;
    }
    if !cur.is_empty() {
        parts.push(piece(cur, cur_start));
    }
    Inline::Seq(parts)
}
