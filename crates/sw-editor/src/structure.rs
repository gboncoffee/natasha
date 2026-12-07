//! Structural editing of code: the graph is edited directly, slot by slot.
//!
//! A cell open for structural editing is shown as its printed projection.
//! The cursor selects *slots* (nodes and binder names); typing into a slot
//! starts a *token* that replaces it when committed (parsed as what the slot
//! holds: an expression, a pattern, a type, a name or a whole item), and an
//! *expansion* (`if` → `if ? then ? else ?`) replaces it with a template
//! whose holes are filled the same way. This module holds the graph-level
//! operations; the editor drives them.

use sw_graph::{Arm, Graph, Node, NodeId, Param, Slot};

use crate::view::{Pos, SlotRange};

/// What is being typed into a slot (it replaces the slot when committed).
#[derive(Clone, Debug, PartialEq)]
///
/// What is typed is read into the slot as it is typed: the graph always
/// holds the last version that could be read (`error` says why the text, as
/// it is, cannot), so the cell is evaluated live.
pub struct Token {
    /// The slot the text is shown in place of (the whole cell, once the text
    /// is an item replacing it).
    pub slot: Slot,
    pub text: String,
    /// Why the text cannot be read into the slot.
    pub error: Option<String>,
    /// The slot the token was started on.
    pub origin: Slot,
    /// What the slot (and its cell) held before the token: given back when
    /// the token is dropped or does not parse.
    pub original: Vec<(NodeId, Node)>,
    /// Where the token's undo steps start (see `Engine::undo_mark`).
    pub undo_mark: usize,
    /// Typed right before or after the slot: the text goes with the slot's
    /// own (shown next to it), read together when committed.
    pub edge: Option<Edge>,
}

/// A side of a slot where the cursor can be, right before or after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Before,
    After,
}

/// A cell open for structural editing.
#[derive(Clone, Debug, PartialEq)]
pub struct StructView {
    pub cell: NodeId,
    pub token: Option<Token>,
    /// The cursor, on this slot, is right before or after it (a caret, not
    /// a selection): what is typed there goes with the slot's text.
    pub edge: Option<(Slot, Edge)>,
}

/// What a slot holds, which decides how text typed into it is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// A whole item (the cell itself).
    Item,
    /// The expression of an expression cell: an item can replace the cell.
    CellExpr,
    Expr,
    Pattern,
    Type,
    Name,
}

fn is_pattern(n: &Node) -> bool {
    matches!(n, Node::PTuple(_) | Node::PList(_) | Node::PCtor(..))
}

fn is_type(n: &Node) -> bool {
    matches!(n, Node::TCon(..) | Node::TFn(..) | Node::TTuple(_))
}

/// The node a slot is on (the owner of a name).
pub fn slot_node(slot: Slot) -> NodeId {
    match slot {
        Slot::Node(n) | Slot::Name(n, _) => n,
    }
}

pub fn family(g: &Graph, slot: Slot) -> Family {
    let n = match slot {
        Slot::Name(..) => return Family::Name,
        Slot::Node(n) => n,
    };
    if g.get(n).is_item() {
        return Family::Item;
    }
    let Some(p) = g.parent(n) else { return Family::Expr };
    match g.get(p) {
        Node::ExprItem(_) => Family::CellExpr,
        Node::Match(_, arms) if arms.iter().any(|a| a.pat == n) => Family::Pattern,
        Node::LetItem(b) | Node::LetIn(b, _) if b.ann == Some(n) => Family::Type,
        Node::Fn(params, _) if params.iter().any(|q| q.ann == Some(n)) => Family::Type,
        Node::TypeItem(_) => Family::Type,
        other if is_pattern(other) => Family::Pattern,
        other if is_type(other) => Family::Type,
        _ => Family::Expr,
    }
}

/// Whether a slot is a leaf of the projection (where the cursor stops).
pub fn is_leaf(g: &Graph, slot: Slot) -> bool {
    match slot {
        Slot::Name(..) => true,
        // An import is made of names, each a slot of its own.
        Slot::Node(n) => g.try_get(n).is_some_and(|node| node.children().is_empty() && !matches!(node, Node::ImportItem(_))),
    }
}

/// Whether a slot is still to be filled.
pub fn is_hole(g: &Graph, slot: Slot) -> bool {
    match slot {
        Slot::Node(n) => matches!(g.try_get(n), Some(Node::Hole)),
        Slot::Name(n, i) => name_of(g, n, i).is_some_and(|s| s.is_empty()),
    }
}

/// The `index`-th name of a node (see [`Slot::Name`]).
pub fn name_of(g: &Graph, owner: NodeId, index: usize) -> Option<String> {
    match g.try_get(owner)? {
        Node::LetItem(b) | Node::LetIn(b, _) if index == 0 => Some(b.name.clone()),
        Node::Fn(params, _) => params.get(index).map(|p| p.name.clone()),
        Node::ImportItem(i) => match index {
            0 => Some(i.path.clone()),
            1 => i.name.clone(),
            _ => None,
        },
        _ => None,
    }
}

