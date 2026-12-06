//! Name resolution and staging checks: graph of one cell → [`CellIr`].

use std::collections::BTreeSet;
use std::rc::Rc;

use rustc_hash::FxHashMap;
use sw_graph::{Binding, Graph, Node, NodeId};

use crate::Diagnostic;
use crate::builtins::Builtin;
use crate::ir::{CellId, CellIr, CtorRef, Expr, FieldTy, LetExpr, Lit, Pat, TyAnn, TyCon, Var, VarId};

/// What a top-level value name refers to.
#[derive(Clone, PartialEq, Debug)]
pub enum GlobalEntry {
    Def(CellId),
    Ctor(CtorRef, CellId),
    /// A function of the `builtin` module.
    Builtin(Builtin),
    /// Several imports give this name (the message names them).
    Ambiguous(String),
}

/// The names a module defines, seen by the modules importing it.
#[derive(Default, Debug)]
pub struct Exports {
    pub values: FxHashMap<String, GlobalEntry>,
    pub types: FxHashMap<String, (CellId, usize)>,
    /// Constructors of each exported type (imported with the type's name).
    pub ctors: FxHashMap<String, Vec<String>>,
}

impl Exports {
    /// The virtual `builtin` module: every builtin function.
    pub fn builtin() -> Exports {
        Exports {
            values: Builtin::ALL.iter().map(|b| (b.name().to_string(), GlobalEntry::Builtin(*b))).collect(),
            ..Exports::default()
        }
    }
}

/// An import as seen by name resolution.
pub struct ImportSpec<'a> {
    /// The import item (`None`: the implicit prelude).
    pub cell: Option<CellId>,
    /// Module name, for messages.
    pub module: String,
    /// Prefix of qualified names (`None`: no qualified names).
    pub qualifier: Option<String>,
    /// Names brought in unqualified; `None` with `cell: None` means all.
    pub names: Option<Vec<String>>,
    pub exports: &'a Exports,
}

/// Names visible at the top level of a module: its own definitions over
/// the names it imports.
#[derive(Default, Debug)]
pub struct GlobalTable {
    values: FxHashMap<String, GlobalEntry>,
    types: FxHashMap<String, (CellId, usize)>,
    /// What names meant without the module's own definitions (seen by a
    /// non-recursive definition referring to its own name).
    outer: FxHashMap<String, GlobalEntry>,
    /// Cells defining a name already defined by an earlier cell.
    pub duplicates: FxHashMap<CellId, String>,
    /// Problems of import items (names a module does not define).
    pub import_errors: Vec<(CellId, String)>,
    pub exports: Exports,
}

