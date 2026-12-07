//! The virtual machine.
//!
//! A cell's [`Expr`] goes through three steps:
//! 1. **elaboration**: top-level `splice { ... }` (macros) run at compile time
//!    and are replaced by the code they produce;
//! 2. **compilation** to [`CExpr`]: variables become frame slots or closure
//!    captures (flat closure conversion), quotations become templates;
//! 3. **execution** by a tree-walking interpreter over `CExpr`.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};
use sw_graph::{BinOp, UnOp};

use crate::builtins::Builtin;
use crate::ir::{CellId, Expr, FieldTy, LetExpr, Lit, Pat, Span, Var, VarId};
use crate::types::Scheme;
use crate::value::{Data, Value, prose_to_inline};

#[derive(Clone, Debug)]
pub struct EvalError {
    pub message: String,
    pub span: Span,
}

type EResult<T> = Result<T, EvalError>;

fn fail<T>(span: Span, message: impl Into<String>) -> EResult<T> {
    Err(EvalError { message: message.into(), span })
}

#[derive(Clone, Copy, Debug)]
enum Access {
    Local(usize),
    Capture(usize),
}

pub struct FnCode {
    pub name: Rc<str>,
    arity: usize,
    frame_size: usize,
    self_slot: Option<usize>,
    body: CExpr,
}

pub struct Closure {
    pub code: Rc<FnCode>,
    captures: Vec<Value>,
}

struct Template {
    expr: Expr,
    /// Binders at the template's own level and the frame slots holding their
    /// fresh names while the template is instantiated.
    binders: Vec<(Var, usize)>,
}

enum Hole {
    /// A variable of the current stage used in the quotation: its value is
    /// embedded in the code (cross-stage persistence).
    Lift(CExpr),
    /// A variable bound by an enclosing quotation: its fresh name is used.
    Name(CExpr),
    /// `splice { e }` inside the quotation: `e` produces the code to insert.
    Splice(CExpr),
}

enum CPat {
    Wild,
    Bind(usize),
    Lit(Value),
    Tuple(Vec<CPat>),
    Ctor(u32, Vec<CPat>),
}

enum CExpr {
    Const(Value),
    Load(Access),
    Global(CellId, Rc<str>, Span),
    Field(Box<CExpr>, Rc<str>, FieldTy, Span),
    Call(Box<CExpr>, Vec<CExpr>, Span),
    Closure(Rc<FnCode>, Vec<Access>),
    Let(usize, Box<CExpr>, Box<CExpr>),
    If(Box<CExpr>, Box<CExpr>, Box<CExpr>),
    Match(Box<CExpr>, Vec<(CPat, CExpr)>, Span),
    Binary(BinOp, Box<CExpr>, Box<CExpr>, Span),
    Unary(UnOp, Box<CExpr>),
    Tuple(Vec<CExpr>),
    List(Vec<CExpr>),
    Quote(Rc<Template>, Vec<Hole>),
}

// ================================================================ compiler

#[derive(Default)]
struct FnCtx {
    scope: Vec<(VarId, usize)>,
    next: usize,
    max: usize,
    captures: Vec<(VarId, Access)>,
}

impl FnCtx {
    fn alloc(&mut self, v: VarId) -> usize {
        let slot = self.next;
        self.next += 1;
        self.max = self.max.max(self.next);
        self.scope.push((v, slot));
        slot
    }
}

struct Compiler {
    ctxs: Vec<FnCtx>,
    /// Stage of the code being compiled (0, or -1 for compile-time splices).
    stage: i32,
}

impl Compiler {
    fn new(stage: i32) -> Self {
        Compiler { ctxs: vec![FnCtx::default()], stage }
    }

    fn top(&mut self) -> &mut FnCtx {
        self.ctxs.last_mut().unwrap()
    }

    fn access(&mut self, level: usize, v: VarId) -> Option<Access> {
        let ctx = &self.ctxs[level];
        if let Some((_, slot)) = ctx.scope.iter().rev().find(|(id, _)| *id == v) {
            return Some(Access::Local(*slot));
        }
        if let Some(i) = ctx.captures.iter().position(|(id, _)| *id == v) {
            return Some(Access::Capture(i));
        }
        if level == 0 {
            return None;
        }
        let outer = self.access(level - 1, v)?;
        let ctx = &mut self.ctxs[level];
        ctx.captures.push((v, outer));
        Some(Access::Capture(ctx.captures.len() - 1))
    }

    fn load(&mut self, v: &Var, span: Span) -> EResult<CExpr> {
        match self.access(self.ctxs.len() - 1, v.id) {
            Some(a) => Ok(CExpr::Load(a)),
            None => fail(span, format!("internal error: variable `{}` is not in scope", v.name)),
        }
    }

