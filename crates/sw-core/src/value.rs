//! Run-time values.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use rustc_hash::FxHasher;

use sw_graph::{Markup, NodeId, Slot};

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

/// A typographic attribute of rich text. These are the only formatting
/// primitives: what text *means* (a title, code…) is decided by the standard
/// library (`std.hypertext`) in terms of them.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Attr {
    /// A system font, by family name.
    Font(Rc<str>),
    /// Size in points.
    Size(u16),
    Italic,
    Bold,
    Underline,
    Strike,
    /// Color of the text (RGBA).
    Color([u8; 4]),
    /// Color behind the text (RGBA).
    Background([u8; 4]),
}

/// Rich text.
#[derive(Clone, Debug, PartialEq, Hash)]
pub enum Inline {
    Text(Rc<str>, Option<Origin>),
    /// Text with an attribute (inner attributes win over outer ones).
    Styled(Attr, Vec<Inline>),
    Seq(Vec<Inline>),
    /// A button in the text: its label, and the action run when it is clicked.
    Button(Rc<str>, Rc<Action>),
    /// An anchor (`anchor("name")`): a place links can go to, shown as nothing.
    Anchor(Rc<str>),
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub enum Block {
    Paragraph(Inline),
    /// A line formatted by markup: a heading or a list item, and the markup
    /// node it comes from (none when made by code).
    Line(Markup, Option<NodeId>, Inline),
}

impl Inline {
    /// The attribute a span of markup gives its text.
    pub fn markup_attr(m: Markup) -> Attr {
        match m {
            Markup::Italic => Attr::Italic,
            Markup::Link(_) => Attr::Underline,
            _ => Attr::Bold,
        }
    }
}

/// A place in the document where a cursor can be (the `Position` type of
/// the language: opaque, made by the host, for instance in click events).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pos {
    /// Inside the text of a prose literal (in code), at a byte offset.
    Prose { node: NodeId, offset: usize },
    /// In the text of the document (a text cell), at a place.
    Text { node: NodeId, at: sw_graph::text::At },
    /// Right before a formatted line (a title, a list item) of a text cell,
    /// outside of it, at the byte offset where the line starts: typing
    /// there starts a plain line before it.
    Before { node: NodeId, offset: usize },
    /// On a cell as a whole (code, computed content).
    Cell(NodeId),
    /// Inside the open source buffer, at a byte offset.
    Source(usize),
    /// Between two cells, right after the given one (`None`: at the start of
    /// the document). Typing there creates a prose cell.
    Gap(Option<NodeId>),
    /// On a slot (a node or a name) of the cell open for structural editing.
    Slot(Slot),
    /// Inside the text being typed into a slot, at a byte offset.
    Token(usize),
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
    /// To the start of the word before, or the end of the word after.
    WordLeft,
    WordRight,
}

