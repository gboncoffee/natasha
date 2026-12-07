//! The in-memory program graph.
//!
//! A document of The Software is not text: it is a graph of nodes living in an
//! arena. Every node has a stable [`NodeId`], so other layers (type checker,
//! evaluator, UI) can attach information to nodes and keep it across edits.
//! The textual syntax is only one way of *viewing* and *serializing* the graph.
//!
//! The graph is edited exclusively through [`Edit`]s. Applying an edit returns
//! its inverse, which makes undo/redo trivial.

pub mod text;

use slotmap::{SlotMap, new_key_type};

new_key_type! {
    /// Stable identifier of a node in a [`Graph`].
    pub struct NodeId;
}

/// A `let` binding (top-level definition or local `let ... in`).
#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    /// Empty: a hole, still to be named.
    pub name: String,
    pub rec: bool,
    /// Optional type annotation (a type node).
    pub ann: Option<NodeId>,
    pub value: NodeId,
}

/// A function parameter.
#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    /// Empty: a hole, still to be named.
    pub name: String,
    /// Optional type annotation (a type node).
    pub ann: Option<NodeId>,
}

/// A constructor of an algebraic data type declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct CtorDecl {
    pub name: String,
    /// Field types (type nodes).
    pub fields: Vec<NodeId>,
}

/// An algebraic data type declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeDecl {
    pub name: String,
    pub params: Vec<String>,
    pub ctors: Vec<CtorDecl>,
}

/// An `import` item: `let name = import "path";`, or `import "path";` for
/// a module used only for its interface items (keys, buttons, handlers).
#[derive(Clone, Debug, PartialEq)]
pub struct Import {
    /// Where the module is, as written (`"std/list"`, `"./ui/keys"`, `"/abs/x"`).
    pub path: String,
    /// Name the module is bound to: its definitions are `name.x`.
    pub name: Option<String>,
}

/// A `match` arm.
#[derive(Clone, Debug, PartialEq)]
pub struct Arm {
    /// A pattern node.
    pub pat: NodeId,
    pub body: NodeId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Concat,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

impl BinOp {
    pub const ALL: [BinOp; 13] = [
        BinOp::Add,
        BinOp::Sub,
        BinOp::Mul,
        BinOp::Div,
        BinOp::Concat,
        BinOp::Eq,
        BinOp::Ne,
        BinOp::Lt,
        BinOp::Le,
        BinOp::Gt,
        BinOp::Ge,
        BinOp::And,
        BinOp::Or,
    ];

    pub fn symbol(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Concat => "++",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::And => "&&",
            BinOp::Or => "||",
        }
    }

    /// Binding power; higher binds tighter. All operators are left associative.
    pub fn precedence(self) -> u8 {
        match self {
            BinOp::Or => 1,
            BinOp::And => 2,
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => 3,
            BinOp::Concat | BinOp::Add | BinOp::Sub => 4,
            BinOp::Mul | BinOp::Div => 5,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnOp {
    Neg,
    Not,
}

impl UnOp {
    pub fn symbol(self) -> &'static str {
        match self {
            UnOp::Neg => "-",
            UnOp::Not => "!",
        }
    }
}

/// Formatting written as markup in the text of a document (see
/// [`Node::Markup`]). `Bold`, `Italic` and `Link` are spans inside a line;
/// the others make a whole line (its content, without the line break).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Markup {
    /// `*...*`.
    Bold,
    /// `/.../`.
    Italic,
    /// `[...](target)`: a link to a place (see [`LinkTarget`]).
    Link(LinkTarget),
    /// `#`, `##`, ... (level 1 to 6) at the start of a line.
    Heading(u8),
    /// `- ` at the start of a line, after `indent` levels of two spaces.
    Bullet { indent: u8 },
    /// `n. ` at the start of a line.
    Numbered { indent: u8, n: u32 },
    /// `- [ ] ` or `- [X] ` at the start of a line.
    Check { indent: u8, done: bool },
}

impl Markup {
    /// Whether it makes a whole line (rather than a span of text).
    pub fn is_line(self) -> bool {
        !matches!(self, Markup::Bold | Markup::Italic | Markup::Link(_))
    }