    /// Runs `f` with a nested lexical scope in the current function.
    fn scoped<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let (len, next) = (self.top().scope.len(), self.top().next);
        let r = f(self);
        let top = self.top();
        top.scope.truncate(len);
        top.next = next;
        r
    }

    fn function(&mut self, name: Rc<str>, params: &[Var], self_var: Option<&Var>, body: &Expr) -> EResult<CExpr> {
        self.ctxs.push(FnCtx::default());
        for p in params {
            self.top().alloc(p.id);
        }
        let self_slot = self_var.map(|v| self.top().alloc(v.id));
        let body = self.expr(body);
        let ctx = self.ctxs.pop().unwrap();
        let code = FnCode { name, arity: params.len(), frame_size: ctx.max, self_slot, body: body? };
        let caps = ctx.captures.into_iter().map(|(_, a)| a).collect();
        Ok(CExpr::Closure(Rc::new(code), caps))
    }

    fn lit(l: &Lit, span: Span) -> Value {
        match l {
            Lit::Int(i) => Value::Int(*i),
            Lit::Str(s) => Value::Text(s.into()),
            Lit::Bool(b) => Value::Bool(*b),
            Lit::Unit => Value::Unit,
            Lit::Prose(p) => Value::Inline(Rc::new(prose_to_inline(p, span))),
        }
    }

    fn expr(&mut self, e: &Expr) -> EResult<CExpr> {
        let span = e.span();
        Ok(match e {
            Expr::Lit(l, s) => CExpr::Const(Self::lit(l, *s)),
            Expr::Local(v, _) => self.load(v, span)?,
            Expr::Global(c, n, _) => CExpr::Global(*c, n.clone(), span),
            Expr::Field(d, n, t, _) => CExpr::Field(Box::new(self.expr(d)?), n.clone(), t.clone(), span),
            Expr::Builtin(b, _) => CExpr::Const(Value::Builtin(*b)),
            Expr::Ctor(r, _) => CExpr::Const(if r.arity == 0 {
                Value::Data(Rc::new(Data { ctor: r.clone(), fields: vec![] }))
            } else {
                Value::Ctor(r.clone())
            }),
            Expr::Call(f, args, _) => {
                let f = self.expr(f)?;
                let args = args.iter().map(|a| self.expr(a)).collect::<EResult<_>>()?;
                CExpr::Call(Box::new(f), args, span)
            }
            Expr::Fn(params, body, _) => {
                let params: Vec<Var> = params.iter().map(|(v, _)| v.clone()).collect();
                self.function("anonymous".into(), &params, None, body)?
            }
            Expr::Let(l, _) => self.let_expr(l)?,
            Expr::If(c, t, f, _) => CExpr::If(Box::new(self.expr(c)?), Box::new(self.expr(t)?), Box::new(self.expr(f)?)),
            Expr::Match(s, arms, _) => {
                let s = self.expr(s)?;
                let arms = arms
                    .iter()
                    .map(|(p, body)| {
                        self.scoped(|c| {
                            let p = c.pat(p);
                            Ok((p, c.expr(body)?))
                        })
                    })
                    .collect::<EResult<_>>()?;
                CExpr::Match(Box::new(s), arms, span)
            }
            Expr::Binary(op, l, r, _) => CExpr::Binary(*op, Box::new(self.expr(l)?), Box::new(self.expr(r)?), span),
            Expr::Unary(op, x, _) => CExpr::Unary(*op, Box::new(self.expr(x)?)),
            Expr::Tuple(xs, _) => CExpr::Tuple(xs.iter().map(|x| self.expr(x)).collect::<EResult<_>>()?),
            Expr::List(xs, _) => CExpr::List(xs.iter().map(|x| self.expr(x)).collect::<EResult<_>>()?),
            Expr::Quote(body, _) => self.quote(body)?,
            Expr::Splice(_, _) => return fail(span, "internal error: splice was not elaborated"),
            Expr::Lifted(v) => CExpr::Const(v.clone()),
            Expr::Hole(_) => return fail(span, "internal error: hole outside a template"),
        })
    }

    fn let_expr(&mut self, l: &LetExpr) -> EResult<CExpr> {
        self.scoped(|c| {
            if l.rec {
                let Expr::Fn(params, body, _) = &l.value else {
                    return fail(l.value.span(), "`let rec` must define a function");
                };
                let params: Vec<Var> = params.iter().map(|(v, _)| v.clone()).collect();
                let slot = c.top().alloc(l.var.id);
                let f = c.function(l.var.name.clone(), &params, Some(&l.var), body)?;
                Ok(CExpr::Let(slot, Box::new(f), Box::new(c.expr(&l.body)?)))
            } else {
                let value = match &l.value {
                    Expr::Fn(params, body, _) => {
                        let params: Vec<Var> = params.iter().map(|(v, _)| v.clone()).collect();
                        c.function(l.var.name.clone(), &params, None, body)?
                    }
                    other => c.expr(other)?,
                };
                let slot = c.top().alloc(l.var.id);
                Ok(CExpr::Let(slot, Box::new(value), Box::new(c.expr(&l.body)?)))
            }
        })
    }

    fn pat(&mut self, p: &Pat) -> CPat {
        match p {
            Pat::Wild => CPat::Wild,
            Pat::Var(v) => CPat::Bind(self.top().alloc(v.id)),
            Pat::Lit(l) => CPat::Lit(Self::lit(l, None)),
            Pat::Tuple(ps) => CPat::Tuple(ps.iter().map(|p| self.pat(p)).collect()),
            Pat::Ctor(r, ps) => CPat::Ctor(r.tag, ps.iter().map(|p| self.pat(p)).collect()),
        }
    }

    // ------------------------------------------------------ quotation

    fn quote(&mut self, body: &Expr) -> EResult<CExpr> {
        self.scoped(|c| {
            let mut bound = FxHashSet::default();
            collect_binders(body, &mut bound);
            let mut q = QuoteBuilder { bound, holes: vec![], binders: vec![] };
            let expr = c.template(body, 1, &mut q)?;
            let template = Template { expr, binders: q.binders };
            Ok(CExpr::Quote(Rc::new(template), q.holes))
        })
    }

    fn template_binder(&mut self, v: &Var, level: i32, q: &mut QuoteBuilder) {
        if level == 1 {
            let slot = self.top().alloc(v.id);
            q.binders.push((v.clone(), slot));
        }
    }

    /// Copies a quoted expression, replacing escapes to the current stage with holes.
    fn template(&mut self, e: &Expr, level: i32, q: &mut QuoteBuilder) -> EResult<Expr> {
        Ok(match e {
            Expr::Local(v, span) => {
                if q.bound.contains(&v.id) {
                    e.clone()
                } else if v.stage <= self.stage {
                    let load = self.load(v, *span)?;
                    q.holes.push(Hole::Lift(load));
                    Expr::Hole(q.holes.len() as u32 - 1)
                } else {
                    let load = self.load(v, *span)?;
                    q.holes.push(Hole::Name(load));
                    Expr::Hole(q.holes.len() as u32 - 1)
                }
            }
            Expr::Splice(x, span) => {
                if level == 1 {
                    let code = self.expr(x)?;
                    q.holes.push(Hole::Splice(code));
                    Expr::Hole(q.holes.len() as u32 - 1)
                } else {
                    Expr::Splice(Box::new(self.template(x, level - 1, q)?), *span)
                }
            }
            Expr::Quote(x, span) => Expr::Quote(Box::new(self.template(x, level + 1, q)?), *span),
            Expr::Fn(params, body, span) => {
                for (v, _) in params {
                    self.template_binder(v, level, q);
                }
                Expr::Fn(params.clone(), Box::new(self.template(body, level, q)?), *span)
            }
            Expr::Let(l, span) => {
                self.template_binder(&l.var, level, q);
                let value = self.template(&l.value, level, q)?;
                let body = self.template(&l.body, level, q)?;
                Expr::Let(Box::new(LetExpr { var: l.var.clone(), rec: l.rec, ann: l.ann.clone(), value, body }), *span)
            }
            Expr::Match(s, arms, span) => {
                let s = self.template(s, level, q)?;
                let mut out = vec![];
                for (p, body) in arms {
                    let mut vars = vec![];
                    p.vars(&mut vars);
                    for v in &vars {
                        self.template_binder(v, level, q);
                    }
                    out.push((p.clone(), self.template(body, level, q)?));
                }
                Expr::Match(Box::new(s), out, *span)
            }
            Expr::Call(f, args, span) => {
                let f = self.template(f, level, q)?;
                let args = args.iter().map(|a| self.template(a, level, q)).collect::<EResult<_>>()?;
                Expr::Call(Box::new(f), args, *span)
            }
            Expr::If(c, a, b, span) => {
                let c = self.template(c, level, q)?;
                let a = self.template(a, level, q)?;
                let b = self.template(b, level, q)?;
                Expr::If(Box::new(c), Box::new(a), Box::new(b), *span)
            }
            Expr::Binary(op, l, r, span) => {
                let l = self.template(l, level, q)?;
                let r = self.template(r, level, q)?;
                Expr::Binary(*op, Box::new(l), Box::new(r), *span)
            }
            Expr::Unary(op, x, span) => Expr::Unary(*op, Box::new(self.template(x, level, q)?), *span),
            Expr::Field(d, n, t, span) => Expr::Field(Box::new(self.template(d, level, q)?), n.clone(), t.clone(), *span),
            Expr::Tuple(xs, span) => Expr::Tuple(xs.iter().map(|x| self.template(x, level, q)).collect::<EResult<_>>()?, *span),
            Expr::List(xs, span) => Expr::List(xs.iter().map(|x| self.template(x, level, q)).collect::<EResult<_>>()?, *span),
            Expr::Lit(..) | Expr::Global(..) | Expr::Builtin(..) | Expr::Ctor(..) | Expr::Lifted(_) | Expr::Hole(_) => e.clone(),
        })
    }
}