impl Motion {
    /// Constructor names of the language's `Motion`, in tag order.
    pub const NAMES: [&'static str; 11] =
        ["Left", "Right", "Up", "Down", "LineStart", "LineEnd", "DocStart", "DocEnd", "To", "WordLeft", "WordRight"];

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
            ("WordLeft", []) => Motion::WordLeft,
            ("WordRight", []) => Motion::WordRight,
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
    /// Run a shell command. Its output (standard output and error) is
    /// written to the file, if any, as it comes (path made absolute like
    /// `WriteFile`'s); without one its
    /// last line shows in the status bar.
    Command(Rc<str>, Option<Rc<str>>),
    /// Render the document with a backend (a function `List<Content> ->
    /// Text`) and write the result to a file (path made absolute like
    /// `WriteFile`'s).
    Export(Rc<str>, Rc<Backend>),
    /// Write a whole text to a file (path already absolute when it could be
    /// made so), encoded as UTF-8.
    WriteFile(Rc<str>, Rc<str>),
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
    /// Remove every cursor: nothing is being edited.
    NoCursor,
    /// An event handler declines the event: the next handler, then the key
    /// bindings, get it.
    Pass,
    Undo,
    Redo,
    Save,
    Quit,
    /// Show or hide the source of the cell at the cursor.
    ToggleSource,
    /// Keep showing the code of the cell at the cursor (with its result)
    /// while it is not being edited, or stop showing it.
    ToggleCode,
    /// In a structure, select the next hole of the cell (the first one, past
    /// the last), or the next leaf when there is no other hole.
    NextHole,
    /// The same, backwards.
    PrevHole,
    /// Insert an empty code cell (a hole) after the cursor and select it.
    NewCodeCell,
    /// Accept the selected suggestion: expand what was typed (a word in a
    /// slot of code, or `\word` in prose) with its expansion.
    Expand,
    /// Select the next (or previous) suggestion.
    NextSuggestion,
    PrevSuggestion,
    /// Select the node enclosing the selected one (structural code editing).
    SelectParent,
    /// Replace the call enclosing the cursor with its argument holding the
    /// cursor (`italic(/*x*/)` becomes `/*x*/`).
    Unwrap,
    /// Insert a hole after the selected element of a list, arguments,
    /// parameters or arms.
    AddSibling,
    /// Run the first action; when it does not apply (nothing to expand, no
    /// enclosing node…), run the second one instead.
    Either(Box<Action>, Box<Action>),
    /// Go to a place of a document (`goto`): of another one (its file,
    /// absolute), which the editor enters (`Return` comes back), or of the
    /// one being edited (`None`).
    Goto(Option<Rc<std::path::Path>>, crate::docs::Location),
    /// Ask for a line of text in the status bar (`prompt`): the function
    /// (`Text -> Action`) makes the action run with it when it is submitted.
    Prompt(Rc<str>, Rc<Callback>),
    /// Submit (or cancel) the line asked for by `Prompt`; they do not apply
    /// when nothing is asked.
    Submit,
    Cancel,
    /// Start a new anonymous document (`~/sw/<time>.sw`), entering it.
    NewDocument,
    /// Enter a document by its name (`open_document`): a path, or a name
    /// looked for in `~/sw` and then in the library directory, found when the
    /// action runs (see `docs::find_document`).
    OpenDocument(Rc<str>),
    /// Copy the link target of the place of the main cursor to the clipboard.
    LinkHere,
    /// Check or uncheck the checklist item at a place of the text (the main
    /// cursor's, when `None`): clicking an item's box does it.
    ToggleCheck(Option<Pos>),
    /// Make the selected text a link to a target (or, without a selection,
    /// insert the target as a link to itself).
    MakeLink(Rc<str>),
    /// Leave the document being edited for the one it was visited from (or
    /// quit, from the first one).
    Return,
    /// Copy the selected text to the clipboard (and delete it, for `Cut`);
    /// insert the clipboard's text.
    Copy,
    Cut,
    Paste,
    /// Give the document being edited another name: where it is saved, and
    /// where its relative names are found (absolute).
    Rename(Rc<std::path::Path>),
    /// Edit a document (a file, absolute) in a new window.
    OpenWindow(Rc<std::path::Path>),
}

/// An expansion offered while typing: `name` typed in a slot of code (or
/// `\name` in prose) can be replaced by `template`, source text whose `?`
/// are holes (`if ? then ? else ?`). In prose templates, the first empty
/// prose literal `/**/` (or the first hole) is where the cursor goes.
#[derive(Clone, Debug, PartialEq, Hash)]
pub struct Expansion {
    pub name: Rc<str>,
    pub template: Rc<str>,
    pub prose: bool,
    /// Markup offered when its marker is typed in the text (`markup`): the
    /// name is the marker, the template the kind of markup (see
    /// [`MARKUP_KINDS`]).
    pub markup: bool,
}

/// The kinds of markup `markup(marker, kind)` offers.
pub const MARKUP_KINDS: &[&str] = &[
    "bold", "italic", "link", "code", "block", "heading", "heading1", "heading2", "heading3", "heading4", "heading5", "heading6",
    "bullet", "numbered", "check",
];

/// Interface bindings declared by a document.
#[derive(Clone, Debug, PartialEq, Hash)]
pub enum Item {
    Key(Rc<str>, Action),
    Button(Rc<str>, Action),
    Handler(Rc<Handler>),
    Expansion(Rc<Expansion>),
}

/// An event handler (`on_event`): its initial state and a function from the
/// state and an `Event` to the new state and an `Action`. The host keeps the
/// state in memory between events.
#[derive(Debug)]
pub struct Handler {
    pub init: Value,
    pub handle: Value,
}

/// A render backend: a function `List<Content> -> Text`.
#[derive(Debug)]
pub struct Backend(pub Value);

/// Backends are compared by identity, like handlers.
impl PartialEq for Backend {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Hash for Backend {
    fn hash<H: Hasher>(&self, h: &mut H) {
        std::ptr::hash(self, h)
    }
}

/// A function kept by an action, to be called when it runs (`prompt`'s).
#[derive(Debug)]
pub struct Callback(pub Value);

/// Callbacks are the same function: the same builtin, or the same closure.
impl PartialEq for Callback {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Value::Builtin(a), Value::Builtin(b)) => a == b,
            (Value::Closure(a), Value::Closure(b)) => Rc::ptr_eq(a, b),
            _ => std::ptr::eq(self, other),
        }
    }
}