impl GlobalTable {
    pub fn build(g: &Graph, items: &[CellId], imports: &[ImportSpec]) -> GlobalTable {
        let mut t = GlobalTable::default();
        let ex = &mut t.exports;
        for &cell in items {
            match g.get(cell) {
                // A definition still without a name defines nothing.
                Node::LetItem(b) if b.name.is_empty() => {}
                Node::LetItem(b) => {
                    if ex.values.contains_key(&b.name) {
                        t.duplicates.insert(cell, b.name.clone());
                    } else {
                        ex.values.insert(b.name.clone(), GlobalEntry::Def(cell));
                    }
                }
                Node::TypeItem(d) => {
                    let clash = ex.types.contains_key(&d.name) || d.ctors.iter().any(|c| ex.values.contains_key(&c.name));
                    if clash {
                        t.duplicates.insert(cell, d.name.clone());
                        continue;
                    }
                    ex.types.insert(d.name.clone(), (cell, d.params.len()));
                    ex.ctors.insert(d.name.clone(), d.ctors.iter().map(|c| c.name.clone()).collect());
                    let ty = TyCon::User(cell, d.name.as_str().into());
                    for (tag, c) in d.ctors.iter().enumerate() {
                        let r = CtorRef { ty: ty.clone(), tag: tag as u32, name: c.name.as_str().into(), arity: c.fields.len() };
                        ex.values.insert(c.name.clone(), GlobalEntry::Ctor(r, cell));
                    }
                }
                _ => {}
            }
        }

        // The prelude first, then explicit imports over it.
        let mut outer_values: FxHashMap<String, (GlobalEntry, Option<String>)> = FxHashMap::default();
        let mut outer_types: FxHashMap<String, (CellId, usize)> = FxHashMap::default();
        let mut qualified_values = vec![];
        let mut qualified_types = vec![];
        for imp in imports.iter().filter(|i| i.cell.is_none()).chain(imports.iter().filter(|i| i.cell.is_some())) {
            if let Some(q) = &imp.qualifier {
                qualified_values.extend(imp.exports.values.iter().map(|(n, e)| (format!("{q}.{n}"), e.clone())));
                qualified_types.extend(imp.exports.types.iter().map(|(n, e)| (format!("{q}.{n}"), *e)));
            }
            let explicit = imp.cell.is_some();
            let names: Vec<String> = match (&imp.names, explicit) {
                (Some(ns), _) => ns.clone(),
                (None, false) => imp.exports.values.keys().chain(imp.exports.types.keys()).cloned().collect(),
                (None, true) => vec![],
            };
            for name in names {
                let mut found = false;
                let mut values = vec![];
                if let Some(e) = imp.exports.values.get(&name) {
                    values.push((name.clone(), e.clone()));
                }
                if let Some(ty) = imp.exports.types.get(&name) {
                    found = true;
                    if outer_types.get(&name).is_none() || explicit {
                        outer_types.insert(name.clone(), *ty);
                    }
                    if explicit {
                        for c in imp.exports.ctors.get(&name).into_iter().flatten() {
                            values.extend(imp.exports.values.get(c).map(|e| (c.clone(), e.clone())));
                        }
                    }
                }
                found |= !values.is_empty();
                if !found {
                    if let Some(cell) = imp.cell {
                        t.import_errors.push((cell, format!("module `{}` does not define `{name}`", imp.module)));
                    }
                    continue;
                }
                for (n, e) in values {
                    let source = explicit.then(|| imp.module.clone());
                    match outer_values.get(&n) {
                        Some((prev, Some(m))) if explicit && *prev != e && *m != imp.module => {
                            let msg = format!("`{n}` is imported from both `{m}` and `{}`", imp.module);
                            outer_values.insert(n, (GlobalEntry::Ambiguous(msg), source));
                        }
                        Some((_, Some(_))) if !explicit => {}
                        _ => {
                            outer_values.insert(n, (e, source));
                        }
                    }
                }
            }
        }
        t.outer = outer_values.into_iter().map(|(n, (e, _))| (n, e)).collect();
        t.values = t.outer.clone();
        t.values.extend(qualified_values);
        t.values.extend(t.exports.values.iter().map(|(n, e)| (n.clone(), e.clone())));
        t.types = outer_types;
        t.types.extend(qualified_types);
        t.types.extend(t.exports.types.iter().map(|(n, e)| (n.clone(), *e)));
        t
    }

    /// Every value name visible (qualified ones included).
    pub fn values(&self) -> impl Iterator<Item = (&String, &GlobalEntry)> {
        self.values.iter()
    }

    pub fn value(&self, name: &str) -> Option<&GlobalEntry> {
        self.values.get(name)
    }

    pub fn ty(&self, name: &str) -> Option<&(CellId, usize)> {
        self.types.get(name)
    }

    /// Whether a recorded lookup still gives the same answer.
    pub fn agrees(&self, l: &Lookup) -> bool {
        match l {
            Lookup::Value(name, found) => self.values.get(name) == found.as_ref(),
            Lookup::Outer(name, found) => self.outer.get(name) == found.as_ref(),
            Lookup::Type(name, found) => self.types.get(name) == found.as_ref(),
        }
    }
}

/// A lookup in the [`GlobalTable`] made while resolving a cell. If the table
/// gives a different answer later, the cell must be resolved again.
#[derive(Clone, PartialEq, Debug)]
pub enum Lookup {
    Value(String, Option<GlobalEntry>),
    /// A lookup ignoring the module's own definitions.
    Outer(String, Option<GlobalEntry>),
    Type(String, Option<(CellId, usize)>),
}