struct QuoteBuilder {
    bound: FxHashSet<VarId>,
    holes: Vec<Hole>,
    binders: Vec<(Var, usize)>,
}

fn collect_binders(e: &Expr, out: &mut FxHashSet<VarId>) {
    match e {
        Expr::Fn(params, body, _) => {
            out.extend(params.iter().map(|(v, _)| v.id));
            collect_binders(body, out);
        }
        Expr::Let(l, _) => {
            out.insert(l.var.id);
            collect_binders(&l.value, out);
            collect_binders(&l.body, out);
        }
        Expr::Match(s, arms, _) => {
            collect_binders(s, out);
            for (p, b) in arms {
                let mut vars = vec![];
                p.vars(&mut vars);
                out.extend(vars.iter().map(|v| v.id));
                collect_binders(b, out);
            }
        }
        _ => for_each_child(e, |c| collect_binders(c, out)),
    }
}

fn for_each_child(e: &Expr, mut f: impl FnMut(&Expr)) {
    match e {
        Expr::Call(g, args, _) => {
            f(g);
            args.iter().for_each(f);
        }
        Expr::Fn(_, b, _) | Expr::Unary(_, b, _) | Expr::Quote(b, _) | Expr::Splice(b, _) | Expr::Field(b, _, _, _) => f(b),
        Expr::Let(l, _) => {
            f(&l.value);
            f(&l.body);
        }
        Expr::If(a, b, c, _) => {
            f(a);
            f(b);
            f(c);
        }
        Expr::Match(s, arms, _) => {
            f(s);
            arms.iter().for_each(|(_, b)| f(b));
        }
        Expr::Binary(_, a, b, _) => {
            f(a);
            f(b);
        }
        Expr::Tuple(xs, _) | Expr::List(xs, _) => xs.iter().for_each(f),
        Expr::Lit(..) | Expr::Local(..) | Expr::Global(..) | Expr::Builtin(..) | Expr::Ctor(..) | Expr::Lifted(_) | Expr::Hole(_) => {}
    }
}

