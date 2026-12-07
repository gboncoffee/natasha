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
use std::path::{Path, PathBuf};
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet, FxHasher};
use sw_graph::text::RichText;
use sw_graph::{Edit, Graph, Node, NodeId};
use sw_syntax::ParseError;

use crate::Diagnostic;
use crate::document::{DocBlock, Document, DocumentBuilder};
use crate::eval::{DocLookup, DocRead, Globals, Limits, Machine};
use crate::files::{FileRead, Stamp};
use crate::ir::{CellId, CellIr, Expr};
use crate::module::{self, ModKey};
use crate::resolve::{Exports, GlobalEntry, GlobalTable, ImportSpec, Resolved, resolve_cell};
use crate::types::{CellType, GlobalTypes, Scheme, Ty, check_cell};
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
    /// Files read by the last evaluation: inputs of the value.
    file_reads: Vec<FileRead>,
    /// Definitions of loaded documents used by the last evaluation: inputs
    /// of the value too, and what [`Engine::doc_inputs`] made of them then.
    doc_reads: Vec<DocRead>,
    doc_fp: u64,
    errors: Vec<Diagnostic>,
    /// Interface bindings of the last successful evaluation. They stay active
    /// while the cell has errors, so a mistake in the cell defining the
    /// editing keys does not leave the user without keys to fix it.
    last_items: Vec<Item>,
}

/// A text cell joined to the text cell before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextMerge {
    pub removed: CellId,
    /// The text it was joined to (after a line break).
    pub into: CellId,
    /// Where the removed text starts in it.
    pub offset: usize,
}

/// An empty text cell that was removed; it followed the cell `after`
/// (`None`: it was the first one).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmptyText {
    pub cell: CellId,
    pub after: Option<CellId>,
}

/// A loaded module (other than the root document).
struct Module {
    /// Its document root in the graph (the last one that parsed).
    doc: Option<NodeId>,
    /// File it was read from, watched for changes.
    path: Option<PathBuf>,
    stamp: Option<Stamp>,
    /// Why it could not be read or parsed.
    error: Option<String>,
}

/// An import of a module, as found in the module importing it.
#[derive(Clone)]
struct ModImport {
    /// The import item (`None`: the implicit prelude).
    cell: Option<CellId>,
    key: ModKey,
    /// The name the module is bound to (`None`: used for its items only).
    qualifier: Option<String>,
    /// The implicit editor of the document (`std/editor`): its items only.
    editor: bool,
}

pub struct Engine {
    graph: Graph,
    doc: NodeId,
    /// Directory of the root document (relative imports and files).
    base_dir: Option<PathBuf>,
    modules: FxHashMap<ModKey, Module>,
    /// Name tables of the live modules.
    tables: FxHashMap<ModKey, GlobalTable>,
    /// Documents to keep loaded although no cell uses them (see
    /// [`Engine::call_loading`]).
    requested: FxHashSet<ModKey>,
    /// Imports of every live module, in document order.
    imports: FxHashMap<ModKey, Vec<ModImport>>,
    /// Live modules, each after the ones it imports; the root is last.
    module_order: Vec<ModKey>,
    cell_module: FxHashMap<CellId, ModKey>,
    /// Errors of import and directive items found while loading modules.
    meta_errors: FxHashMap<CellId, Vec<String>>,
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
    /// The document's metadata (`#creation:…` lines, see
    /// [`sw_syntax::split_metadata`]): not part of its text or code.
    meta: sw_syntax::Metadata,
    pub limits: Limits,
    pub stats: Stats,
}

/// What an evaluation sees of the engine.
struct Env<'a> {
    values: &'a FxHashMap<CellId, Value>,
    types: &'a FxHashMap<CellId, CellType>,
    tables: &'a FxHashMap<ModKey, GlobalTable>,
    modules: &'a FxHashMap<ModKey, Module>,
}