#[derive(Debug)]
pub struct Resolved {
    pub ir: CellIr,
    /// Cells this cell refers to (never itself).
    pub deps: BTreeSet<CellId>,
    pub lookups: Vec<Lookup>,
    pub errors: Vec<Diagnostic>,
    /// Uses of loaded documents' definitions (typed by the type checker).
    pub fields: Vec<FieldTy>,
}

struct Resolver<'a> {
    g: &'a Graph,
    table: &'a GlobalTable,
    cell: CellId,
    /// Name of the definition being resolved and whether it may refer to itself.
    self_def: Option<(String, bool)>,
    scope: Vec<(String, Var)>,
    next_var: u32,
    stage: i32,
    deps: BTreeSet<CellId>,
    lookups: Vec<Lookup>,
    errors: Vec<Diagnostic>,
    fields: Vec<FieldTy>,
}

pub fn resolve_cell(g: &Graph, table: &GlobalTable, cell: CellId) -> Resolved {
    let mut r = Resolver {
        g,
        table,
        cell,
        self_def: None,
        scope: vec![],
        next_var: 0,
        stage: 0,
        deps: BTreeSet::new(),
        lookups: vec![],
        errors: vec![],
        fields: vec![],
    };
    if let Some(name) = table.duplicates.get(&cell) {
        r.error(Some(cell), format!("`{name}` is already defined"));
    }
    let ir = match g.get(cell) {
        Node::LetItem(b) => {
            let is_fn = matches!(g.get(b.value), Node::Fn(..));
            if b.rec && !is_fn {
                r.error(Some(b.value), "`let rec` must define a function".to_string());
            }
            r.self_def = Some((b.name.clone(), b.rec && is_fn));
            r.check_name(cell, &b.name);
            let ann = b.ann.map(|t| r.ty(t, None));
            let value = r.expr(b.value);
            CellIr::Def { name: b.name.as_str().into(), rec: b.rec, ann, value }
        }
        Node::TypeItem(d) => {
            let params: Vec<Rc<str>> = d.params.iter().map(|p| p.as_str().into()).collect();
            for (i, p) in params.iter().enumerate() {
                if params[..i].contains(p) {
                    r.error(Some(cell), format!("duplicate type parameter `{p}`"));
                }
            }
            let ctors = d
                .ctors
                .iter()
                .map(|c| {
                    let fields = c.fields.iter().map(|&f| r.ty(f, Some((&d.name, d.params.len(), &params)))).collect();
                    (c.name.as_str().into(), fields)
                })
                .collect();
            CellIr::TypeDef { name: d.name.as_str().into(), params, ctors }
        }
        Node::ExprItem(e) => CellIr::Expr(r.expr(*e)),
        // Handled by the engine when it loads modules.
        Node::ImportItem(_) | Node::DirectiveItem(_) => CellIr::Expr(Expr::Lit(Lit::Unit, Some(cell))),
        // Code embedded in text: an expression.
        other if !other.is_item() => CellIr::Expr(r.expr(cell)),
        other => panic!("not code: {other:?}"),
    };
    Resolved { ir, deps: r.deps, lookups: r.lookups, errors: r.errors, fields: r.fields }
}