/// Instantiates a template: fills holes and renames the template's binders.
fn instantiate(e: &Expr, holes: &[Expr], rename: &FxHashMap<VarId, Var>) -> Expr {
    let rn = |v: &Var| rename.get(&v.id).cloned().unwrap_or_else(|| v.clone());
    let go = |x: &Expr| instantiate(x, holes, rename);
    let bx = |x: &Expr| Box::new(instantiate(x, holes, rename));
    match e {
        Expr::Hole(i) => holes[*i as usize].clone(),
        Expr::Local(v, s) => Expr::Local(rn(v), *s),
        Expr::Fn(params, body, s) => Expr::Fn(params.iter().map(|(v, a)| (rn(v), a.clone())).collect(), bx(body), *s),
        Expr::Let(l, s) => Expr::Let(
            Box::new(LetExpr { var: rn(&l.var), rec: l.rec, ann: l.ann.clone(), value: go(&l.value), body: go(&l.body) }),
            *s,
        ),
        Expr::Match(x, arms, s) => Expr::Match(bx(x), arms.iter().map(|(p, b)| (rename_pat(p, rename), go(b))).collect(), *s),
        Expr::Call(f, args, s) => Expr::Call(bx(f), args.iter().map(go).collect(), *s),
        Expr::If(a, b, c, s) => Expr::If(bx(a), bx(b), bx(c), *s),
        Expr::Binary(op, a, b, s) => Expr::Binary(*op, bx(a), bx(b), *s),
        Expr::Unary(op, a, s) => Expr::Unary(*op, bx(a), *s),
        Expr::Field(d, n, t, s) => Expr::Field(bx(d), n.clone(), t.clone(), *s),
        Expr::Tuple(xs, s) => Expr::Tuple(xs.iter().map(go).collect(), *s),
        Expr::List(xs, s) => Expr::List(xs.iter().map(go).collect(), *s),
        Expr::Quote(x, s) => Expr::Quote(bx(x), *s),
        Expr::Splice(x, s) => Expr::Splice(bx(x), *s),
        Expr::Lit(..) | Expr::Global(..) | Expr::Builtin(..) | Expr::Ctor(..) | Expr::Lifted(_) => e.clone(),
    }
}

fn rename_pat(p: &Pat, rename: &FxHashMap<VarId, Var>) -> Pat {
    match p {
        Pat::Var(v) => Pat::Var(rename.get(&v.id).cloned().unwrap_or_else(|| v.clone())),
        Pat::Tuple(ps) => Pat::Tuple(ps.iter().map(|p| rename_pat(p, rename)).collect()),
        Pat::Ctor(c, ps) => Pat::Ctor(c.clone(), ps.iter().map(|p| rename_pat(p, rename)).collect()),
        Pat::Wild | Pat::Lit(_) => p.clone(),
    }
}

// ================================================================= machine

/// A definition of a loaded document, as found.
pub enum DocLookup {
    /// The document is not loaded yet (the engine loads it and evaluates again).
    NotLoaded,
    /// It cannot be read or parsed.
    Unreadable(String),
    /// It does not define the name.
    Missing,
    Cell(CellId),
}