    /// The marker that opens a span (`*`, `/`, `[`), or what starts a line.
    pub fn marker(self) -> String {
        let pad = |indent: u8| "  ".repeat(indent as usize);
        match self {
            Markup::Bold => "*".into(),
            Markup::Italic => "/".into(),
            Markup::Link(_) => "[".into(),
            Markup::Heading(l) => format!("{} ", "#".repeat(l.clamp(1, 6) as usize)),
            Markup::Bullet { indent } => format!("{}- ", pad(indent)),
            Markup::Numbered { indent, n } => format!("{}{n}. ", pad(indent)),
            Markup::Check { indent, done } => format!("{}- [{}] ", pad(indent), if done { 'X' } else { ' ' }),
        }
    }

    /// The marker that closes a span (`*`, `/`, `](target)`).
    pub fn close_marker(self) -> String {
        match self {
            Markup::Link(t) => format!("]({})", t.target()),
            other => other.marker(),
        }
    }
}

/// The target of a link (`notes#ideas`), interned: equal targets are the
/// same value, so that markup stays a plain value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LinkTarget(u32);

static LINK_TARGETS: std::sync::Mutex<Vec<std::sync::Arc<str>>> = std::sync::Mutex::new(Vec::new());

impl LinkTarget {
    pub fn new(target: &str) -> LinkTarget {
        let mut all = LINK_TARGETS.lock().unwrap();
        match all.iter().position(|t| &**t == target) {
            Some(i) => LinkTarget(i as u32),
            None => {
                all.push(target.into());
                LinkTarget(all.len() as u32 - 1)
            }
        }
    }

    pub fn target(self) -> std::sync::Arc<str> {
        LINK_TARGETS.lock().unwrap()[self.0 as usize].clone()
    }
}

/// A node of the program graph.
///
/// Nodes fall in five families: the document root, top-level items, expressions,
/// patterns (`P*`) and type expressions (`T*`).
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    /// Document root: an ordered list of items, and those of them whose code
    /// is closed (only their result shows; written `<pre closed>`). The
    /// closed ones are not children: they name items.
    Doc { items: Vec<NodeId>, closed: Vec<NodeId> },

    // ---- items ----
    LetItem(Binding),
    TypeItem(TypeDecl),
    ExprItem(NodeId),
    /// Text of the document between blocks of code, with its formatting
    /// and the code embedded in it (see [`text`]).
    TextItem(text::RichText),
    ImportItem(Import),

    // ---- expressions ----
    Int(i64),
    Str(String),
    Bool(bool),
    Unit,
    /// Rich text literal (`/* ... */`), kept verbatim.
    Prose(String),

    Var(String),
    Call(NodeId, Vec<NodeId>),
    Fn(Vec<Param>, NodeId),
    LetIn(Binding, NodeId),
    If(NodeId, NodeId, NodeId),
    Match(NodeId, Vec<Arm>),
    Binary(BinOp, NodeId, NodeId),
    Unary(UnOp, NodeId),
    Tuple(Vec<NodeId>),
    List(Vec<NodeId>),
    Quote(NodeId),
    Splice(NodeId),

    /// An empty place still to be filled (printed `?`). Holes stand for an
    /// expression, a pattern or a type, depending on where they are.
    Hole,

    // ---- patterns ----
    PWild,
    PVar(String),
    PInt(i64),
    PStr(String),
    PBool(bool),
    PUnit,
    PTuple(Vec<NodeId>),
    PList(Vec<NodeId>),
    PCtor(String, Vec<NodeId>),

    // ---- types ----
    TCon(String, Vec<NodeId>),
    TVar(String),
    TFn(Vec<NodeId>, NodeId),
    TTuple(Vec<NodeId>),
    TUnit,
}

impl Node {
    /// A document of `items`, with their code open.
    pub fn doc(items: Vec<NodeId>) -> Node {
        Node::Doc { items, closed: vec![] }
    }