impl Hash for Callback {
    fn hash<H: Hasher>(&self, h: &mut H) {
        match &self.0 {
            Value::Builtin(b) => b.hash(h),
            Value::Closure(c) => Rc::as_ptr(c).hash(h),
            _ => std::ptr::hash(self, h),
        }
    }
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

/// The content of a `Text` value: Unicode scalar values (UTF-32), so that
/// lengths and slices count characters in constant time. Converted from and
/// to UTF-8 only at the boundaries (literals, files, the host).
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Text(pub Rc<[char]>);

impl Text {
    pub fn chars(&self) -> &[char] {
        &self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The text as UTF-8.
    pub fn to_rc_str(&self) -> Rc<str> {
        self.to_string().into()
    }
}

impl From<&str> for Text {
    fn from(s: &str) -> Text {
        Text(s.chars().collect())
    }
}

impl From<String> for Text {
    fn from(s: String) -> Text {
        Text::from(s.as_str())
    }
}

impl From<&Rc<str>> for Text {
    fn from(s: &Rc<str>) -> Text {
        Text::from(&**s)
    }
}

impl From<Vec<char>> for Text {
    fn from(cs: Vec<char>) -> Text {
        Text(cs.into())
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use fmt::Write;
        self.0.iter().try_for_each(|c| f.write_char(*c))
    }
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.to_string())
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
    Text(Text),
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
    /// A document loaded with `load`, by its file (`Doc`).
    Doc(Rc<std::path::Path>),
}

impl Value {
    pub fn text(s: &str) -> Value {
        Value::Text(s.into())
    }

    /// A value of a data type provided by the language, by constructor name.
    pub fn data(ctor: &str, fields: Vec<Value>) -> Value {
        let ctor = CtorRef::builtin(ctor).unwrap_or_else(|| panic!("no builtin constructor {ctor}"));
        Value::Data(Rc::new(Data { ctor, fields }))
    }

    pub fn some(v: Value) -> Value {
        Value::Data(Rc::new(Data { ctor: CtorRef::builtin("Some").unwrap(), fields: vec![v] }))
    }

    pub fn none() -> Value {
        Value::Data(Rc::new(Data { ctor: CtorRef::builtin("None").unwrap(), fields: vec![] }))
    }

    pub fn ok(v: Value) -> Value {
        Value::Data(Rc::new(Data { ctor: CtorRef::builtin("Ok").unwrap(), fields: vec![v] }))
    }