/// Source of the values of other cells.
pub trait Globals {
    fn global(&self, cell: CellId) -> Option<Value>;

    /// The definition `name` of the document in the file `doc`.
    fn doc_lookup(&self, _doc: &std::path::Path, _name: &str) -> DocLookup {
        DocLookup::NotLoaded
    }

    /// The type of a cell's value.
    fn scheme(&self, _cell: CellId) -> Option<Scheme> {
        None
    }
}

/// A definition of a loaded document used by an evaluation: one of its inputs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DocRead {
    pub doc: Rc<std::path::Path>,
    pub name: Rc<str>,
}

impl Globals for FxHashMap<CellId, Value> {
    fn global(&self, cell: CellId) -> Option<Value> {
        self.get(&cell).cloned()
    }
}

/// Resource limits for one evaluation.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_depth: usize,
    pub max_steps: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { max_depth: 100_000, max_steps: 50_000_000 }
    }
}

pub struct Machine<'a> {
    globals: &'a dyn Globals,
    /// Directory relative file paths are resolved against (the module's).
    pub base_dir: Option<std::path::PathBuf>,
    /// Files read so far (inputs of the evaluation).
    pub reads: Vec<crate::files::FileRead>,
    /// Definitions of loaded documents used so far (inputs too).
    pub doc_reads: Vec<DocRead>,
    limits: Limits,
    depth: usize,
    steps: u64,
    /// Number of macro expansions performed (for statistics).
    pub expansions: usize,
}

impl<'a> Machine<'a> {
    pub fn new(globals: &'a dyn Globals, limits: Limits) -> Self {
        Machine { globals, base_dir: None, reads: vec![], doc_reads: vec![], limits, depth: 0, steps: 0, expansions: 0 }
    }

    /// Expands top-level splices (macros), recursively.
    pub fn elaborate(&mut self, e: &Expr) -> EResult<Expr> {
        self.elab(e, 0, 0, &mut vec![])
    }

    /// `quotes` is the quotation depth; `env` holds the stage-0 variables in
    /// scope, which compile-time code sees as code-level names.
    fn elab(&mut self, e: &Expr, quotes: u32, depth: u32, env: &mut Vec<Var>) -> EResult<Expr> {
        let span = e.span();
        if depth > 100 {
            return fail(span, "macro expansion is too deep (more than 100 nested expansions)");
        }
        let mark = env.len();
        let bind = |env: &mut Vec<Var>, v: &Var| {
            if quotes == 0 {
                env.push(v.clone());
            }
        };
        let r = match e {
            Expr::Splice(body, _) if quotes == 0 => {
                self.expansions += 1;
                let mut c = Compiler::new(-1);
                let slots: Vec<usize> = env.iter().map(|v| c.top().alloc(v.id)).collect();
                let code = c.expr(body)?;
                let mut frame = vec![Value::Unit; c.ctxs[0].max];
                for (v, slot) in env.iter().zip(slots) {
                    frame[slot] = Value::Name(v.clone());
                }
                match self.eval(&code, &mut frame, &[])? {
                    Value::Code(generated) => self.elab(&generated, 0, depth + 1, env)?,
                    other => return fail(span, format!("splice expected code, found {other}")),
                }
            }
            Expr::Splice(body, s) => Expr::Splice(Box::new(self.elab(body, quotes - 1, depth, env)?), *s),
            Expr::Quote(body, s) => Expr::Quote(Box::new(self.elab(body, quotes + 1, depth, env)?), *s),
            Expr::Call(f, args, s) => {
                let f = self.elab(f, quotes, depth, env)?;
                let args = args.iter().map(|a| self.elab(a, quotes, depth, env)).collect::<EResult<_>>()?;
                Expr::Call(Box::new(f), args, *s)
            }
            Expr::Fn(p, b, s) => {
                p.iter().for_each(|(v, _)| bind(env, v));
                Expr::Fn(p.clone(), Box::new(self.elab(b, quotes, depth, env)?), *s)
            }
            Expr::Let(l, s) => {
                if l.rec {
                    bind(env, &l.var);
                }
                let value = self.elab(&l.value, quotes, depth, env)?;
                bind(env, &l.var);
                let body = self.elab(&l.body, quotes, depth, env)?;
                Expr::Let(Box::new(LetExpr { var: l.var.clone(), rec: l.rec, ann: l.ann.clone(), value, body }), *s)
            }
            Expr::If(a, b, c, s) => {
                let a = self.elab(a, quotes, depth, env)?;
                let b = self.elab(b, quotes, depth, env)?;
                let c = self.elab(c, quotes, depth, env)?;
                Expr::If(Box::new(a), Box::new(b), Box::new(c), *s)
            }
            Expr::Match(x, arms, s) => {
                let x = self.elab(x, quotes, depth, env)?;
                let mut out = vec![];
                for (p, b) in arms {
                    let m = env.len();
                    let mut vars = vec![];
                    p.vars(&mut vars);
                    vars.iter().for_each(|v| bind(env, v));
                    out.push((p.clone(), self.elab(b, quotes, depth, env)?));
                    env.truncate(m);
                }
                Expr::Match(Box::new(x), out, *s)
            }
            Expr::Binary(op, a, b, s) => {
                let a = self.elab(a, quotes, depth, env)?;
                let b = self.elab(b, quotes, depth, env)?;
                Expr::Binary(*op, Box::new(a), Box::new(b), *s)
            }
            Expr::Unary(op, a, s) => Expr::Unary(*op, Box::new(self.elab(a, quotes, depth, env)?), *s),
            Expr::Field(d, n, t, s) => Expr::Field(Box::new(self.elab(d, quotes, depth, env)?), n.clone(), t.clone(), *s),
            Expr::Tuple(xs, s) => Expr::Tuple(xs.iter().map(|x| self.elab(x, quotes, depth, env)).collect::<EResult<_>>()?, *s),
            Expr::List(xs, s) => Expr::List(xs.iter().map(|x| self.elab(x, quotes, depth, env)).collect::<EResult<_>>()?, *s),
            Expr::Lit(..) | Expr::Local(..) | Expr::Global(..) | Expr::Builtin(..) | Expr::Ctor(..) | Expr::Lifted(_) | Expr::Hole(_) => {
                e.clone()
            }
        };
        env.truncate(mark);
        Ok(r)
    }