    /// Direct children, in source order.
    pub fn children(&self) -> Vec<NodeId> {
        let mut out = Vec::new();
        let binding = |b: &Binding, out: &mut Vec<NodeId>| {
            out.extend(b.ann);
            out.push(b.value);
        };
        match self {
            Node::Doc { items, .. } => out.extend(items),
            Node::TextItem(t) => out.extend(&t.embeds),
            Node::LetItem(b) => binding(b, &mut out),
            Node::TypeItem(d) => {
                for c in &d.ctors {
                    out.extend(&c.fields);
                }
            }
            Node::ExprItem(e) | Node::Quote(e) | Node::Splice(e) | Node::Unary(_, e) => out.push(*e),
            Node::Call(f, args) => {
                out.push(*f);
                out.extend(args);
            }
            Node::Fn(params, body) => {
                out.extend(params.iter().filter_map(|p| p.ann));
                out.push(*body);
            }
            Node::LetIn(b, body) => {
                binding(b, &mut out);
                out.push(*body);
            }
            Node::If(c, t, e) => out.extend([*c, *t, *e]),
            Node::Match(s, arms) => {
                out.push(*s);
                for a in arms {
                    out.push(a.pat);
                    out.push(a.body);
                }
            }
            Node::Binary(_, l, r) => out.extend([*l, *r]),
            Node::Tuple(xs)
            | Node::List(xs)
            | Node::PTuple(xs)
            | Node::PList(xs)
            | Node::PCtor(_, xs)
            | Node::TCon(_, xs)
            | Node::TTuple(xs) => out.extend(xs),
            Node::TFn(params, ret) => {
                out.extend(params);
                out.push(*ret);
            }
            Node::Int(_)
            | Node::Str(_)
            | Node::Bool(_)
            | Node::Unit
            | Node::Prose(_)
            | Node::Var(_)
            | Node::Hole
            | Node::PWild
            | Node::PVar(_)
            | Node::PInt(_)
            | Node::PStr(_)
            | Node::PBool(_)
            | Node::PUnit
            | Node::TVar(_)
            | Node::TUnit
            | Node::ImportItem(_) => {}
        }
        out
    }

    pub fn is_item(&self) -> bool {
        matches!(
            self,
            Node::LetItem(_)
                | Node::TypeItem(_)
                | Node::ExprItem(_)
                | Node::TextItem(_)
                | Node::ImportItem(_)
        )
    }
}

/// A place of the graph that can be selected and filled while editing:
/// a node, or a name that is part of a node (a binder).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    Node(NodeId),
    /// The `index`-th name of a node: the name of a `let` binding
    /// ([`Node::LetItem`], [`Node::LetIn`]: index 0), of a function
    /// parameter ([`Node::Fn`]), or of an import ([`Node::ImportItem`]: the
    /// module's path, 0; the name it is bound to, 1). An empty name is a hole.
    Name(NodeId, usize),
}

/// An edit of the graph. Every modification is expressed as replacing the
/// content of a node, keeping its identity. Structural document edits (insert,
/// remove, move items) are replacements of the [`Node::Doc`] node.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Replace { id: NodeId, node: Node },
}

impl Edit {
    /// The node whose content this edit replaces.
    pub fn target(&self) -> NodeId {
        match self {
            Edit::Replace { id, .. } => *id,
        }
    }
}

#[derive(Clone, Debug)]
struct Entry {
    node: Node,
    parent: Option<NodeId>,
}

/// Arena holding every node of one or more documents.
#[derive(Clone, Debug, Default)]
pub struct Graph {
    nodes: SlotMap<NodeId, Entry>,
}

impl Graph {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a node whose children are already in the graph.
    pub fn add(&mut self, node: Node) -> NodeId {
        let children = node.children();
        let id = self.nodes.insert(Entry { node, parent: None });
        for c in children {
            self.nodes[c].parent = Some(id);
        }
        id
    }

    pub fn get(&self, id: NodeId) -> &Node {
        &self.nodes[id].node
    }