impl Globals for Env<'_> {
    fn global(&self, cell: CellId) -> Option<Value> {
        self.values.get(&cell).cloned()
    }

    fn doc_lookup(&self, doc: &Path, name: &str) -> DocLookup {
        let key = ModKey::File(doc.to_path_buf());
        let Some(m) = self.modules.get(&key) else { return DocLookup::NotLoaded };
        if m.doc.is_none() {
            return DocLookup::Unreadable(m.error.clone().unwrap_or_else(|| format!("cannot load {key}")));
        }
        let Some(table) = self.tables.get(&key) else { return DocLookup::NotLoaded };
        match table.exports.values.get(name) {
            Some(crate::resolve::GlobalEntry::Def(c)) => DocLookup::Cell(*c),
            _ => DocLookup::Missing,
        }
    }

    fn scheme(&self, cell: CellId) -> Option<Scheme> {
        self.types.get(&cell).and_then(CellType::scheme).cloned()
    }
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
        let doc = graph.add(Node::doc(vec![]));
        Engine::with_graph(graph, doc)
    }

    pub fn with_graph(graph: Graph, doc: NodeId) -> Engine {
        Engine::with_graph_in(graph, doc, None)
    }

    /// An engine for a document living in `base_dir` (where its relative
    /// imports and files are found; `None`: the current directory).
    pub fn with_graph_in(graph: Graph, doc: NodeId, base_dir: Option<PathBuf>) -> Engine {
        let mut e = Engine {
            graph,
            doc,
            base_dir,
            modules: FxHashMap::default(),
            tables: FxHashMap::default(),
            requested: FxHashSet::default(),
            imports: FxHashMap::default(),
            module_order: vec![],
            cell_module: FxHashMap::default(),
            meta_errors: FxHashMap::default(),
            cells: FxHashMap::default(),
            types: FxHashMap::default(),
            values: FxHashMap::default(),
            dirty: FxHashSet::default(),
            undo: vec![],
            redo: vec![],
            grouping: false,
            document: Document::default(),
            meta: vec![],
            limits: Limits::default(),
            stats: Stats::default(),
        };
        // A loaded document already has no adjacent or empty prose (not an
        // undoable edit).
        e.merge_adjacent_text(None);
        e.remove_empty_text(None);
        e.undo.clear();
        e.update();
        e
    }

    /// Parses `src` as a document and evaluates it.
    pub fn load(src: &str) -> Result<Engine, ParseError> {
        Engine::load_in(src, None)
    }

    /// Evaluates items written as code (a document made of one block of code).
    pub fn load_code(src: &str) -> Result<Engine, ParseError> {
        Engine::load_code_in(src, None)
    }

    /// Like [`Engine::load_code`], in `base_dir`.
    pub fn load_code_in(src: &str, base_dir: Option<PathBuf>) -> Result<Engine, ParseError> {
        let mut graph = Graph::new();
        let items = sw_syntax::parse_items(&mut graph, src)?;
        let doc = graph.add(Node::doc(items));
        Ok(Engine::with_graph_in(graph, doc, base_dir))
    }

    /// Parses `src` as a document in `base_dir` and evaluates it.
    pub fn load_in(src: &str, base_dir: Option<PathBuf>) -> Result<Engine, ParseError> {
        let mut graph = Graph::new();
        let doc = sw_syntax::parse_document(&mut graph, src)?;
        let mut e = Engine::with_graph_in(graph, doc, base_dir);
        e.meta = sw_syntax::split_metadata(src).0;
        Ok(e)
    }

    /// Reads, parses and evaluates the document in the file `path`.
    pub fn open(path: &Path) -> Result<Engine, String> {
        let src = crate::files::read_text(path)?;
        let dir = crate::files::dir_of(path);
        Engine::load_in(&src, dir).map_err(|e| format!("{}:{e}", path.display()))
    }

    pub fn base_dir(&self) -> Option<&Path> {
        self.base_dir.as_deref()
    }

    /// Moves the document to another directory: its relative names (imports,
    /// loads, files) are found there from now on.
    pub fn set_base_dir(&mut self, dir: Option<PathBuf>) {
        if dir != self.base_dir {
            self.base_dir = dir;
            // Everything is resolved and evaluated again (modules and files
            // are found anew).
            let units = self.units(self.items());
            self.dirty.extend(units.iter().copied());
            for c in units {
                if let Some(st) = self.cells.get_mut(&c) {
                    st.value_inputs = None;
                }
            }
            self.update();
        }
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

    /// The document's source: its metadata and its text.
    pub fn source(&self) -> String {
        sw_syntax::with_metadata(&self.meta, &self.body())
    }

    /// The document's text, without its metadata.
    pub fn body(&self) -> String {
        sw_syntax::print_document(&self.graph, self.doc)
    }

    pub fn metadata(&self) -> &sw_syntax::Metadata {
        &self.meta
    }

    /// The value of a metadata key.
    pub fn meta(&self, key: &str) -> Option<&str> {
        self.meta.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    pub fn remove_meta(&mut self, key: &str) {
        self.meta.retain(|(k, _)| k != key);
    }

    /// Sets a metadata key (added after the others if new).
    pub fn set_meta(&mut self, key: &str, value: &str) {
        match self.meta.iter_mut().find(|(k, _)| k == key) {
            Some(e) => e.1 = value.to_string(),
            None => self.meta.push((key.to_string(), value.to_string())),
        }
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    // ------------------------------------------------------------ editing

    /// The units of evaluation of items: each item, except text, whose
    /// units are the code embedded in it.
    pub fn units(&self, items: &[CellId]) -> Vec<CellId> {
        let mut out = vec![];
        for &c in items {
            match self.graph.get(c) {
                Node::TextItem(t) => out.extend(&t.embeds),
                _ => out.push(c),
            }
        }
        out
    }

    /// The unit of evaluation a node is part of: its item, or the code
    /// embedded in text it is in.
    pub fn unit_of(&self, node: NodeId) -> Option<CellId> {
        let mut cur = node;
        loop {
            let p = self.graph.parent(cur)?;
            match self.graph.get(p) {
                Node::TextItem(_) | Node::Doc { .. } => return Some(cur),
                _ => cur = p,
            }
        }
    }

    /// The anchors of the document (`anchor("name")`), each with the unit
    /// whose value has it, in order.
    pub fn anchors(&self) -> Vec<(Rc<str>, CellId)> {
        fn walk_inline(i: &crate::value::Inline, out: &mut Vec<Rc<str>>) {
            use crate::value::Inline;
            match i {
                Inline::Anchor(n) => out.push(n.clone()),
                Inline::Styled(_, xs) | Inline::Seq(xs) => xs.iter().for_each(|x| walk_inline(x, out)),
                Inline::Text(..) | Inline::Button(..) => {}
            }
        }
        fn walk(v: &Value, out: &mut Vec<Rc<str>>) {
            match v {
                Value::Inline(i) => walk_inline(i, out),
                Value::Block(b) => match &**b {
                    crate::value::Block::Paragraph(i) | crate::value::Block::Line(_, _, i) => walk_inline(i, out),
                },
                _ => {
                    if let Some(xs) = v.as_list() {
                        xs.iter().for_each(|x| walk(x, out));
                    }
                }
            }
        }
        let mut out = vec![];
        for unit in self.units(self.items()) {
            let mut names = vec![];
            if let Some(v) = self.values.get(&unit) {
                walk(v, &mut names);
            }
            out.extend(names.into_iter().map(|n| (n, unit)));
        }
        out
    }

    /// The item holding a unit (itself, or the text it is embedded in).
    pub fn item_of_unit(&self, unit: CellId) -> CellId {
        match self.graph.parent(unit) {
            Some(p) if matches!(self.graph.get(p), Node::TextItem(_)) => p,
            _ => unit,
        }
    }

    fn mark(&mut self, target: NodeId) {
        if target != self.doc
            && self.graph.cell_of(self.doc, target).is_some()
            && let Some(cell) = self.unit_of(target)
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

    /// A mark for [`Engine::merge_undo`]: the undo step being collected (or
    /// the next one, outside a group).
    pub fn undo_mark(&self) -> usize {
        if self.grouping { self.undo.len().saturating_sub(1) } else { self.undo.len() }
    }

    /// Whether there are undo steps from `mark` on.
    pub fn undo_since(&self, mark: usize) -> bool {
        self.undo[mark.min(self.undo.len())..].iter().any(|g| !g.is_empty())
    }

    /// Makes the undo steps from `mark` on (the one being collected
    /// included) a single step. Inside a group, the edits that follow go
    /// to a new step.
    pub fn merge_undo(&mut self, mark: usize) {
        if mark < self.undo.len() {
            let merged: Vec<Edit> = self.undo.drain(mark..).flatten().collect();
            self.undo.push(merged);
        }
        if self.grouping {
            self.undo.push(vec![]);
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
        self.call_reading(f, args).0
    }

    fn call_reading(&self, f: &Value, args: Vec<Value>) -> (Result<Value, String>, Vec<DocRead>) {
        let env = self.env();
        let mut machine = Machine::new(&env, self.limits);
        machine.base_dir = self.base_dir.clone();
        let r = machine.apply(f.clone(), args, None).map_err(|e| e.message);
        (r, machine.doc_reads)
    }

    /// Like [`Engine::call`], but documents the call uses and that are not
    /// loaded yet are loaded (and stay loaded), and the call made again.
    pub fn call_loading(&mut self, f: &Value, args: Vec<Value>) -> Result<Value, String> {
        loop {
            let (r, reads) = self.call_reading(f, args.clone());
            let missing: Vec<ModKey> =
                reads.iter().map(|r| ModKey::File(r.doc.to_path_buf())).filter(|k| !self.modules.contains_key(k)).collect();
            if r.is_ok() || missing.is_empty() {
                return r;
            }
            self.requested.extend(missing);
            self.update();
        }
    }

    /// What evaluations see of the engine: values, types and loaded documents.
    fn env(&self) -> Env<'_> {
        Env { values: &self.values, types: &self.types, tables: &self.tables, modules: &self.modules }
    }

    /// The inputs a cell's evaluation took from loaded documents, as they are
    /// now: what each name means and its value and type.
    fn doc_inputs(&self, reads: &[DocRead]) -> u64 {
        let env = self.env();
        let mut h = FxHasher::default();
        for r in reads {
            match env.doc_lookup(&r.doc, &r.name) {
                DocLookup::NotLoaded => 0u8.hash(&mut h),
                DocLookup::Unreadable(e) => (1u8, e).hash(&mut h),
                DocLookup::Missing => 2u8.hash(&mut h),
                DocLookup::Cell(c) => {
                    let st = self.cells.get(&c);
                    (3u8, c, st.and_then(|s| s.value_fp), st.and_then(|s| s.type_fp)).hash(&mut h);
                }
            }
        }
        h.finish()
    }

    /// Cells of loaded documents a cell's last evaluation used.
    fn doc_deps(&self, cell: CellId) -> Vec<CellId> {
        let env = self.env();
        let reads = self.cells.get(&cell).map_or(&[][..], |s| &s.doc_reads);
        reads
            .iter()
            .filter_map(|r| match env.doc_lookup(&r.doc, &r.name) {
                DocLookup::Cell(c) => Some(c),
                _ => None,
            })
            .collect()
    }

    /// Renders the document with a backend of this document (a function
    /// `List<Content> -> Text`).
    pub fn export(&self, backend: &Value) -> Result<Rc<str>, String> {
        match self.call(backend, vec![self.document.content_value()])? {
            Value::Text(t) => Ok(t.to_rc_str()),
            other => Err(format!("the backend returned {other} instead of text")),
        }
    }

    /// Renders the document with the backend named by `path`, a module path
    /// and a name after a dot (`std/hypertext/render.html`, or
    /// `./backends.latex` for the module `backends.sw` next to the document).
    pub fn export_with(&self, path: &str) -> Result<Rc<str>, String> {
        let dir_len = path.rfind('/').map_or(0, |i| i + 1);
        let (module, name) = path[dir_len..]
            .rsplit_once('.')
            .map(|(m, n)| (&path[..dir_len + m.len()], n))
            .ok_or_else(|| format!("`{path}` is not a module path and a name"))?;
        let src = format!("<pre>\nlet backend_module = import {};\nbackend_module.{name};\n</pre>\n", sw_syntax::escape_str(module));
        let backend = Engine::load_in(&src, self.base_dir.clone()).map_err(|e| format!("`{path}`: {e}"))?;
        let errors = backend.diagnostics();
        if !errors.is_empty() {
            return Err(format!("`{path}`: {}", errors.join("; ")));
        }
        let cell = *backend.items().last().expect("two items");
        let f = backend.cell_value(cell).ok_or_else(|| format!("`{path}` has no value"))?;
        match backend.call(f, vec![self.document.content_value()])? {
            Value::Text(t) => Ok(t.to_rc_str()),
            other => Err(format!("`{path}` returned {other} instead of text")),
        }
    }

    /// The cells whose code is closed (only their result shows): saved with
    /// the document, as `<pre closed>` blocks.
    pub fn closed(&self) -> &[CellId] {
        self.graph.closed(self.doc)
    }

    /// Closes (or opens) the code of a cell, as an edit of the document.
    pub fn set_closed(&mut self, cell: CellId, closed: bool) {
        if self.closed().contains(&cell) != closed {
            let edit = self.graph.set_closed(self.doc, cell, closed);
            self.apply(edit);
        }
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
        self.apply(Edit::Replace { id: self.doc, node: self.graph.with_items(self.doc, items) });
        Ok(n)
    }

    /// Inserts detached items (built with [`Engine::detached`]) at `index`.
    pub fn insert_cells(&mut self, index: usize, cells: &[NodeId]) {
        let mut items = self.items().to_vec();
        let at = index.min(items.len());
        items.splice(at..at, cells.iter().copied());
        self.apply(Edit::Replace { id: self.doc, node: self.graph.with_items(self.doc, items) });
    }

    /// Adds detached nodes to the graph (parsing a template, building new
    /// nodes): they become part of the document only through edits
    /// ([`Engine::apply`]), so `f` must not change existing nodes.
    pub fn detached<R>(&mut self, f: impl FnOnce(&mut Graph) -> R) -> R {
        f(&mut self.graph)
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

    /// The text of a text cell.
    pub fn text_cell(&self, cell: CellId) -> Option<&RichText> {
        match self.graph.try_get(cell)? {
            Node::TextItem(t) => Some(t),
            _ => None,
        }
    }

    /// Removes text cells without any text (except `keep`). Returns them,
    /// with the cell each one followed, for positions to follow.
    pub fn remove_empty_text(&mut self, keep: Option<CellId>) -> Vec<EmptyText> {
        let mut removed = vec![];
        let mut i = 0;
        while i < self.items().len() {
            let cell = self.items()[i];
            match self.text_cell(cell) {
                Some(t) if t.text.is_empty() && t.marks.is_empty() && Some(cell) != keep => {
                    let after = i.checked_sub(1).map(|j| self.items()[j]);
                    let edit = self.graph.remove_item(self.doc, i);
                    self.apply(edit);
                    removed.push(EmptyText { cell, after });
                }
                _ => i += 1,
            }
        }
        removed
    }

    /// Keeps the invariant that no two text cells follow each other: each
    /// one following another is joined to it (on the next line). `keep` is
    /// left alone. Returns the joins, for positions to follow them.
    pub fn merge_adjacent_text(&mut self, keep: Option<CellId>) -> Vec<TextMerge> {
        let mut merges = vec![];
        let mut i = 1;
        while i < self.items().len() {
            let (prev, cur) = (self.items()[i - 1], self.items()[i]);
            let pair = (Some(prev) != keep && Some(cur) != keep)
                .then(|| Some((self.text_cell(prev)?.clone(), self.text_cell(cur)?.clone())))
                .flatten();
            let Some((a, b)) = pair else {
                i += 1;
                continue;
            };
            self.apply(Edit::Replace { id: prev, node: Node::TextItem(a.join(&b)) });
            let edit = self.graph.remove_item(self.doc, i);
            self.apply(edit);
            merges.push(TextMerge { removed: cur, into: prev, offset: a.text.len() + 1 });
        }
        merges
    }

    // ------------------------------------------------------------- queries

    /// Index of a cell of the root document.
    pub fn cell_index(&self, cell: CellId) -> Option<usize> {
        self.items().iter().position(|c| *c == cell)
    }

    /// The module a cell belongs to.
    pub fn cell_module(&self, cell: CellId) -> Option<&ModKey> {
        self.cell_module.get(&cell)
    }

    fn module_doc(&self, key: &ModKey) -> Option<NodeId> {
        match key {
            ModKey::Root => Some(self.doc),
            _ => self.modules.get(key)?.doc,
        }
    }

    fn module_base_dir(&self, key: &ModKey) -> Option<PathBuf> {
        match key {
            ModKey::Root => self.base_dir.clone(),
            ModKey::File(p) => p.parent().map(Path::to_path_buf),
            ModKey::Builtin => None,
        }
    }

    /// Cells of a loaded module, in order.
    pub fn module_items(&self, key: &ModKey) -> &[CellId] {
        self.module_doc(key).map_or(&[], |d| self.graph.items(d))
    }

    /// Whether a module file or a file read by a cell changed on disk since
    /// the last [`Engine::update`] (which would then recompute what depends on it).
    pub fn files_changed(&self) -> bool {
        let module_changed = self.modules.values().any(|m| m.path.as_ref().is_some_and(|p| Stamp::of(p) != m.stamp));
        module_changed || self.cells.values().any(|st| st.file_reads.iter().any(FileRead::changed))
    }

    /// Loaded modules, each after the ones it imports (the root last).
    pub fn modules(&self) -> &[ModKey] {
        &self.module_order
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

    /// The names visible at the top of the document (its definitions and
    /// what it imports, qualified names included), in order, each with how
    /// many arguments it takes when it is a function.
    pub fn scope(&self) -> Vec<(String, Option<usize>)> {
        let Some(table) = self.tables.get(&ModKey::Root) else { return vec![] };
        let fn_arity = |ty: &Ty| match ty {
            Ty::Fn(params, _) => Some(params.len()),
            _ => None,
        };
        let mut out: Vec<(String, Option<usize>)> = table
            .values()
            .filter_map(|(name, entry)| {
                let arity = match entry {
                    GlobalEntry::Def(cell) => match self.types.get(cell).and_then(CellType::scheme) {
                        Some(s) => fn_arity(&s.ty),
                        // Not typed (an error): a function written as one.
                        None => match self.graph.try_get(*cell) {
                            Some(Node::LetItem(b)) => match self.graph.try_get(b.value) {
                                Some(Node::Fn(params, _)) => Some(params.len()),
                                _ => None,
                            },
                            _ => None,
                        },
                    },
                    GlobalEntry::Ctor(c, _) => (c.arity > 0).then_some(c.arity),
                    GlobalEntry::Builtin(b) => fn_arity(&b.scheme().ty),
                    GlobalEntry::Ambiguous(_) => return None,
                };
                Some((name.clone(), arity))
            })
            .collect();
        out.sort();
        out
    }

    /// Human readable diagnostic, with the offending code.
    pub fn format_diagnostic(&self, cell: CellId, d: &Diagnostic) -> String {
        let module = self.cell_module.get(&cell).cloned().unwrap_or(ModKey::Root);
        let item = self.item_of_unit(cell);
        let index = self.module_items(&module).iter().position(|c| *c == item).map_or("?".into(), |i| i.to_string());
        let mut s = match module {
            ModKey::Root => format!("cell {index}: {}", d.message),
            m => format!("{m}: cell {index}: {}", d.message),
        };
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

    /// All diagnostics: the root document's, in order, then the imported
    /// modules' (with errors reading or parsing them).
    pub fn diagnostics(&self) -> Vec<String> {
        let cells = |items: &[CellId]| -> Vec<String> {
            items.iter().flat_map(|&c| self.cell_errors(c).iter().map(move |d| self.format_diagnostic(c, d))).collect()
        };
        let mut out = cells(&self.units(self.items()));
        for key in self.module_order.iter().filter(|k| **k != ModKey::Root) {
            if let Some(e) = self.modules.get(key).and_then(|m| m.error.as_ref()) {
                out.push(format!("{key}: {e}"));
            }
            out.extend(cells(&self.units(self.module_items(key))));
        }
        out
    }

    // -------------------------------------------------------------- update

    /// Brings every cell up to date and rebuilds the document.
    ///
    /// An evaluation can use documents that are not loaded yet, or
    /// definitions of loaded documents that are evaluated after it: those
    /// documents are then loaded, and what used them evaluated again, a few
    /// times at most.
    pub fn update(&mut self) -> &Stats {
        let mut stats = Stats::default();
        for _ in 0..8 {
            self.update_once();
            let round = std::mem::take(&mut self.stats);
            stats.resolved.extend(round.resolved);
            stats.typechecked.extend(round.typechecked);
            stats.evaluated.extend(round.evaluated);
            stats.expansions += round.expansions;
            if !self.needs_another_round() {
                break;
            }
        }
        self.stats = stats;
        &self.stats
    }

    /// Whether a cell used a document that is not loaded, or definitions
    /// that changed since it used them.
    fn needs_another_round(&self) -> bool {
        self.cells.values().any(|st| {
            !st.doc_reads.is_empty()
                && (st.doc_reads.iter().any(|r| !self.modules.contains_key(&ModKey::File(r.doc.to_path_buf())))
                    || self.doc_inputs(&st.doc_reads) != st.doc_fp)
        })
    }

    fn update_once(&mut self) {
        let mut stats = Stats::default();
        self.sync_modules();
        self.tables = self.build_tables();
        let tables = &self.tables;
        let mut cell_module = FxHashMap::default();
        let mut items = vec![];
        for key in &self.module_order {
            for cell in self.units(self.module_items(key)) {
                cell_module.insert(cell, key.clone());
                items.push(cell);
            }
        }
        self.cell_module = cell_module;
        let live: FxHashSet<CellId> = items.iter().copied().collect();
        self.cells.retain(|c, _| live.contains(c));
        self.types.retain(|c, _| live.contains(c));
        self.values.retain(|c, _| live.contains(c));

        // ---- resolve
        for &cell in &items {
            let is_new = !self.cells.contains_key(&cell);
            let st = self.cells.entry(cell).or_default();
            if is_new || self.dirty.contains(&cell) {
                st.code_fp = hash(&sw_syntax::print_node(&self.graph, cell));
            }
            let table = &tables[&self.cell_module[&cell]];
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

        let (mut order, cyclic) = self.topological_order(&items, false);
        // Uses of loaded documents order evaluations too, unless they make a
        // cycle (they are only those of the last evaluations).
        if items.iter().any(|c| !self.cells[c].doc_reads.is_empty()) {
            let (with_docs, cyclic_docs) = self.topological_order(&items, true);
            if cyclic_docs.len() == cyclic.len() {
                order = with_docs;
            }
        }

        // ---- type check
        for &cell in &order {
            let st = self.cells.get_mut(&cell).unwrap();
            let r = st.resolved.as_ref().unwrap();
            st.errors = r.errors.clone();
            for m in self.meta_errors.get(&cell).into_iter().flatten() {
                st.errors.push(Diagnostic { node: Some(cell), message: m.clone() });
            }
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
            // Failed checks are retried: their errors are not cached. So are
            // checks that did not type the uses of loaded documents (the
            // same code resolved again).
            let fields_typed = st.resolved.as_ref().unwrap().fields.iter().all(|f| f.borrow().is_some());
            if st.type_inputs.as_ref() == Some(&inputs) && st.type_fp.is_some() && fields_typed {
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
            let deps_fp = inputs;
            let inputs = (hash(&(st.resolved_fp, self.doc_inputs(&st.doc_reads))), deps_fp.clone());
            // Failed evaluations are retried: their errors are not cached.
            if st.value_inputs.as_ref() == Some(&inputs) && st.value_fp.is_some() && !st.file_reads.iter().any(FileRead::changed)
            {
                continue;
            }
            stats.evaluated.push(cell);
            let env = self.env();
            let mut machine = Machine::new(&env, self.limits);
            machine.base_dir = self.module_base_dir(&self.cell_module[&cell]);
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
            let opaque_fp = hash(&(&inputs, &machine.reads));
            let reads = std::mem::take(&mut machine.reads);
            let doc_reads = std::mem::take(&mut machine.doc_reads);
            // Inputs as this evaluation used them.
            let doc_fp = self.doc_inputs(&doc_reads);
            let resolved_fp = self.cells[&cell].resolved_fp;
            let inputs = (hash(&(resolved_fp, doc_fp)), deps_fp);
            let st = self.cells.get_mut(&cell).unwrap();
            st.file_reads = reads;
            st.doc_reads = doc_reads;
            st.doc_fp = doc_fp;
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
        self.document = self.build_document();
        self.stats = stats;
    }

    fn blocked_message(&self, dep: CellId) -> String {
        match self.cell_name(dep) {
            Some(n) => format!("depends on `{n}`, which has errors"),
            None => "depends on a cell with errors".into(),
        }
    }

    /// Dependencies first. Cells on a cycle are returned too, flagged.
    /// With `docs`, the definitions of loaded documents a cell used last
    /// time also come before it.
    fn topological_order(&self, items: &[CellId], docs: bool) -> (Vec<CellId>, FxHashSet<CellId>) {
        let live: FxHashSet<CellId> = if docs { items.iter().copied().collect() } else { FxHashSet::default() };
        let all_deps: FxHashMap<CellId, BTreeSet<CellId>> = items
            .iter()
            .map(|c| {
                let mut ds = self.cells[c].resolved.as_ref().unwrap().deps.clone();
                if docs {
                    ds.extend(self.doc_deps(*c).into_iter().filter(|d| d != c && live.contains(d)));
                }
                (*c, ds)
            })
            .collect();
        let deps = |c: &CellId| -> &BTreeSet<CellId> { &all_deps[c] };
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

    fn build_document(&self) -> Document {
        let mut b = DocumentBuilder::default();
        let mut expanded: FxHashSet<ModKey> = FxHashSet::default();
        for implicit in self.imports.get(&ModKey::Root).into_iter().flatten().filter(|i| i.cell.is_none()) {
            self.module_items_into(&mut b, &implicit.key, &mut expanded);
        }
        let editor_handlers = b.end_implicit();
        for &cell in self.items() {
            if let Node::TextItem(t) = self.graph.get(cell) {
                crate::document::add_text(&mut b, t, cell, &|e| self.embed_content(e));
                continue;
            }
            let errors = self.cell_errors(cell);
            if !errors.is_empty() {
                let text = errors.iter().map(|d| self.format_diagnostic(cell, d)).collect::<Vec<_>>().join("; ");
                b.other(DocBlock::Error(text));
                for item in &self.cells[&cell].last_items {
                    b.item(item);
                }
            }
            if let Node::ImportItem(_) = self.graph.get(cell) {
                let import = self.imports.get(&ModKey::Root).into_iter().flatten().find(|i| i.cell == Some(cell));
                if let Some(i) = import {
                    self.module_items_into(&mut b, &i.key, &mut expanded);
                }
                continue;
            }
            if !errors.is_empty() {
                continue;
            }
            let Some(CellIr::Expr(_)) = self.cells[&cell].resolved.as_ref().map(|r| &r.ir) else { continue };
            let (Some(v), Some(t)) = (self.values.get(&cell), self.types.get(&cell)) else { continue };
            if !emit(&mut b, v) {
                b.other(DocBlock::Output { value: v.to_string(), ty: t.to_string() });
            }
        }
        b.move_handlers_to_end(editor_handlers);
        b.finish()
    }

    /// What code embedded in text shows: its value, or its errors.
    fn embed_content(&self, unit: CellId) -> crate::document::Embedded {
        use crate::document::Embedded;
        let errors = self.cell_errors(unit);
        if !errors.is_empty() {
            let text = errors.iter().map(|d| self.format_diagnostic(unit, d)).collect::<Vec<_>>().join("; ");
            return Embedded::Error(text, self.cells.get(&unit).map(|s| s.last_items.clone()).unwrap_or_default());
        }
        match (self.values.get(&unit), self.types.get(&unit)) {
            (Some(v), Some(t)) => Embedded::Value(v.clone(), t.to_string()),
            _ => Embedded::Error("not evaluated".into(), vec![]),
        }
    }

    /// Adds the interface items (keys, buttons, handlers) of an imported
    /// module, and of the modules it imports, each module once; and an error
    /// block for its cells with errors.
    fn module_items_into(&self, b: &mut DocumentBuilder, key: &ModKey, expanded: &mut FxHashSet<ModKey>) {
        if *key == ModKey::Root || !expanded.insert(key.clone()) {
            return;
        }
        let imports = self.imports.get(key).map_or(&[][..], |v| v.as_slice());
        if let Some(prelude) = imports.iter().find(|i| i.cell.is_none()) {
            self.module_items_into(b, &prelude.key, expanded);
        }
        let mut errors = vec![];
        for cell in self.units(self.module_items(key)) {
            if let Some(i) = imports.iter().find(|i| i.cell == Some(cell)) {
                self.module_items_into(b, &i.key, expanded);
            }
            let cell_errors = self.cell_errors(cell);
            if !cell_errors.is_empty() {
                errors.extend(cell_errors.iter().map(|d| self.format_diagnostic(cell, d)));
                self.cells[&cell].last_items.iter().for_each(|i| b.item(i));
                continue;
            }
            let Some(CellIr::Expr(_)) = self.cells.get(&cell).and_then(|s| s.resolved.as_ref()).map(|r| &r.ir) else { continue };
            if let Some(v) = self.values.get(&cell) {
                items_of(v).iter().for_each(|i| b.item(i));
            }
        }
        if !errors.is_empty() {
            b.other(DocBlock::Error(errors.join("; ")));
        }
    }

    // ------------------------------------------------------------- modules

    /// Loads the modules the document imports (transitively), reloads those
    /// whose files changed, forgets those no longer imported, and orders them.
    fn sync_modules(&mut self) {
        self.meta_errors.clear();
        self.imports.clear();
        // Loaded documents: those whose definitions cells use.
        let loaded: BTreeSet<ModKey> = self
            .cells
            .values()
            .flat_map(|st| st.doc_reads.iter().map(|r| ModKey::File(r.doc.to_path_buf())))
            .chain(self.requested.iter().cloned())
            .collect();
        // The prelude and the editor are imported implicitly: load them too.
        let mut queue = vec![ModKey::Root, module::prelude(), module::editor()];
        queue.extend(loaded.iter().cloned());
        let mut seen: FxHashSet<ModKey> = queue.iter().cloned().collect();
        while let Some(key) = queue.pop() {
            if key != ModKey::Root && key != ModKey::Builtin {
                self.load_module(&key);
            }
            let Some(doc) = self.module_doc(&key) else { continue };
            let base = self.module_base_dir(&key);
            let mut imports = vec![];
            for &cell in self.graph.items(doc) {
                let Node::ImportItem(i) = self.graph.get(cell) else { continue };
                let name = i.name.clone().filter(|n| !n.is_empty());
                if let Some(n) = &name
                    && imports.iter().any(|m: &ModImport| m.qualifier.as_ref() == Some(n))
                {
                    self.meta_errors.entry(cell).or_default().push(format!("`{n}` already names a module"));
                    continue;
                }
                imports.push(ModImport { cell: Some(cell), key: module::key_of(&i.path, base.as_deref()), qualifier: name, editor: false });
            }
            for i in &imports {
                if seen.insert(i.key.clone()) {
                    queue.push(i.key.clone());
                }
            }
            self.imports.insert(key, imports);
        }
        // Every module sees the prelude, except the prelude itself and the
        // modules it is built from (which import `builtin` themselves).
        let mut base: FxHashSet<ModKey> = FxHashSet::default();
        let mut stack = vec![module::prelude()];
        while let Some(k) = stack.pop() {
            if base.insert(k.clone()) {
                stack.extend(self.imports.get(&k).into_iter().flatten().map(|i| i.key.clone()));
            }
        }
        for (key, imports) in self.imports.iter_mut() {
            if *key == ModKey::Root {
                // The document being edited gets the editor's keys and handlers.
                imports.insert(0, ModImport { cell: None, key: module::editor(), qualifier: None, editor: true });
            }
            if !base.contains(key) {
                imports.insert(0, ModImport { cell: None, key: module::prelude(), qualifier: None, editor: false });
            }
        }
        self.modules.retain(|k, _| seen.contains(k));

        // Errors of imported modules go on the import items; cycles are cut.
        let mut cut: FxHashSet<CellId> = FxHashSet::default();
        let mut order = vec![];
        let mut state: FxHashMap<ModKey, bool> = FxHashMap::default(); // false: in progress
        for key in loaded {
            if !state.contains_key(&key) {
                self.visit_module(key, &mut state, &mut order, &mut cut);
            }
        }
        self.visit_module(ModKey::Root, &mut state, &mut order, &mut cut);
        for (key, imports) in &self.imports {
            for i in imports {
                let Some(cell) = i.cell else { continue };
                if cut.contains(&cell) {
                    let msg = format!("importing {} from {key} makes a cycle of imports", i.key);
                    self.meta_errors.entry(cell).or_default().push(msg);
                } else if let Some(e) = self.modules.get(&i.key).and_then(|m| m.error.as_ref()) {
                    self.meta_errors.entry(cell).or_default().push(e.clone());
                }
            }
        }
        for imports in self.imports.values_mut() {
            imports.retain(|i| i.cell.is_none_or(|c| !cut.contains(&c)));
        }
        self.module_order = order;
    }

    /// Depth-first post-order over imports; import items closing a cycle go to `cut`.
    fn visit_module(
        &self,
        key: ModKey,
        state: &mut FxHashMap<ModKey, bool>,
        order: &mut Vec<ModKey>,
        cut: &mut FxHashSet<CellId>,
    ) {
        state.insert(key.clone(), false);
        for i in self.imports.get(&key).into_iter().flatten() {
            match state.get(&i.key) {
                Some(true) => {}
                Some(false) => {
                    cut.extend(i.cell);
                }
                None => self.visit_module(i.key.clone(), state, order, cut),
            }
        }
        state.insert(key.clone(), true);
        order.push(key);
    }

    /// Loads a module, or reloads it when its file changed.
    fn load_module(&mut self, key: &ModKey) {
        if let Some(m) = self.modules.get(key) {
            let changed = m.path.as_ref().is_some_and(|p| Stamp::of(p) != m.stamp);
            if !changed {
                return;
            }
        }
        let (doc, path, stamp, error) = match module::source(key) {
            Ok(src) => {
                let stamp = Stamp::of(&src.path);
                match sw_syntax::parse_document(&mut self.graph, &src.text) {
                    Ok(doc) => (Some(doc), Some(src.path), stamp, None),
                    Err(e) => (None, Some(src.path), stamp, Some(format!("{key}:{e}"))),
                }
            }
            Err(e) => (None, None, None, Some(e)),
        };
        let old = self.modules.get(key).and_then(|m| m.doc);
        // A module that stops parsing keeps its last version.
        let doc = doc.or(old);
        let path = path.or_else(|| match key {
            ModKey::File(p) => Some(p.clone()),
            _ => None,
        });
        self.modules.insert(key.clone(), Module { doc, path, stamp, error });
    }

    /// The name tables of all live modules.
    fn build_tables(&mut self) -> FxHashMap<ModKey, GlobalTable> {
        let builtin = Exports::builtin();
        let empty = Exports::default();
        let mut tables: FxHashMap<ModKey, GlobalTable> = FxHashMap::default();
        for key in self.module_order.clone() {
            if key == ModKey::Builtin {
                continue;
            }
            let imports = self.imports.get(&key).map_or(&[][..], |v| v.as_slice());
            let specs: Vec<ImportSpec> = imports
                .iter()
                .filter(|i| !i.editor)
                .map(|i| ImportSpec {
                    cell: i.cell,
                    module: i.key.to_string(),
                    qualifier: i.qualifier.clone(),
                    names: None,
                    exports: match &i.key {
                        ModKey::Builtin => &builtin,
                        k => tables.get(k).map_or(&empty, |t| &t.exports),
                    },
                })
                .collect();
            let table = GlobalTable::build(&self.graph, self.module_items(&key), &specs);
            for (cell, e) in &table.import_errors {
                self.meta_errors.entry(*cell).or_default().push(e.clone());
            }
            tables.insert(key, table);
        }
        tables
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