/// The node with the `index`-th name of `owner` set to `name` (empty: a
/// hole). `Err` when `name`
/// cannot be that name.
pub fn with_name(g: &Graph, owner: NodeId, index: usize, name: &str) -> Result<Node, String> {
    let invalid = || Err(format!("`{name}` cannot be a name here"));
    let mut node = g.get(owner).clone();
    match &mut node {
        Node::LetItem(b) | Node::LetIn(b, _) if index == 0 => {
            if !name.is_empty() && !valid_name(name) {
                return invalid();
            }
            b.name = name.to_string();
        }
        Node::Fn(params, _) if index < params.len() => {
            if !name.is_empty() && !valid_name(name) {
                return invalid();
            }
            params[index].name = name.to_string();
        }
        Node::ImportItem(i) => match index {
            // A module path, with or without its quotes (never empty).
            0 => {
                let path = name.strip_prefix('"').and_then(|p| p.strip_suffix('"')).unwrap_or(name);
                if path.is_empty() || path.contains(['"', '\\', '\n']) {
                    return invalid();
                }
                i.path = path.to_string();
            }
            1 if i.name.is_some() && (name.is_empty() || valid_name(name)) => i.name = Some(name.to_string()),
            _ => return invalid(),
        },
        _ => return Err("there is no name here".into()),
    }
    Ok(node)
}

/// Whether a name can be given to a binder (`?` stays a hole).
pub fn valid_name(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next().is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && cs.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !sw_syntax::is_keyword(s)
}

/// The first hole of a subtree, in source order: a hole node or an empty name.
pub fn first_hole(g: &Graph, root: NodeId) -> Option<Slot> {
    let node = g.get(root);
    if matches!(node, Node::Hole) {
        return Some(Slot::Node(root));
    }
    // Names come before the children they precede in the source.
    let names = |i: usize, n: &str| n.is_empty().then_some(Slot::Name(root, i));
    match node {
        Node::ImportItem(i) => return i.name.as_deref().and_then(|n| names(1, n)),
        Node::LetItem(b) => {
            if let Some(s) = names(0, &b.name) {
                return Some(s);
            }
        }
        Node::LetIn(b, _) => {
            if let Some(s) = names(0, &b.name) {
                return Some(s);
            }
        }
        Node::Fn(params, body) => {
            for (i, p) in params.iter().enumerate() {
                if let Some(s) = names(i, &p.name) {
                    return Some(s);
                }
                if let Some(s) = p.ann.and_then(|t| first_hole(g, t)) {
                    return Some(s);
                }
            }
            return first_hole(g, *body);
        }
        _ => {}
    }
    node.children().into_iter().find_map(|c| first_hole(g, c))
}

/// The slots directly under a node, in source order: binder names and child
/// nodes (an import's names are not counted).
pub fn child_slots(g: &Graph, n: NodeId) -> Vec<Slot> {
    let mut out = vec![];
    match g.get(n) {
        Node::ImportItem(_) => {}
        Node::LetItem(b) => {
            out.push(Slot::Name(n, 0));
            out.extend(b.ann.map(Slot::Node));
            out.push(Slot::Node(b.value));
        }
        Node::LetIn(b, body) => {
            out.push(Slot::Name(n, 0));
            out.extend(b.ann.map(Slot::Node));
            out.push(Slot::Node(b.value));
            out.push(Slot::Node(*body));
        }
        Node::Fn(params, body) => {
            for (i, p) in params.iter().enumerate() {
                out.push(Slot::Name(n, i));
                out.extend(p.ann.map(Slot::Node));
            }
            out.push(Slot::Node(*body));
        }
        node => out.extend(node.children().into_iter().map(Slot::Node)),
    }
    out
}

/// Every hole of a subtree, in source order (see [`first_hole`]).
pub fn holes(g: &Graph, root: NodeId) -> Vec<Slot> {
    if matches!(g.get(root), Node::Hole) {
        return vec![Slot::Node(root)];
    }
    let mut out = vec![];
    for s in child_slots(g, root) {
        match s {
            Slot::Name(..) if is_hole(g, s) => out.push(s),
            Slot::Name(..) => {}
            Slot::Node(c) => out.extend(holes(g, c)),
        }
    }
    out
}

/// The first prose literal without text of a subtree, in source order.
pub fn first_empty_prose(g: &Graph, root: NodeId) -> Option<NodeId> {
    match g.get(root) {
        Node::Prose(t) if t.is_empty() => Some(root),
        node => node.children().into_iter().find_map(|c| first_empty_prose(g, c)),
    }
}

