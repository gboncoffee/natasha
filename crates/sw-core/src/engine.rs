//! Incremental engine.
//!
//! Every top-level item is a *cell*. A cell goes through three phases —
//! resolve, type check, evaluate — and each phase result is cached together
//! with the fingerprints of its inputs. After an edit only the phases whose
//! inputs changed run again (red-green with early cutoff):
//!
//! * **resolve** reruns when the cell's code changed or when a global name it
//!   looked up now means something else;
//! * **type check** reruns when the resolved code changed or when the *type* of
//!   a dependency changed (changing a definition's body without changing its
//!   type does not retype its dependents);
//! * **evaluate** reruns when the resolved code changed or when the *value* of a
//!   dependency changed.

use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};

use rustc_hash::{FxHashMap, FxHashSet, FxHasher};
use sw_graph::{Edit, Graph, Node, NodeId};
use sw_syntax::ParseError;

use crate::Diagnostic;
use crate::document::{DocBlock, Document, DocumentBuilder};
use crate::eval::{Limits, Machine};
use crate::ir::{CellId, CellIr, Expr};
use crate::resolve::{GlobalTable, Resolved, resolve_cell};
use crate::types::{CellType, GlobalTypes, check_cell};
use crate::value::{Item, Value};

/// Which cells each phase recomputed during the last [`Engine::update`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub resolved: Vec<CellId>,
    pub typechecked: Vec<CellId>,
    pub evaluated: Vec<CellId>,
    pub expansions: usize,
}

type Inputs = (u64, Vec<(CellId, u64)>);

#[derive(Default)]
struct CellState {
    code_fp: u64,
    resolved: Option<Resolved>,
    resolved_fp: u64,
    was_duplicate: bool,
    type_inputs: Option<Inputs>,
    type_fp: Option<u64>,
    value_inputs: Option<Inputs>,
    value_fp: Option<u64>,
    elaborated: Option<Expr>,
    errors: Vec<Diagnostic>,
    /// Interface bindings of the last successful evaluation. They stay active
    /// while the cell has errors, so a mistake in the cell defining the
    /// editing keys does not leave the user without keys to fix it.
    last_items: Vec<Item>,
}

/// A prose cell merged into the prose cell before it: its text now starts at
/// byte `offset` of the prose node `into`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProseMerge {
    pub removed: CellId,
    pub removed_node: NodeId,
    pub into: NodeId,
    pub offset: usize,
}

/// An empty prose cell that was removed; it followed the cell `after`
/// (`None`: it was the first one).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmptyProse {
    pub cell: CellId,
    pub node: NodeId,
    pub after: Option<CellId>,
}

pub struct Engine {
    graph: Graph,
    doc: NodeId,
    cells: FxHashMap<CellId, CellState>,
    types: FxHashMap<CellId, CellType>,
    values: FxHashMap<CellId, Value>,
    dirty: FxHashSet<CellId>,
    /// Undo and redo entries: groups of edits undone together.
    undo: Vec<Vec<Edit>>,
    redo: Vec<Vec<Edit>>,
    /// Edits are being collected into the last undo group.
    grouping: bool,
    document: Document,
    pub limits: Limits,
    pub stats: Stats,
}

impl GlobalTypes for FxHashMap<CellId, CellType> {
    fn cell_type(&self, cell: CellId) -> Option<&CellType> {
        self.get(&cell)
    }
}