    pub fn try_get(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id).map(|e| &e.node)
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].parent
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Items of a document root.
    pub fn items(&self, doc: NodeId) -> &[NodeId] {
        match self.get(doc) {
            Node::Doc { items, .. } => items,
            other => panic!("node is not a document: {other:?}"),
        }
    }

    /// The items of the document whose code is closed.
    pub fn closed(&self, doc: NodeId) -> &[NodeId] {
        match self.get(doc) {
            Node::Doc { closed, .. } => closed,
            other => panic!("node is not a document: {other:?}"),
        }
    }

    /// The document `doc` with other items, its closed ones kept (those
    /// still in it).
    pub fn with_items(&self, doc: NodeId, items: Vec<NodeId>) -> Node {
        let closed = self.closed(doc).iter().copied().filter(|c| items.contains(c)).collect();
        Node::Doc { items, closed }
    }

    /// Edit closing (or opening) the code of `item` of the document.
    pub fn set_closed(&self, doc: NodeId, item: NodeId, closed: bool) -> Edit {
        let mut now: Vec<NodeId> = self.closed(doc).iter().copied().filter(|c| *c != item).collect();
        if closed {
            now.push(item);
        }
        Edit::Replace { id: doc, node: Node::Doc { items: self.items(doc).to_vec(), closed: now } }
    }

    /// The top-level item (cell) containing `id`, if `id` is inside `doc`.
    pub fn cell_of(&self, doc: NodeId, id: NodeId) -> Option<NodeId> {
        let mut cur = id;
        loop {
            let parent = self.parent(cur)?;
            if parent == doc {
                return self.items(doc).contains(&cur).then_some(cur);
            }
            cur = parent;
        }
    }

    /// Applies an edit and returns its inverse.
    pub fn apply(&mut self, edit: Edit) -> Edit {
        match edit {
            Edit::Replace { id, node } => {
                for c in node.children() {
                    self.nodes[c].parent = Some(id);
                }
                let old = std::mem::replace(&mut self.nodes[id].node, node);
                Edit::Replace { id, node: old }
            }
        }
    }

    /// Edit inserting `item` at `index` in the document.
    pub fn insert_item(&self, doc: NodeId, index: usize, item: NodeId) -> Edit {
        let mut items = self.items(doc).to_vec();
        items.insert(index.min(items.len()), item);
        Edit::Replace { id: doc, node: self.with_items(doc, items) }
    }

    /// Edit removing the item at `index` from the document.
    pub fn remove_item(&self, doc: NodeId, index: usize) -> Edit {
        let mut items = self.items(doc).to_vec();
        items.remove(index);
        Edit::Replace { id: doc, node: self.with_items(doc, items) }
    }

    /// Edit moving the content of the detached node `source` into `target`,
    /// so `target` keeps its identity while getting new content.
    pub fn replace_with(&self, target: NodeId, source: NodeId) -> Edit {
        Edit::Replace { id: target, node: self.get(source).clone() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_and_undo() {
        let mut g = Graph::new();
        let one = g.add(Node::Int(1));
        let item = g.add(Node::ExprItem(one));
        let doc = g.add(Node::doc(vec![item]));
        assert_eq!(g.cell_of(doc, one), Some(item));

        let two = g.add(Node::Int(2));
        let inv = g.apply(Edit::Replace { id: item, node: Node::ExprItem(two) });
        assert_eq!(g.get(item), &Node::ExprItem(two));
        assert_eq!(g.cell_of(doc, two), Some(item));

        g.apply(inv);
        assert_eq!(g.get(item), &Node::ExprItem(one));
        assert_eq!(g.cell_of(doc, one), Some(item));
    }

    #[test]
    fn insert_and_remove_items() {
        let mut g = Graph::new();
        let doc = g.add(Node::doc(vec![]));
        let u = g.add(Node::Unit);
        let item = g.add(Node::ExprItem(u));
        let e = g.insert_item(doc, 0, item);
        let inv = g.apply(e);
        assert_eq!(g.items(doc), &[item]);
        assert_eq!(g.cell_of(doc, u), Some(item));
        g.apply(inv);
        assert!(g.items(doc).is_empty());
    }
}