/// `parent` without its element `child` (from a list whose length can
/// change: arguments, elements, parameters, arms, pattern fields).
pub fn without_child(g: &Graph, parent: NodeId, child: Slot) -> Option<Node> {
    let mut node = g.get(parent).clone();
    let remove = |xs: &mut Vec<NodeId>, c: NodeId| -> Option<()> {
        let i = xs.iter().position(|x| *x == c)?;
        xs.remove(i);
        Some(())
    };
    match (child, &mut node) {
        (Slot::Name(_, i), Node::Fn(params, _)) => {
            params.remove(i);
        }
        (Slot::Node(c), Node::Call(f, args)) if *f != c => remove(args, c)?,
        (Slot::Node(c), Node::List(xs) | Node::PList(xs) | Node::PCtor(_, xs) | Node::TCon(_, xs)) => remove(xs, c)?,
        // A tuple keeps at least two elements.
        (Slot::Node(c), Node::Tuple(xs) | Node::PTuple(xs) | Node::TTuple(xs)) if xs.len() > 2 => remove(xs, c)?,
        (Slot::Node(c), Node::Match(_, arms)) if arms.len() > 1 => {
            let i = arms.iter().position(|a| a.pat == c || a.body == c)?;
            arms.remove(i);
        }
        _ => return None,
    }
    Some(node)
}

/// `parent` with a new element after its element `child`, and the slot of
/// the new element. `hole` is a detached [`Node::Hole`] (a second one,
/// `hole2`, is used for a new match arm).
pub fn with_sibling(g: &Graph, parent: NodeId, child: Slot, hole: NodeId, hole2: NodeId) -> Option<(Node, Slot)> {
    let mut node = g.get(parent).clone();
    let after = |xs: &mut Vec<NodeId>, c: NodeId| -> Option<()> {
        let i = xs.iter().position(|x| *x == c)?;
        xs.insert(i + 1, hole);
        Some(())
    };
    let slot = match (child, &mut node) {
        (Slot::Name(_, i), Node::Fn(params, _)) => {
            params.insert(i + 1, Param { name: String::new(), ann: None });
            Slot::Name(parent, i + 1)
        }
        (Slot::Node(c), Node::Fn(params, _)) => {
            // On a parameter's annotation: the next parameter.
            let i = params.iter().position(|p| p.ann == Some(c))?;
            params.insert(i + 1, Param { name: String::new(), ann: None });
            Slot::Name(parent, i + 1)
        }
        (Slot::Node(c), Node::Call(f, args)) if *f != c => {
            after(args, c)?;
            Slot::Node(hole)
        }
        (
            Slot::Node(c),
            Node::List(xs)
            | Node::Tuple(xs)
            | Node::PList(xs)
            | Node::PTuple(xs)
            | Node::PCtor(_, xs)
            | Node::TCon(_, xs)
            | Node::TTuple(xs),
        ) => {
            after(xs, c)?;
            Slot::Node(hole)
        }
        (Slot::Node(c), Node::Match(_, arms)) => {
            let i = arms.iter().position(|a| a.pat == c || a.body == c)?;
            arms.insert(i + 1, Arm { pat: hole, body: hole2 });
            Slot::Node(hole)
        }
        _ => return None,
    };
    Some((node, slot))
}

/// The enclosing call of `node` that has it (or the node containing it) as
/// an argument: `(call, argument)`. Stops at the cell.
pub fn enclosing_call(g: &Graph, mut node: NodeId) -> Option<(NodeId, NodeId)> {
    loop {
        let parent = g.parent(node)?;
        match g.get(parent) {
            Node::Call(f, _) if *f != node => return Some((parent, node)),
            n if n.is_item() || matches!(n, Node::Doc { .. }) => return None,
            _ => node = parent,
        }
    }
}

/// The slot enclosing `slot` in the structural view: its nearest ancestor
/// (the owner, for a name) that is shown as a slot of its own.
pub fn displayed_parent(g: &Graph, slots: &[SlotRange], slot: Slot) -> Option<Slot> {
    let shown = |n: NodeId| slots.iter().any(|r| r.slot == Slot::Node(n));
    let mut n = match slot {
        Slot::Name(owner, _) if shown(owner) => return Some(Slot::Node(owner)),
        Slot::Name(owner, _) => owner,
        Slot::Node(n) => n,
    };
    loop {
        n = g.parent(n)?;
        if shown(n) {
            return Some(Slot::Node(n));
        }
    }
}

/// The slots directly inside `slot` in the structural view, in the order
/// they are shown.
pub fn displayed_children(g: &Graph, slots: &[SlotRange], slot: Slot) -> Vec<Slot> {
    let mut children: Vec<&SlotRange> =
        slots.iter().filter(|r| r.slot != slot && displayed_parent(g, slots, r.slot) == Some(slot)).collect();
    children.sort_by_key(|r| (r.block, r.start, std::cmp::Reverse(r.end)));
    let mut out: Vec<Slot> = vec![];
    for r in children {
        if !out.contains(&r.slot) {
            out.push(r.slot);
        }
    }
    out
}

/// Whether a position belongs to the structural view.
pub fn is_structural(p: Pos) -> bool {
    matches!(p, Pos::Slot(_) | Pos::Token(_))
}