    pub fn err(v: Value) -> Value {
        Value::Data(Rc::new(Data { ctor: CtorRef::builtin("Err").unwrap(), fields: vec![v] }))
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
            (Value::Doc(a), Value::Doc(b)) => a == b,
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
            Value::Doc(p) => p.hash(h),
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

impl Attr {
    /// The attribute as a value of the language's `Attr`.
    pub fn to_value(&self) -> Value {
        let hex = |c: &[u8; 4]| {
            let rgb = format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
            Value::text(&if c[3] == 255 { rgb } else { format!("{rgb}{:02x}", c[3]) })
        };
        match self {
            Attr::Font(f) => Value::data("Font", vec![Value::text(f)]),
            Attr::Size(s) => Value::data("Size", vec![Value::Int(*s as i64)]),
            Attr::Italic => Value::data("Italic", vec![]),
            Attr::Bold => Value::data("Bold", vec![]),
            Attr::Underline => Value::data("Underline", vec![]),
            Attr::Strike => Value::data("Strike", vec![]),
            Attr::Color(c) => Value::data("Color", vec![hex(c)]),
            Attr::Background(c) => Value::data("Background", vec![hex(c)]),
        }
    }

    /// Markdown marker around text with this attribute (empty when Markdown
    /// cannot express it).
    pub fn markdown(&self) -> &'static str {
        match self {
            Attr::Italic => "*",
            Attr::Bold => "**",
            Attr::Strike => "~~",
            _ => "",
        }
    }
}

impl Inline {
    /// The rich text as values of the language's `Rich` (sequences are
    /// flattened into the list).
    pub fn to_rich(&self) -> Vec<Value> {
        let mut out = vec![];
        self.push_rich(&mut out);
        out
    }

