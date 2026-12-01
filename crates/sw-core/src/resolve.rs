//! Name resolution and staging checks: graph of one cell → [`CellIr`].

use std::collections::BTreeSet;
use std::rc::Rc;

use rustc_hash::FxHashMap;
use sw_graph::{Binding, Graph, Node, NodeId};

use crate::Diagnostic;
use crate::builtins::Builtin;
use crate::ir::{CellId, CellIr, CtorRef, Expr, LetExpr, Lit, Pat, TyAnn, TyCon, Var, VarId};

/// What a top-level value name refers to.
#[derive(Clone, PartialEq, Debug)]
pub enum GlobalEntry {
    Def(CellId),
    Ctor(CtorRef, CellId),
}

/// Names defined at the top level of a document.
#[derive(Default, Debug)]
pub struct GlobalTable {
    values: FxHashMap<String, GlobalEntry>,
    types: FxHashMap<String, (CellId, usize)>,
    /// Cells defining a name already defined by an earlier cell.
    pub duplicates: FxHashMap<CellId, String>,
}

impl GlobalTable {
    pub fn build(g: &Graph, items: &[CellId]) -> GlobalTable {
        let mut t = GlobalTable::default();
        for &cell in items {
            match g.get(cell) {
                Node::LetItem(b) => {
                    if t.values.contains_key(&b.name) {
                        t.duplicates.insert(cell, b.name.clone());
                    } else {
                        t.values.insert(b.name.clone(), GlobalEntry::Def(cell));
                    }
                }
                Node::TypeItem(d) => {
                    let clash = t.types.contains_key(&d.name)
                        || d.ctors.iter().find(|c| t.values.contains_key(&c.name)).is_some();
                    if clash {
                        t.duplicates.insert(cell, d.name.clone());
                        continue;
                    }
                    t.types.insert(d.name.clone(), (cell, d.params.len()));
                    let ty = TyCon::User(cell, d.name.as_str().into());
                    for (tag, c) in d.ctors.iter().enumerate() {
                        let r = CtorRef { ty: ty.clone(), tag: tag as u32, name: c.name.as_str().into(), arity: c.fields.len() };
                        t.values.insert(c.name.clone(), GlobalEntry::Ctor(r, cell));
                    }
                }
                _ => {}
            }
        }
        t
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
            Lookup::Type(name, found) => self.types.get(name) == found.as_ref(),
        }
    }
}

/// A lookup in the [`GlobalTable`] made while resolving a cell. If the table
/// gives a different answer later, the cell must be resolved again.
#[derive(Clone, PartialEq, Debug)]
pub enum Lookup {
    Value(String, Option<GlobalEntry>),
    Type(String, Option<(CellId, usize)>),
}

#[derive(Debug)]
pub struct Resolved {
    pub ir: CellIr,
    /// Cells this cell refers to (never itself).
    pub deps: BTreeSet<CellId>,
    pub lookups: Vec<Lookup>,
    pub errors: Vec<Diagnostic>,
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
        other => panic!("not an item: {other:?}"),
    };
    Resolved { ir, deps: r.deps, lookups: r.lookups, errors: r.errors }
}

impl Resolver<'_> {
    fn error(&mut self, node: Option<NodeId>, message: String) {
        self.errors.push(Diagnostic { node, message });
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

    fn var(&mut self, id: NodeId, name: &str) -> Expr {
        let span = Some(id);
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
                // A non-recursive definition sees what was there before it (a builtin).
                entry = None;
                if Builtin::lookup(name).is_none() {
                    self.error(span, format!("`{name}` refers to itself; use `let rec` to define a recursive function"));
                    return Expr::Lit(Lit::Unit, span);
                }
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
            None => {
                if let Some(b) = Builtin::lookup(name) {
                    Expr::Builtin(b, span)
                } else if let Some(c) = CtorRef::builtin(name) {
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

    fn binding_value(&mut self, b: &Binding) -> (Var, Option<TyAnn>, Expr) {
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
            Node::Call(f, args) => {
                let f = self.expr(*f);
                let args = args.iter().map(|&a| self.expr(a)).collect();
                Expr::Call(Box::new(f), args, span)
            }
            Node::Fn(params, body) => {
                let mut vars = vec![];
                for (i, p) in params.iter().enumerate() {
                    if params[..i].iter().any(|q| q.name == p.name) {
                        self.error(span, format!("duplicate parameter `{}`", p.name));
                    }
                    let ann = p.ann.map(|t| self.ty(t, None));
                    vars.push((self.bind(&p.name), ann));
                }
                let body = self.expr(*body);
                Expr::Fn(vars, Box::new(body), span)
            }
            Node::LetIn(b, body) => {
                let (var, ann, value) = self.binding_value(b);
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
                            (TyCon::User(cell, name.as_str().into()), arity)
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