    /// Compiles and runs an elaborated top-level expression. If `name` is
    /// given and the expression is a function, the closure gets that name.
    pub fn run(&mut self, e: &Expr, name: Option<Rc<str>>) -> EResult<Value> {
        let mut c = Compiler::new(0);
        let code = match (e, name) {
            (Expr::Fn(params, body, _), Some(name)) => {
                let params: Vec<Var> = params.iter().map(|(v, _)| v.clone()).collect();
                c.function(name, &params, None, body)?
            }
            _ => c.expr(e)?,
        };
        let mut frame = vec![Value::Unit; c.ctxs[0].max];
        self.eval(&code, &mut frame, &[])
    }

    fn eval(&mut self, e: &CExpr, frame: &mut Vec<Value>, caps: &[Value]) -> EResult<Value> {
        self.steps += 1;
        if self.steps > self.limits.max_steps {
            return fail(None, format!("evaluation exceeded {} steps", self.limits.max_steps));
        }
        Ok(match e {
            CExpr::Const(v) => v.clone(),
            CExpr::Load(Access::Local(i)) => frame[*i].clone(),
            CExpr::Load(Access::Capture(i)) => caps[*i].clone(),
            CExpr::Global(c, name, span) => match self.globals.global(*c) {
                Some(v) => v,
                None => return fail(*span, format!("`{name}` has no value (it has errors)")),
            },
            CExpr::Field(d, name, ty, span) => {
                let doc = match self.eval(d, frame, caps)? {
                    Value::Doc(p) => p,
                    other => return fail(*span, format!("expected a document, found {other}")),
                };
                self.field(&doc, name, ty, *span)?
            }
            CExpr::Call(f, args, span) => {
                let f = self.eval(f, frame, caps)?;
                let args = args.iter().map(|a| self.eval(a, frame, caps)).collect::<EResult<Vec<_>>>()?;
                self.apply(f, args, *span)?
            }
            CExpr::Closure(code, accesses) => {
                let captures = accesses
                    .iter()
                    .map(|a| match a {
                        Access::Local(i) => frame[*i].clone(),
                        Access::Capture(i) => caps[*i].clone(),
                    })
                    .collect();
                Value::Closure(Rc::new(Closure { code: code.clone(), captures }))
            }
            CExpr::Let(slot, value, body) => {
                let v = self.eval(value, frame, caps)?;
                frame[*slot] = v;
                self.eval(body, frame, caps)?
            }
            CExpr::If(c, t, f) => match self.eval(c, frame, caps)? {
                Value::Bool(true) => self.eval(t, frame, caps)?,
                _ => self.eval(f, frame, caps)?,
            },
            CExpr::Match(s, arms, span) => {
                let v = self.eval(s, frame, caps)?;
                for (p, body) in arms {
                    if Self::matches(p, &v, frame) {
                        return self.eval(body, frame, caps);
                    }
                }
                return fail(*span, format!("no match arm accepts {v}"));
            }
            CExpr::Binary(op, l, r, span) => {
                let l = self.eval(l, frame, caps)?;
                match (op, &l) {
                    (BinOp::And, Value::Bool(false)) => return Ok(l),
                    (BinOp::Or, Value::Bool(true)) => return Ok(l),
                    _ => {}
                }
                let r = self.eval(r, frame, caps)?;
                binary(*op, l, r, *span)?
            }
            CExpr::Unary(op, x) => match (op, self.eval(x, frame, caps)?) {
                (UnOp::Neg, Value::Int(i)) => Value::Int(i.wrapping_neg()),
                (UnOp::Not, Value::Bool(b)) => Value::Bool(!b),
                (_, v) => return fail(None, format!("bad operand {v}")),
            },
            CExpr::Tuple(xs) => Value::Tuple(xs.iter().map(|x| self.eval(x, frame, caps)).collect::<EResult<Vec<_>>>()?.into()),
            CExpr::List(xs) => Value::list(xs.iter().map(|x| self.eval(x, frame, caps)).collect::<EResult<_>>()?),
            CExpr::Quote(t, holes) => {
                let mut rename = FxHashMap::default();
                for (old, slot) in &t.binders {
                    let fresh = old.freshen();
                    frame[*slot] = Value::Name(fresh.clone());
                    rename.insert(old.id, fresh);
                }
                let mut filled = vec![];
                for h in holes {
                    filled.push(match h {
                        Hole::Lift(c) => Expr::Lifted(self.eval(c, frame, caps)?),
                        Hole::Name(c) => match self.eval(c, frame, caps)? {
                            Value::Name(v) => Expr::Local(v, None),
                            other => return fail(None, format!("internal error: expected a code variable, found {other}")),
                        },
                        Hole::Splice(c) => match self.eval(c, frame, caps)? {
                            Value::Code(code) => (*code).clone(),
                            other => return fail(None, format!("splice expected code, found {other}")),
                        },
                    });
                }
                Value::Code(Rc::new(instantiate(&t.expr, &filled, &rename)))
            }
        })
    }