impl Resolver<'_> {
    fn error(&mut self, node: Option<NodeId>, message: String) {
        self.errors.push(Diagnostic { node, message });
    }

    /// A binder still without a name (a hole) is an error of its node.
    fn check_name(&mut self, owner: NodeId, name: &str) {
        if name.is_empty() {
            self.error(Some(owner), "a name is still to be given here (`?`)".into());
        }
    }

    fn hole(&mut self, id: NodeId) {
        self.error(Some(id), "this hole (`?`) is still to be filled".into());
    }

    fn bind(&mut self, name: &str) -> Var {
        let v = Var { id: VarId(self.next_var), name: name.into(), stage: self.stage };
        self.next_var += 1;
        self.scope.push((name.to_string(), v.clone()));
        v
    }

    fn lookup_value(&mut self, name: &str) -> Option<GlobalEntry> {
        let found = self.table.value(name).cloned();
        self.lookups.push(Lookup::Value(name.to_string(), found.clone()));
        found
    }

    /// `d.a.b`: the definitions of a loaded document `d` (a value of type
    /// `Doc`, local or global), when `d` is not a module bound by an import.
    fn field_chain(&mut self, id: NodeId, name: &str) -> Option<Expr> {
        let (head, rest) = name.split_once('.')?;
        let local = self.scope.iter().any(|(n, _)| n == head);
        if !local {
            if self.lookup_value(name).is_some() {
                return None;
            }
            if !matches!(self.lookup_value(head), Some(GlobalEntry::Def(_))) {
                return None;
            }
        }
        let span = Some(id);
        let mut e = self.var(id, head);
        for field in rest.split('.') {
            if field.starts_with(|c: char| c.is_ascii_uppercase()) {
                self.error(span, format!("`{field}`: only the values of a loaded document can be used, not its types or constructors"));
                return Some(Expr::Lit(Lit::Unit, span));
            }
            let slot = FieldTy::default();
            self.fields.push(slot.clone());
            e = Expr::Field(Box::new(e), field.into(), slot, span);
        }
        Some(e)
    }

    fn var(&mut self, id: NodeId, name: &str) -> Expr {
        let span = Some(id);
        if let Some(e) = self.field_chain(id, name) {
            return e;
        }
        if let Some((_, v)) = self.scope.iter().rev().find(|(n, _)| n == name) {
            let v = v.clone();
            if v.stage > self.stage {
                self.error(
                    span,
                    format!(
                        "`{name}` is bound at stage {} and cannot be used at stage {} (a splice runs before its surrounding code exists)",
                        v.stage, self.stage
                    ),
                );
            }
            return Expr::Local(v, span);
        }
        let mut entry = self.lookup_value(name);
        if let Some(GlobalEntry::Def(c)) = &entry
            && *c == self.cell
        {
            let (_, may_recurse) = self.self_def.clone().expect("self reference outside a definition");
            if !may_recurse {
                // A non-recursive definition sees what the name meant before
                // it (an imported definition or builtin).
                let outer = self.table.outer.get(name).cloned();
                self.lookups.push(Lookup::Outer(name.to_string(), outer.clone()));
                if outer.is_none() {
                    self.error(span, format!("`{name}` refers to itself; use `let rec` to define a recursive function"));
                    return Expr::Lit(Lit::Unit, span);
                }
                entry = outer;
            } else if self.stage < 0 {
                self.error(span, format!("`{name}` cannot be used inside its own compile-time splice"));
            } else {
                return Expr::Global(*c, name.into(), span);
            }
        }
        match entry {
            Some(GlobalEntry::Def(c)) => {
                self.deps.insert(c);
                Expr::Global(c, name.into(), span)
            }
            Some(GlobalEntry::Ctor(r, c)) => {
                self.deps.insert(c);
                Expr::Ctor(r, span)
            }
            Some(GlobalEntry::Builtin(b)) => Expr::Builtin(b, span),
            Some(GlobalEntry::Ambiguous(msg)) => {
                self.error(span, msg);
                Expr::Lit(Lit::Unit, span)
            }
            None => {
                if let Some(c) = CtorRef::builtin(name) {
                    Expr::Ctor(c, span)
                } else {
                    self.error(span, format!("unbound name `{name}`"));
                    Expr::Lit(Lit::Unit, span)
                }
            }
        }
    }

    fn ctor(&mut self, id: NodeId, name: &str) -> Option<CtorRef> {
        match self.lookup_value(name) {
            Some(GlobalEntry::Ctor(r, c)) => {
                self.deps.insert(c);
                Some(r)
            }
            _ => match CtorRef::builtin(name) {
                Some(r) => Some(r),
                None => {
                    self.error(Some(id), format!("unknown constructor `{name}`"));
                    None
                }
            },
        }
    }

    fn binding_value(&mut self, owner: NodeId, b: &Binding) -> (Var, Option<TyAnn>, Expr) {
        self.check_name(owner, &b.name);
        let ann = b.ann.map(|t| self.ty(t, None));
        if b.rec {
            if !matches!(self.g.get(b.value), Node::Fn(..)) {
                self.error(Some(b.value), "`let rec` must define a function".to_string());
            }
            let v = self.bind(&b.name);
            (v, ann, self.expr(b.value))
        } else {
            let value = self.expr(b.value);
            (self.bind(&b.name), ann, value)
        }
    }

    fn expr(&mut self, id: NodeId) -> Expr {
        let span = Some(id);
        let mark = self.scope.len();
        let e = match self.g.get(id) {
            Node::Int(i) => Expr::Lit(Lit::Int(*i), span),
            Node::Str(s) => Expr::Lit(Lit::Str(s.as_str().into()), span),
            Node::Bool(b) => Expr::Lit(Lit::Bool(*b), span),
            Node::Unit => Expr::Lit(Lit::Unit, span),
            Node::Prose(p) => Expr::Lit(Lit::Prose(p.as_str().into()), span),
            Node::Var(name) => self.var(id, name),
            Node::Hole => {
                self.hole(id);
                Expr::Lit(Lit::Unit, span)
            }
            Node::Call(f, args) => {
                let f = self.expr(*f);
                let args = args.iter().map(|&a| self.expr(a)).collect();
                Expr::Call(Box::new(f), args, span)
            }
            Node::Fn(params, body) => {
                let mut vars = vec![];
                for (i, p) in params.iter().enumerate() {
                    self.check_name(id, &p.name);
                    if !p.name.is_empty() && params[..i].iter().any(|q| q.name == p.name) {
                        self.error(span, format!("duplicate parameter `{}`", p.name));
                    }
                    let ann = p.ann.map(|t| self.ty(t, None));
                    vars.push((self.bind(&p.name), ann));
                }
                let body = self.expr(*body);
                Expr::Fn(vars, Box::new(body), span)
            }
            Node::LetIn(b, body) => {
                let (var, ann, value) = self.binding_value(id, b);
                let body = self.expr(*body);
                Expr::Let(Box::new(LetExpr { var, rec: b.rec, ann, value, body }), span)
            }
            Node::If(c, t, e) => {
                let (c, t, e) = (self.expr(*c), self.expr(*t), self.expr(*e));
                Expr::If(Box::new(c), Box::new(t), Box::new(e), span)
            }
            Node::Match(s, arms) => {
                let s = self.expr(*s);
                let arms = arms
                    .iter()
                    .map(|a| {
                        let m = self.scope.len();
                        let p = self.pat(a.pat);
                        let mut vars = vec![];
                        p.vars(&mut vars);
                        for (i, v) in vars.iter().enumerate() {
                            if vars[..i].iter().any(|w| w.name == v.name) {
                                self.error(Some(a.pat), format!("`{}` is bound twice in this pattern", v.name));
                            }
                        }
                        let body = self.expr(a.body);
                        self.scope.truncate(m);
                        (p, body)
                    })
                    .collect();
                Expr::Match(Box::new(s), arms, span)
            }
            Node::Binary(op, l, r) => {
                let (l, r) = (self.expr(*l), self.expr(*r));
                Expr::Binary(*op, Box::new(l), Box::new(r), span)
            }
            Node::Unary(op, e) => Expr::Unary(*op, Box::new(self.expr(*e)), span),
            Node::Tuple(xs) => Expr::Tuple(xs.iter().map(|&x| self.expr(x)).collect(), span),
            Node::List(xs) => Expr::List(xs.iter().map(|&x| self.expr(x)).collect(), span),
            Node::Quote(e) => {
                self.stage += 1;
                let e = self.expr(*e);
                self.stage -= 1;
                Expr::Quote(Box::new(e), span)
            }
            Node::Splice(e) => {
                if self.stage <= -1 {
                    self.error(span, "`splice` must be inside a `quote` here (it would run before compile time)".into());
                }
                self.stage -= 1;
                let e = self.expr(*e);
                self.stage += 1;
                Expr::Splice(Box::new(e), span)
            }
            other => panic!("not an expression: {other:?}"),
        };
        self.scope.truncate(mark);
        e
    }

    fn pat(&mut self, id: NodeId) -> Pat {
        match self.g.get(id) {
            Node::PWild => Pat::Wild,
            Node::Hole => {
                self.hole(id);
                Pat::Wild
            }
            Node::PVar(name) => Pat::Var(self.bind(name)),
            Node::PInt(i) => Pat::Lit(Lit::Int(*i)),
            Node::PStr(s) => Pat::Lit(Lit::Str(s.as_str().into())),
            Node::PBool(b) => Pat::Lit(Lit::Bool(*b)),
            Node::PUnit => Pat::Lit(Lit::Unit),
            Node::PTuple(xs) => Pat::Tuple(xs.iter().map(|&x| self.pat(x)).collect()),
            Node::PList(xs) => {
                let elems: Vec<Pat> = xs.iter().map(|&x| self.pat(x)).collect();
                elems.into_iter().rev().fold(Pat::Ctor(CtorRef::nil(), vec![]), |acc, p| Pat::Ctor(CtorRef::cons(), vec![p, acc]))
            }
            Node::PCtor(name, args) => {
                let args: Vec<Pat> = args.iter().map(|&a| self.pat(a)).collect();
                match self.ctor(id, name) {
                    Some(r) => {
                        if r.arity != args.len() {
                            self.error(
                                Some(id),
                                format!("constructor `{name}` has {} field(s) but the pattern has {}", r.arity, args.len()),
                            );
                        }
                        Pat::Ctor(r, args)
                    }
                    None => Pat::Wild,
                }
            }
            other => panic!("not a pattern: {other:?}"),
        }
    }

    /// Resolves a type. `decl` is the type being declared, if any
    /// (name, arity, parameters): it may refer to itself and to its parameters only.
    fn ty(&mut self, id: NodeId, decl: Option<(&str, usize, &[Rc<str>])>) -> TyAnn {
        match self.g.get(id) {
            Node::TUnit => TyAnn::Unit,
            Node::Hole => {
                self.hole(id);
                TyAnn::Unit
            }
            Node::TVar(v) => {
                if let Some((_, _, params)) = decl
                    && !params.iter().any(|p| &**p == v)
                {
                    self.error(Some(id), format!("unbound type variable `{v}`"));
                }
                TyAnn::Var(v.as_str().into())
            }
            Node::TTuple(xs) => TyAnn::Tuple(xs.iter().map(|&x| self.ty(x, decl)).collect()),
            Node::TFn(ps, r) => {
                let ps = ps.iter().map(|&x| self.ty(x, decl)).collect();
                TyAnn::Fn(ps, Box::new(self.ty(*r, decl)))
            }
            Node::TCon(name, args) => {
                let args: Vec<TyAnn> = args.iter().map(|&x| self.ty(x, decl)).collect();
                let (con, arity) = if let Some((dname, darity, _)) = decl
                    && dname == name
                {
                    (TyCon::User(self.cell, name.as_str().into()), darity)
                } else {
                    let found = self.table.ty(name).copied();
                    self.lookups.push(Lookup::Type(name.clone(), found));
                    match found {
                        Some((cell, arity)) => {
                            self.deps.insert(cell);
                            // Named as declared, however it is referred to (`m.T` is `T`).
                            let declared = match self.g.get(cell) {
                                Node::TypeItem(d) => d.name.as_str(),
                                _ => name.as_str(),
                            };
                            (TyCon::User(cell, declared.into()), arity)
                        }
                        None => match TyCon::builtin(name) {
                            Some(b) => b,
                            None => {
                                self.error(Some(id), format!("unknown type `{name}`"));
                                return TyAnn::Unit;
                            }
                        },
                    }
                };
                if arity != args.len() {
                    self.error(Some(id), format!("type `{name}` expects {arity} argument(s), found {}", args.len()));
                }
                TyAnn::Con(con, args)
            }
            other => panic!("not a type: {other:?}"),
        }
    }
}