fn hash<T: Hash + ?Sized>(x: &T) -> u64 {
    let mut h = FxHasher::default();
    x.hash(&mut h);
    h.finish()
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    /// An engine with an empty document.
    pub fn new() -> Engine {
        let mut graph = Graph::new();
        let doc = graph.add(Node::Doc(vec![]));
        Engine::with_graph(graph, doc)
    }

    pub fn with_graph(graph: Graph, doc: NodeId) -> Engine {
        let mut e = Engine {
            graph,
            doc,
            cells: FxHashMap::default(),
            types: FxHashMap::default(),
            values: FxHashMap::default(),
            dirty: FxHashSet::default(),
            undo: vec![],
            redo: vec![],
            grouping: false,
            document: Document::default(),
            limits: Limits::default(),
            stats: Stats::default(),
        };
        // A loaded document already has no adjacent or empty prose (not an
        // undoable edit).
        e.merge_adjacent_prose(None);
        e.remove_empty_prose(None);
        e.undo.clear();
        e.update();
        e
    }

    /// Parses `src` as a document and evaluates it.
    pub fn load(src: &str) -> Result<Engine, ParseError> {
        let mut graph = Graph::new();
        let doc = sw_syntax::parse_document(&mut graph, src)?;
        Ok(Engine::with_graph(graph, doc))
    }

    pub fn graph(&self) -> &Graph {
        &self.graph
    }

    pub fn doc(&self) -> NodeId {
        self.doc
    }

    pub fn items(&self) -> &[CellId] {
        self.graph.items(self.doc)
    }

    pub fn source(&self) -> String {
        sw_syntax::print_document(&self.graph, self.doc)
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    // ------------------------------------------------------------ editing

    fn mark(&mut self, target: NodeId) {
        if target != self.doc
            && let Some(cell) = self.graph.cell_of(self.doc, target)
        {
            self.dirty.insert(cell);
        }
    }

    /// Applies an edit (recorded for undo). Call [`Engine::update`] afterwards.
    pub fn apply(&mut self, edit: Edit) {
        let target = edit.target();
        let inverse = self.graph.apply(edit);
        self.mark(target);
        match self.undo.last_mut() {
            Some(group) if self.grouping => group.push(inverse),
            _ => self.undo.push(vec![inverse]),
        }
        self.redo.clear();
    }

    /// Starts collecting edits into one undo step (for instance, typing at
    /// several cursors), until [`Engine::end_group`].
    pub fn begin_group(&mut self) {
        if !self.grouping {
            self.undo.push(vec![]);
            self.grouping = true;
        }
    }

    pub fn end_group(&mut self) {
        if self.grouping {
            self.grouping = false;
            if self.undo.last().is_some_and(|g| g.is_empty()) {
                self.undo.pop();
            }
        }
    }

    /// Applies a group of edits in reverse order, returning its inverse.
    fn apply_group(&mut self, group: Vec<Edit>) -> Vec<Edit> {
        let mut inverse = Vec::with_capacity(group.len());
        for edit in group.into_iter().rev() {
            let target = edit.target();
            inverse.push(self.graph.apply(edit));
            self.mark(target);
        }
        inverse
    }

    /// Forgets undo and redo history.
    pub fn clear_history(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.grouping = false;
    }

    pub fn undo(&mut self) -> bool {
        self.end_group();
        let Some(group) = self.undo.pop() else { return false };
        let inverse = self.apply_group(group);
        self.redo.push(inverse);
        true
    }

    pub fn redo(&mut self) -> bool {
        self.end_group();
        let Some(group) = self.redo.pop() else { return false };
        let inverse = self.apply_group(group);
        self.undo.push(inverse);
        true
    }

    /// Calls a function value of the document (for instance an event
    /// handler) with the current values of all cells.
    pub fn call(&self, f: &Value, args: Vec<Value>) -> Result<Value, String> {
        let mut machine = Machine::new(&self.values, self.limits);
        machine.apply(f.clone(), args, None).map_err(|e| e.message)
    }

    /// Replaces the content of the item at `index`, keeping its identity.
    pub fn set_item(&mut self, index: usize, src: &str) -> Result<(), ParseError> {
        let cell = *self.items().get(index).ok_or_else(|| no_item(index))?;
        let new = sw_syntax::parse_item(&mut self.graph, src)?;
        let edit = self.graph.replace_with(cell, new);
        self.apply(edit);
        Ok(())
    }

    /// Inserts the items parsed from `src` at `index`.
    pub fn insert_items(&mut self, index: usize, src: &str) -> Result<usize, ParseError> {
        let new = sw_syntax::parse_items(&mut self.graph, src)?;
        let mut items = self.items().to_vec();
        let at = index.min(items.len());
        let n = new.len();
        items.splice(at..at, new);
        self.apply(Edit::Replace { id: self.doc, node: Node::Doc(items) });
        Ok(n)
    }

    pub fn append(&mut self, src: &str) -> Result<usize, ParseError> {
        self.insert_items(usize::MAX, src)
    }

    pub fn remove_item(&mut self, index: usize) -> Result<(), ParseError> {
        if index >= self.items().len() {
            return Err(no_item(index));
        }
        let edit = self.graph.remove_item(self.doc, index);
        self.apply(edit);
        Ok(())
    }

    /// Text of a pure prose cell (`/*...*/` alone) and its prose node.
    pub fn prose_cell(&self, cell: CellId) -> Option<(NodeId, &str)> {
        match self.graph.try_get(cell)? {
            Node::ExprItem(e) => match self.graph.try_get(*e)? {
                Node::Prose(t) => Some((*e, t.as_str())),
                _ => None,
            },
            _ => None,
        }
    }

    /// Removes pure prose cells without any text (except `keep`). Returns
    /// them, with the cell each one followed, for positions to follow.
    pub fn remove_empty_prose(&mut self, keep: Option<CellId>) -> Vec<EmptyProse> {
        let mut removed = vec![];
        let mut i = 0;
        while i < self.items().len() {
            let cell = self.items()[i];
            match self.prose_cell(cell) {
                Some((node, "")) if Some(cell) != keep => {
                    let after = i.checked_sub(1).map(|j| self.items()[j]);
                    let edit = self.graph.remove_item(self.doc, i);
                    self.apply(edit);
                    removed.push(EmptyProse { cell, node, after });
                }
                _ => i += 1,
            }
        }
        removed
    }

    /// Keeps the invariant that no two pure prose cells follow each other:
    /// each one following another is merged into it (texts concatenated).
    /// `keep` is left alone (for instance a cell whose source is being
    /// edited). Returns the merges, for positions to follow them.
    pub fn merge_adjacent_prose(&mut self, keep: Option<CellId>) -> Vec<ProseMerge> {
        let mut merges = vec![];
        let mut i = 1;
        while i < self.items().len() {
            let (prev, cur) = (self.items()[i - 1], self.items()[i]);
            let pair = (Some(prev) != keep && Some(cur) != keep)
                .then(|| Some((self.prose_cell(prev)?, self.prose_cell(cur)?)))
                .flatten()
                .map(|((a, ta), (b, tb))| (a, ta.to_string(), b, tb.to_string()));
            let Some((into, a, from, b)) = pair else {
                i += 1;
                continue;
            };
            self.apply(Edit::Replace { id: into, node: Node::Prose(format!("{a}{b}")) });
            let edit = self.graph.remove_item(self.doc, i);
            self.apply(edit);
            merges.push(ProseMerge { removed: cur, removed_node: from, into, offset: a.len() });
        }
        merges
    }

    // ------------------------------------------------------------- queries

    pub fn cell_index(&self, cell: CellId) -> Option<usize> {
        self.items().iter().position(|c| *c == cell)
    }

    pub fn cell_type(&self, cell: CellId) -> Option<&CellType> {
        self.types.get(&cell)
    }

    pub fn cell_value(&self, cell: CellId) -> Option<&Value> {
        self.values.get(&cell)
    }

    pub fn cell_errors(&self, cell: CellId) -> &[Diagnostic] {
        self.cells.get(&cell).map_or(&[], |s| &s.errors)
    }

    /// The cell's code after macro expansion.
    pub fn elaborated(&self, cell: CellId) -> Option<&Expr> {
        self.cells.get(&cell)?.elaborated.as_ref()
    }

    /// Name defined by a cell, if any.
    pub fn cell_name(&self, cell: CellId) -> Option<&str> {
        match self.graph.get(cell) {
            Node::LetItem(b) => Some(&b.name),
            Node::TypeItem(d) => Some(&d.name),
            _ => None,
        }
    }

    /// Human readable diagnostic, with the offending code.
    pub fn format_diagnostic(&self, cell: CellId, d: &Diagnostic) -> String {
        let index = self.cell_index(cell).map_or("?".into(), |i| i.to_string());
        let mut s = format!("cell {index}: {}", d.message);
        if let Some(node) = d.node
            && self.graph.try_get(node).is_some()
            && node != cell
        {
            let mut code = sw_syntax::print_node(&self.graph, node).replace('\n', " ");
            if code.chars().count() > 60 {
                code = code.chars().take(57).collect::<String>() + "...";
            }
            s.push_str(&format!(" (in `{code}`)"));
        }
        s
    }

    /// All diagnostics, in document order.
    pub fn diagnostics(&self) -> Vec<String> {
        self.items()
            .iter()
            .flat_map(|&c| self.cell_errors(c).iter().map(move |d| self.format_diagnostic(c, d)))
            .collect()
    }

    // -------------------------------------------------------------- update

    /// Brings every cell up to date and rebuilds the document.
    pub fn update(&mut self) -> &Stats {
        let mut stats = Stats::default();
        let items = self.items().to_vec();
        let live: FxHashSet<CellId> = items.iter().copied().collect();
        self.cells.retain(|c, _| live.contains(c));
        self.types.retain(|c, _| live.contains(c));
        self.values.retain(|c, _| live.contains(c));
        let table = GlobalTable::build(&self.graph, &items);

        // ---- resolve
        for &cell in &items {
            let is_new = !self.cells.contains_key(&cell);
            let st = self.cells.entry(cell).or_default();
            if is_new || self.dirty.contains(&cell) {
                st.code_fp = hash(&sw_syntax::print_item(&self.graph, cell));
            }
            let duplicate = table.duplicates.contains_key(&cell);
            let stale = match &st.resolved {
                None => true,
                Some(r) => {
                    self.dirty.contains(&cell) || duplicate != st.was_duplicate || !r.lookups.iter().all(|l| table.agrees(l))
                }
            };
            if stale {
                let r = resolve_cell(&self.graph, &table, cell);
                st.resolved_fp = hash(&format!("{:?}{:?}", r.ir, r.errors));
                st.resolved = Some(r);
                st.was_duplicate = duplicate;
                stats.resolved.push(cell);
            }
        }
        self.dirty.clear();

        let (order, cyclic) = self.topological_order(&items);

        // ---- type check
        for &cell in &order {
            let st = self.cells.get_mut(&cell).unwrap();
            let r = st.resolved.as_ref().unwrap();
            st.errors = r.errors.clone();
            if cyclic.contains(&cell) {
                st.errors.push(Diagnostic { node: None, message: "definitions depend on each other in a cycle".into() });
            }
            if !st.errors.is_empty() {
                st.type_inputs = None;
                st.type_fp = None;
                self.types.remove(&cell);
                continue;
            }
            let deps: Vec<CellId> = r.deps.iter().copied().collect();
            let resolved_fp = st.resolved_fp;
            let mut inputs = vec![];
            let mut blocked = None;
            for d in deps {
                match self.cells[&d].type_fp {
                    Some(fp) => inputs.push((d, fp)),
                    None => {
                        blocked = Some(d);
                        break;
                    }
                }
            }
            if let Some(d) = blocked {
                let msg = self.blocked_message(d);
                let st = self.cells.get_mut(&cell).unwrap();
                st.errors.push(Diagnostic { node: None, message: msg });
                st.type_inputs = None;
                st.type_fp = None;
                self.types.remove(&cell);
                continue;
            }
            let inputs = (resolved_fp, inputs);
            let st = self.cells.get_mut(&cell).unwrap();
            // Failed checks are retried: their errors are not cached.
            if st.type_inputs.as_ref() == Some(&inputs) && st.type_fp.is_some() {
                continue;
            }
            stats.typechecked.push(cell);
            let result = check_cell(&st.resolved.as_ref().unwrap().ir, cell, &self.types);
            st.type_inputs = Some(inputs);
            match result {
                Ok(ct) => {
                    st.type_fp = Some(hash(&format!("{ct:?}")));
                    self.types.insert(cell, ct);
                }
                Err(d) => {
                    st.errors.push(d);
                    st.type_fp = None;
                    self.types.remove(&cell);
                }
            }
        }

        // ---- evaluate
        for &cell in &order {
            let st = &self.cells[&cell];
            if st.type_fp.is_none() {
                let st = self.cells.get_mut(&cell).unwrap();
                st.value_inputs = None;
                st.value_fp = None;
                st.elaborated = None;
                self.values.remove(&cell);
                continue;
            }
            let r = st.resolved.as_ref().unwrap();
            let mut inputs = vec![];
            let mut blocked = None;
            for &d in &r.deps {
                match self.cells[&d].value_fp {
                    Some(fp) => inputs.push((d, fp)),
                    None => {
                        blocked = Some(d);
                        break;
                    }
                }
            }
            if let Some(d) = blocked {
                let msg = self.blocked_message(d);
                let st = self.cells.get_mut(&cell).unwrap();
                st.errors.push(Diagnostic { node: None, message: msg });
                st.value_inputs = None;
                st.value_fp = None;
                self.values.remove(&cell);
                continue;
            }
            let inputs = (st.resolved_fp, inputs);
            // Failed evaluations are retried: their errors are not cached.
            if st.value_inputs.as_ref() == Some(&inputs) && st.value_fp.is_some() {
                continue;
            }
            stats.evaluated.push(cell);
            let mut machine = Machine::new(&self.values, self.limits);
            let (result, elaborated) = match &r.ir {
                CellIr::TypeDef { .. } => (Ok(Value::Unit), None),
                CellIr::Def { name, value, .. } => match machine.elaborate(value) {
                    Ok(e) => (machine.run(&e, Some(name.clone())), Some(e)),
                    Err(err) => (Err(err), None),
                },
                CellIr::Expr(e) => match machine.elaborate(e) {
                    Ok(e) => (machine.run(&e, None), Some(e)),
                    Err(err) => (Err(err), None),
                },
            };
            stats.expansions += machine.expansions;
            let opaque_fp = hash(&inputs);
            let st = self.cells.get_mut(&cell).unwrap();
            st.value_inputs = Some(inputs);
            st.elaborated = elaborated;
            match result {
                Ok(v) => {
                    st.value_fp = Some(v.fingerprint().unwrap_or(opaque_fp));
                    st.last_items = items_of(&v);
                    self.values.insert(cell, v);
                }
                Err(e) => {
                    st.errors.push(Diagnostic { node: e.span, message: e.message });
                    st.value_fp = None;
                    self.values.remove(&cell);
                }
            }
        }
        self.document = self.build_document(&items);
        self.stats = stats;
        &self.stats
    }

    fn blocked_message(&self, dep: CellId) -> String {
        match self.cell_name(dep) {
            Some(n) => format!("depends on `{n}`, which has errors"),
            None => "depends on a cell with errors".into(),
        }
    }

    /// Dependencies first. Cells on a cycle are returned too, flagged.
    fn topological_order(&self, items: &[CellId]) -> (Vec<CellId>, FxHashSet<CellId>) {
        let deps = |c: &CellId| -> &BTreeSet<CellId> { &self.cells[c].resolved.as_ref().unwrap().deps };
        let mut indegree: FxHashMap<CellId, usize> = items.iter().map(|c| (*c, deps(c).len())).collect();
        let mut users: FxHashMap<CellId, Vec<CellId>> = FxHashMap::default();
        for c in items {
            for d in deps(c) {
                users.entry(*d).or_default().push(*c);
            }
        }
        let mut ready: Vec<CellId> = items.iter().rev().filter(|c| indegree[c] == 0).copied().collect();
        let mut order = vec![];
        while let Some(c) = ready.pop() {
            order.push(c);
            for u in users.get(&c).into_iter().flatten() {
                let n = indegree.get_mut(u).unwrap();
                *n -= 1;
                if *n == 0 {
                    ready.push(*u);
                }
            }
        }
        let done: FxHashSet<CellId> = order.iter().copied().collect();
        let cyclic: FxHashSet<CellId> = items.iter().filter(|c| !done.contains(c)).copied().collect();
        order.extend(items.iter().filter(|c| cyclic.contains(c)));
        (order, cyclic)
    }

    fn build_document(&self, items: &[CellId]) -> Document {
        let mut b = DocumentBuilder::default();
        for &cell in items {
            let errors = self.cell_errors(cell);
            if !errors.is_empty() {
                let text = errors.iter().map(|d| self.format_diagnostic(cell, d)).collect::<Vec<_>>().join("; ");
                b.other(DocBlock::Error(text));
                for item in &self.cells[&cell].last_items {
                    b.item(item);
                }
                continue;
            }
            let Some(CellIr::Expr(_)) = self.cells[&cell].resolved.as_ref().map(|r| &r.ir) else { continue };
            let (Some(v), Some(t)) = (self.values.get(&cell), self.types.get(&cell)) else { continue };
            if !emit(&mut b, v) {
                b.other(DocBlock::Output { value: v.to_string(), ty: t.to_string() });
            }
        }
        b.finish()
    }
}

/// Adds document content to the builder; false if `v` is not content.
fn emit(b: &mut DocumentBuilder, v: &Value) -> bool {
    match v {
        Value::Unit => true,
        Value::Inline(i) => {
            b.inline(i);
            true
        }
        Value::Block(bl) => {
            b.block(bl);
            true
        }
        Value::Item(it) => {
            b.item(it);
            true
        }
        _ => match v.as_list() {
            Some(xs) if !xs.is_empty() && xs.iter().all(|x| matches!(x, Value::Inline(_) | Value::Block(_) | Value::Item(_))) => {
                xs.iter().for_each(|x| {
                    emit(b, x);
                });
                true
            }
            _ => false,
        },
    }
}

/// Interface bindings contained in a value.
fn items_of(v: &Value) -> Vec<Item> {
    match v {
        Value::Item(i) => vec![(**i).clone()],
        _ => v.as_list().map_or(vec![], |xs| xs.iter().flat_map(items_of).collect()),
    }
}

fn no_item(index: usize) -> ParseError {
    ParseError { offset: 0, line: 0, column: 0, message: format!("there is no item {index}") }
}