    fn push_rich(&self, out: &mut Vec<Value>) {
        match self {
            Inline::Text(t, _) => out.push(Value::data("Plain", vec![Value::text(t)])),
            Inline::Styled(attr, xs) => {
                let mut inner = vec![];
                xs.iter().for_each(|x| x.push_rich(&mut inner));
                out.push(Value::data("Styled", vec![attr.to_value(), Value::list(inner)]));
            }
            Inline::Seq(xs) => xs.iter().for_each(|x| x.push_rich(out)),
            Inline::Button(label, _) => out.push(Value::data("Plain", vec![Value::text(&format!("[{label}]"))])),
            Inline::Anchor(_) => {}
        }
    }
}

impl fmt::Display for Inline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let seq = |f: &mut fmt::Formatter<'_>, xs: &[Inline]| xs.iter().try_for_each(|x| write!(f, "{x}"));
        match self {
            Inline::Text(t, _) => write!(f, "{t}"),
            Inline::Styled(attr, xs) => {
                let marker = attr.markdown();
                write!(f, "{marker}")?;
                seq(f, xs)?;
                write!(f, "{marker}")
            }
            Inline::Seq(xs) => seq(f, xs),
            Inline::Button(label, _) => write!(f, "[{label}]"),
            Inline::Anchor(name) => write!(f, "anchor({})", sw_syntax::escape_str(name)),
        }
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Action::Command(c, out) => {
                let out = out.as_deref().unwrap_or("");
                return write!(f, "command({}, {})", sw_syntax::escape_str(c), sw_syntax::escape_str(out));
            }
            Action::Export(p, b) => return write!(f, "export({}, {})", sw_syntax::escape_str(p), b.0),
            Action::Insert(t) => return write!(f, "insert({})", sw_syntax::escape_str(t)),
            Action::WriteFile(p, t) => {
                return write!(f, "write_file({}, {})", sw_syntax::escape_str(p), sw_syntax::escape_str(t));
            }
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
            Action::NoCursor => "no_cursor",
            Action::Pass => "pass",
            Action::Undo => "undo",
            Action::Redo => "redo",
            Action::Save => "save",
            Action::Quit => "quit",
            Action::ToggleSource => "toggle_source",
            Action::ToggleCode => "toggle_code",
            Action::NextHole => "next_hole",
            Action::PrevHole => "prev_hole",
            Action::NewCodeCell => "new_code_cell",
            Action::Expand => "expand",
            Action::NextSuggestion => "next_suggestion",
            Action::PrevSuggestion => "prev_suggestion",
            Action::SelectParent => "select_parent",
            Action::Unwrap => "unwrap",
            Action::AddSibling => "add_sibling",
            Action::Either(a, b) => return write!(f, "either({a}, {b})"),
            Action::Goto(doc, loc) => {
                let target = crate::docs::Target { doc: doc.as_ref().map(|p| p.to_string_lossy().into_owned()), loc: loc.clone() };
                return write!(f, "goto({})", sw_syntax::escape_str(&target.to_string()));
            }
            Action::Prompt(q, k) => return write!(f, "prompt({}, {})", sw_syntax::escape_str(q), k.0),
            Action::Submit => "submit",
            Action::Cancel => "cancel",
            Action::NewDocument => "new_document",
            Action::OpenDocument(n) => return write!(f, "open_document({})", sw_syntax::escape_str(n)),
            Action::LinkHere => "link_here",
            Action::ToggleCheck(_) => "toggle_check",
            Action::MakeLink(t) => return write!(f, "make_link({})", sw_syntax::escape_str(t)),
            Action::Return => "return",
            Action::Rename(p) => return write!(f, "rename({})", sw_syntax::escape_str(&p.to_string_lossy())),
            Action::Copy => "copy",
            Action::Cut => "cut",
            Action::Paste => "paste",
            Action::OpenWindow(p) => return write!(f, "open_window(load({}))", sw_syntax::escape_str(&p.to_string_lossy())),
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
            Value::Text(t) => write!(f, "{}", sw_syntax::escape_str(&t.to_string())),
            Value::Inline(i) => write!(f, "/*{}*/", sw_syntax::escape_prose(&i.to_string())),
            Value::Block(b) => match &**b {
                Block::Paragraph(i) => write!(f, "paragraph(/*{}*/)", sw_syntax::escape_prose(&i.to_string())),
                Block::Line(m, _, i) => write!(f, "/*{}{}*/", m.marker(), sw_syntax::escape_prose(&i.to_string())),
            },
            Value::Item(i) => match &**i {
                Item::Key(k, a) => write!(f, "key({}, {a})", sw_syntax::escape_str(k)),
                Item::Button(l, a) => write!(f, "button({}, {a})", sw_syntax::escape_str(l)),
                Item::Handler(h) => write!(f, "on_event({}, {})", h.init, h.handle),
                Item::Expansion(e) => write!(
                    f,
                    "{}({}, {})",
                    if e.prose { "prose_expansion" } else { "expansion" },
                    sw_syntax::escape_str(&e.name),
                    sw_syntax::escape_str(&e.template)
                ),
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
            Value::Doc(p) => write!(f, "load({})", sw_syntax::escape_str(&p.to_string_lossy())),
        }
    }
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}

/// Any value as rich text (`show_inline`): rich text as it is, text as its
/// characters, anything else as it is written.
pub fn show_inline(v: &Value) -> Inline {
    match v {
        Value::Inline(i) => (**i).clone(),
        Value::Text(t) => Inline::Text(t.to_rc_str(), None),
        other => Inline::Text(other.to_string().into(), None),
    }
}

/// Converts the text of a prose literal into rich text: the text as it is,
/// newlines and spaces included (prose is shown like in a plain text editor).
/// `node` is the prose node, recorded as the origin of the text.
pub fn prose_to_inline(text: &str, node: Option<NodeId>) -> Inline {
    Inline::Text(text.into(), node.map(|node| Origin { node, start: 0 }))
}