    fn matches(p: &CPat, v: &Value, frame: &mut [Value]) -> bool {
        match (p, v) {
            (CPat::Wild, _) => true,
            (CPat::Bind(slot), v) => {
                frame[*slot] = v.clone();
                true
            }
            (CPat::Lit(l), v) => l.equals(v).unwrap_or(false),
            (CPat::Tuple(ps), Value::Tuple(vs)) => ps.iter().zip(vs.iter()).all(|(p, v)| Self::matches(p, v, frame)),
            (CPat::Ctor(tag, ps), Value::Data(d)) => {
                d.ctor.tag == *tag && ps.iter().zip(&d.fields).all(|(p, v)| Self::matches(p, v, frame))
            }
            _ => false,
        }
    }

    pub fn apply(&mut self, f: Value, args: Vec<Value>, span: Span) -> EResult<Value> {
        match f {
            Value::Closure(c) => {
                if args.len() != c.code.arity {
                    return fail(span, format!("expected {} argument(s), found {}", c.code.arity, args.len()));
                }
                if self.depth >= self.limits.max_depth {
                    return fail(span, format!("call depth exceeded {}", self.limits.max_depth));
                }
                let mut frame = args;
                frame.resize(c.code.frame_size.max(frame.len()), Value::Unit);
                if let Some(s) = c.code.self_slot {
                    frame[s] = Value::Closure(c.clone());
                }
                self.depth += 1;
                // Grow the native stack on demand so deep (non-tail) recursion
                // is limited by `max_depth`, not by the thread's stack size.
                let r = stacker::maybe_grow(256 * 1024, 8 * 1024 * 1024, || self.eval(&c.code.body, &mut frame, &c.captures));
                self.depth -= 1;
                r
            }
            Value::Builtin(Builtin::ReadFile) => Ok(self.read_file(&args)),
            Value::Builtin(Builtin::Load) => match args.as_slice() {
                [Value::Text(p)] => match crate::module::key_of(&p.to_string(), self.base_dir.as_deref()) {
                    crate::module::ModKey::File(path) => Ok(Value::Doc(path.into())),
                    key => fail(span, format!("{key} is not a document")),
                },
                _ => fail(span, "bad arguments to `load`"),
            },
            Value::Doc(path) if args.is_empty() => {
                Ok(Value::Action(Rc::new(crate::value::Action::Goto(Some(path), crate::docs::Location::Start))))
            }
            Value::Builtin(Builtin::Goto) => match args.as_slice() {
                [Value::Text(t)] => match crate::docs::goto(&t.to_string(), self.base_dir.as_deref()) {
                    Ok(a) => Ok(Value::Action(Rc::new(a))),
                    Err(e) => fail(span, e),
                },
                _ => fail(span, "bad arguments to `goto`"),
            },
            Value::Builtin(Builtin::WriteFile) => match args.as_slice() {
                [Value::Text(p), Value::Text(t)] => {
                    let path = crate::files::resolve(self.base_dir.as_deref(), &p.to_string());
                    let action = crate::value::Action::WriteFile(path.to_string_lossy().into(), t.to_rc_str());
                    Ok(Value::Action(Rc::new(action)))
                }
                _ => fail(span, "bad arguments to `write_file`"),
            },
            Value::Builtin(Builtin::Rename) => match args.as_slice() {
                [Value::Text(p)] if !p.is_empty() => {
                    let path = crate::docs::doc_path(&p.to_string(), self.base_dir.as_deref());
                    Ok(Value::Action(Rc::new(crate::value::Action::Rename(path.into()))))
                }
                _ => fail(span, "`rename` needs a name"),
            },
            Value::Builtin(Builtin::Command) => match args.as_slice() {
                [Value::Text(c), Value::Text(p)] => {
                    let p = p.to_string();
                    let out = (!p.is_empty()).then(|| crate::files::resolve(self.base_dir.as_deref(), &p).to_string_lossy().into());
                    Ok(Value::Action(Rc::new(crate::value::Action::Command(c.to_rc_str(), out))))
                }
                _ => fail(span, "bad arguments to `command`"),
            },
            Value::Builtin(Builtin::Export) => match args.as_slice() {
                [Value::Text(p), backend] => {
                    let path = crate::files::resolve(self.base_dir.as_deref(), &p.to_string());
                    let action = crate::value::Action::Export(path.to_string_lossy().into(), Rc::new(crate::value::Backend(backend.clone())));
                    Ok(Value::Action(Rc::new(action)))
                }
                _ => fail(span, "bad arguments to `export`"),
            },
            Value::Builtin(b) => b.apply(&args).map_err(|m| EvalError { message: m, span }),
            Value::Ctor(r) => Ok(Value::Data(Rc::new(Data { ctor: r, fields: args }))),
            other => fail(span, format!("{other} is not a function")),
        }
    }
}

