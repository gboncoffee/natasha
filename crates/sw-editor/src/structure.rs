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

use crate::view::Pos;

/// What is being typed into a slot (it replaces the slot when committed).
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub slot: Slot,
    pub text: String,
}

/// A cell open for structural editing.
#[derive(Clone, Debug, PartialEq)]
pub struct StructView {
    pub cell: NodeId,
    pub token: Option<Token>,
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
            0 => Some(i.path.join(".")),
            1 => Some(i.alias.clone().unwrap_or_default()),
            k => i.names.as_ref()?.get(k - 2).cloned(),
        },
        _ => None,
    }
}

/// The node with the `index`-th name of `owner` set to `name` (empty: a
/// hole; for an import, no alias or one name less). `Err` when `name`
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
            // A module path: names separated by dots (never empty).
            0 if !name.is_empty() && name.split('.').all(valid_name) => i.path = name.split('.').map(str::to_string).collect(),
            1 if name.is_empty() => i.alias = None,
            1 if valid_name(name) => i.alias = Some(name.to_string()),
            k if k >= 2 && i.names.as_ref().is_some_and(|ns| k - 2 < ns.len()) => {
                let names = i.names.as_mut().expect("checked above");
                if name.is_empty() {
                    names.remove(k - 2);
                } else if valid_name(name) || valid_type_name(name) {
                    names[k - 2] = name.to_string();
                } else {
                    return invalid();
                }
            }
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

/// Whether a name can be a type's or a constructor's.
fn valid_type_name(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next().is_some_and(|c| c.is_ascii_uppercase()) && cs.all(|c| c.is_ascii_alphanumeric() || c == '_')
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
            n if n.is_item() || matches!(n, Node::Doc(_)) => return None,
            _ => node = parent,
        }
    }
}

/// Whether a position belongs to the structural view.
pub fn is_structural(p: Pos) -> bool {
    matches!(p, Pos::Slot(_) | Pos::Token(_))
}