impl Machine<'_> {
    /// `doc.name`, checked against the type its use needs.
    fn field(&mut self, doc: &Rc<std::path::Path>, name: &Rc<str>, ty: &FieldTy, span: Span) -> EResult<Value> {
        let read = DocRead { doc: doc.clone(), name: name.clone() };
        if !self.doc_reads.contains(&read) {
            self.doc_reads.push(read);
        }
        let shown = doc.display();
        let cell = match self.globals.doc_lookup(doc, name) {
            DocLookup::NotLoaded => return fail(span, format!("{shown} is not loaded yet")),
            DocLookup::Unreadable(e) => return fail(span, e),
            DocLookup::Missing => return fail(span, format!("{shown} does not define `{name}`")),
            DocLookup::Cell(c) => c,
        };
        let (Some(value), Some(scheme)) = (self.globals.global(cell), self.globals.scheme(cell)) else {
            return fail(span, format!("`{name}` of {shown} has errors"));
        };
        let Some(expected) = ty.borrow().clone() else {
            return fail(span, format!("internal error: the use of `{name}` was not type checked"));
        };
        if let Err((actual, used)) = crate::types::check_instance(&scheme, &expected) {
            return fail(
                span,
                format!("`{name}` of {shown} is `{actual}`, but it is used here as `{used}` (a type annotation may tell which one)"),
            );
        }
        Ok(value)
    }

    fn read_file(&mut self, args: &[Value]) -> Value {
        let [Value::Text(p)] = args else { return Value::err(Value::text("bad arguments to `read_file`")) };
        let path = crate::files::resolve(self.base_dir.as_deref(), &p.to_string());
        let stamp = crate::files::Stamp::of(&path);
        let r = crate::files::read_text(&path);
        let read = crate::files::FileRead { path, stamp, result: crate::files::hash_result(&r) };
        if !self.reads.contains(&read) {
            self.reads.push(read);
        }
        match r {
            Ok(t) => Value::ok(Value::text(&t)),
            Err(e) => Value::err(Value::text(&e)),
        }
    }
}

fn binary(op: BinOp, l: Value, r: Value, span: Span) -> EResult<Value> {
    use Value::*;
    Ok(match (op, l, r) {
        (BinOp::Add, Int(a), Int(b)) => Int(a.wrapping_add(b)),
        (BinOp::Sub, Int(a), Int(b)) => Int(a.wrapping_sub(b)),
        (BinOp::Mul, Int(a), Int(b)) => Int(a.wrapping_mul(b)),
        (BinOp::Div, Int(_), Int(0)) => return fail(span, "division by zero"),
        (BinOp::Div, Int(a), Int(b)) => Int(a.wrapping_div(b)),
        (BinOp::Concat, Text(a), Text(b)) => Text([a.chars(), b.chars()].concat().into()),
        (BinOp::Lt, Int(a), Int(b)) => Bool(a < b),
        (BinOp::Le, Int(a), Int(b)) => Bool(a <= b),
        (BinOp::Gt, Int(a), Int(b)) => Bool(a > b),
        (BinOp::Ge, Int(a), Int(b)) => Bool(a >= b),
        (BinOp::And | BinOp::Or, Bool(_), r @ Bool(_)) => r,
        (BinOp::Eq, a, b) => Bool(a.equals(&b).map_err(|m| EvalError { message: m, span })?),
        (BinOp::Ne, a, b) => Bool(!a.equals(&b).map_err(|m| EvalError { message: m, span })?),
        (op, a, b) => return fail(span, format!("bad operands for `{}`: {a} and {b}", op.symbol())),
    })
}
