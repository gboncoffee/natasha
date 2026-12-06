//! Hindley-Milner type inference (level-based generalization, union-find).

use std::fmt;
use std::rc::Rc;

use rustc_hash::FxHashMap;
use sw_graph::{BinOp, UnOp};

use crate::Diagnostic;
use crate::builtins::Builtin;
use crate::ir::{CellId, CellIr, CtorRef, Expr, FieldTy, Lit, Pat, Span, TyAnn, TyCon, VarId};

#[derive(Clone, Debug, PartialEq)]
pub enum Ty {
    /// Unification variable (index into the inference state).
    Var(u32),
    /// Generalized (quantified) variable of a [`Scheme`].
    Gen(u32),
    Con(TyCon, Vec<Ty>),
    Fn(Vec<Ty>, Box<Ty>),
    Tuple(Vec<Ty>),
}

impl Ty {
    pub fn con(c: TyCon) -> Ty {
        Ty::Con(c, vec![])
    }
}

/// A polymorphic type: `forall Gen(0..vars). ty`.
#[derive(Clone, Debug, PartialEq)]
pub struct Scheme {
    pub vars: u32,
    pub ty: Ty,
}

impl Scheme {
    pub fn mono(ty: Ty) -> Scheme {
        Scheme { vars: 0, ty }
    }
}

/// Information about a declared algebraic data type. Field types use
/// `Gen(i)` for the i-th type parameter.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeInfo {
    pub name: Rc<str>,
    pub params: u32,
    pub ctors: Vec<(Rc<str>, Vec<Ty>)>,
}

/// The type of a cell.
#[derive(Clone, Debug, PartialEq)]
pub enum CellType {
    Def(Scheme),
    Expr(Scheme),
    TypeDef(TypeInfo),
}

impl CellType {
    pub fn scheme(&self) -> Option<&Scheme> {
        match self {
            CellType::Def(s) | CellType::Expr(s) => Some(s),
            CellType::TypeDef(_) => None,
        }
    }
}

/// Access to the types of other cells.
pub trait GlobalTypes {
    fn cell_type(&self, cell: CellId) -> Option<&CellType>;
}

fn gen_name(i: u32) -> String {
    let letter = (b'a' + (i % 26) as u8) as char;
    if i < 26 { letter.to_string() } else { format!("{letter}{}", i / 26) }
}

fn fmt_ty(t: &Ty, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let list = |f: &mut fmt::Formatter<'_>, xs: &[Ty]| -> fmt::Result {
        for (i, x) in xs.iter().enumerate() {
            if i > 0 {
                write!(f, ", ")?;
            }
            fmt_ty(x, f)?;
        }
        Ok(())
    };
    match t {
        Ty::Var(v) => write!(f, "?{v}"),
        Ty::Gen(i) => write!(f, "{}", gen_name(*i)),
        Ty::Con(TyCon::Unit, _) => write!(f, "()"),
        Ty::Con(c, args) => {
            write!(f, "{}", c.name())?;
            if !args.is_empty() {
                write!(f, "<")?;
                list(f, args)?;
                write!(f, ">")?;
            }
            Ok(())
        }
        Ty::Fn(ps, r) => {
            if let [p @ (Ty::Con(..) | Ty::Var(_) | Ty::Gen(_))] = ps.as_slice()
                && !matches!(p, Ty::Con(TyCon::Unit, _))
            {
                fmt_ty(p, f)?;
            } else {
                write!(f, "(")?;
                list(f, ps)?;
                write!(f, ")")?;
            }
            write!(f, " -> ")?;
            fmt_ty(r, f)
        }
        Ty::Tuple(xs) => {
            write!(f, "(")?;
            list(f, xs)?;
            write!(f, ")")
        }
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt_ty(self, f)
    }
}

impl fmt::Display for Scheme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt_ty(&self.ty, f)
    }
}

impl fmt::Display for TypeInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "type {}", self.name)?;
        if self.params > 0 {
            write!(f, "<{}>", (0..self.params).map(gen_name).collect::<Vec<_>>().join(", "))?;
        }
        write!(f, " =")?;
        for (c, fields) in &self.ctors {
            write!(f, " | {c}")?;
            if !fields.is_empty() {
                write!(f, "(")?;
                for (i, x) in fields.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    fmt_ty(x, f)?;
                }
                write!(f, ")")?;
            }
        }
        Ok(())
    }
}

impl fmt::Display for CellType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CellType::Def(s) | CellType::Expr(s) => write!(f, "{s}"),
            CellType::TypeDef(t) => write!(f, "{t}"),
        }
    }
}

/// Type of a builtin function.
pub fn builtin_scheme(b: Builtin) -> Scheme {
    b.scheme()
}

/// Type of a constructor, given the information about its data type.
fn ctor_scheme(info: &TypeInfo, r: &CtorRef) -> Option<Scheme> {
    let (_, fields) = info.ctors.get(r.tag as usize)?;
    let result = Ty::Con(r.ty.clone(), (0..info.params).map(Ty::Gen).collect());
    let ty = if fields.is_empty() { result } else { Ty::Fn(fields.clone(), Box::new(result)) };
    Some(Scheme { vars: info.params, ty })
}

/// Data types provided by the language.
fn builtin_info(ty: &TyCon) -> Option<TypeInfo> {
    let c = Ty::con;
    Some(match ty {
        TyCon::List => list_info(),
        TyCon::Event => TypeInfo {
            name: "Event".into(),
            params: 0,
            ctors: vec![
                ("Key".into(), vec![c(TyCon::Text)]),
                ("Click".into(), vec![c(TyCon::Text), c(TyCon::Int), c(TyCon::Position)]),
                ("ClickOutside".into(), vec![c(TyCon::Text), c(TyCon::Int)]),
                ("Drag".into(), vec![c(TyCon::Text), c(TyCon::Position), c(TyCon::Position)]),
            ],
        },
        TyCon::Motion => TypeInfo {
            name: "Motion".into(),
            params: 0,
            ctors: crate::value::Motion::NAMES
                .iter()
                .map(|n| (n.to_string().into(), if *n == "To" { vec![c(TyCon::Position)] } else { vec![] }))
                .collect(),
        },
        TyCon::Option => TypeInfo {
            name: "Option".into(),
            params: 1,
            ctors: vec![("None".into(), vec![]), ("Some".into(), vec![Ty::Gen(0)])],
        },
        TyCon::Attr => TypeInfo {
            name: "Attr".into(),
            params: 0,
            ctors: crate::ir::ATTRS
                .iter()
                .map(|(n, field)| {
                    let fields = match (*field, *n) {
                        (false, _) => vec![],
                        (true, "Size") => vec![c(TyCon::Int)],
                        (true, _) => vec![c(TyCon::Text)],
                    };
                    (n.to_string().into(), fields)
                })
                .collect(),
        },
        TyCon::Rich => TypeInfo {
            name: "Rich".into(),
            params: 0,
            ctors: vec![
                ("Plain".into(), vec![c(TyCon::Text)]),
                ("Styled".into(), vec![c(TyCon::Attr), Ty::Con(TyCon::List, vec![c(TyCon::Rich)])]),
            ],
        },
        TyCon::Content => TypeInfo {
            name: "Content".into(),
            params: 0,
            ctors: vec![
                ("Paragraph".into(), vec![Ty::Con(TyCon::List, vec![c(TyCon::Rich)])]),
                ("Output".into(), vec![c(TyCon::Text), c(TyCon::Text)]),
                ("Error".into(), vec![c(TyCon::Text)]),
                ("Heading".into(), vec![c(TyCon::Int), Ty::Con(TyCon::List, vec![c(TyCon::Rich)])]),
                ("Item".into(), vec![c(TyCon::Int), c(TyCon::Text), Ty::Con(TyCon::List, vec![c(TyCon::Rich)])]),
            ],
        },
        TyCon::Result => TypeInfo {
            name: "Result".into(),
            params: 2,
            ctors: vec![("Ok".into(), vec![Ty::Gen(0)]), ("Err".into(), vec![Ty::Gen(1)])],
        },
        _ => return None,
    })
}

fn list_info() -> TypeInfo {
    TypeInfo {
        name: "List".into(),
        params: 1,
        ctors: vec![
            ("Nil".into(), vec![]),
            ("Cons".into(), vec![Ty::Gen(0), Ty::Con(TyCon::List, vec![Ty::Gen(0)])]),
        ],
    }
}

#[derive(Clone, Debug)]
enum Slot {
    Unbound(u32),
    Link(Ty),
}

struct Infer<'a> {
    slots: Vec<Slot>,
    level: u32,
    locals: FxHashMap<VarId, Scheme>,
    globals: &'a dyn GlobalTypes,
    cell: CellId,
    /// Monomorphic type of a recursive definition while it is being checked.
    self_ty: Option<Ty>,
    /// Uses of loaded documents' definitions and the types they need.
    fields: Vec<(FieldTy, Ty)>,
    /// Type of the definition being checked (before generalization).
    def_ty: Option<Ty>,
}

struct NoGlobals;

impl GlobalTypes for NoGlobals {
    fn cell_type(&self, _: CellId) -> Option<&CellType> {
        None
    }
}

/// Whether a definition of type `scheme` can be used where `expected` is
/// needed: `expected` must be an instance of it. In `expected`, `Gen`
/// variables are rigid (the definition using it was given a type that works
/// for any type there), and `Var` ones can be anything. `Err` holds both
/// types, for messages.
pub fn check_instance(scheme: &Scheme, expected: &Ty) -> Result<(), (String, String)> {
    fn flexible(inf: &mut Infer, t: &Ty, map: &mut FxHashMap<u32, Ty>) -> Ty {
        match t {
            Ty::Var(v) => {
                if let Some(t) = map.get(v) {
                    return t.clone();
                }
                let fresh = inf.fresh();
                map.insert(*v, fresh.clone());
                fresh
            }
            Ty::Con(c, a) => Ty::Con(c.clone(), a.iter().map(|x| flexible(inf, x, map)).collect()),
            Ty::Fn(p, r) => Ty::Fn(p.iter().map(|x| flexible(inf, x, map)).collect(), Box::new(flexible(inf, r, map))),
            Ty::Tuple(x) => Ty::Tuple(x.iter().map(|x| flexible(inf, x, map)).collect()),
            Ty::Gen(g) => Ty::Gen(*g),
        }
    }
    // Readable names for the rigid variables.
    fn rename(t: &Ty, names: &mut FxHashMap<u32, u32>) -> Ty {
        match t {
            Ty::Var(v) | Ty::Gen(v) => {
                let n = names.len() as u32;
                Ty::Gen(*names.entry(*v).or_insert(n))
            }
            Ty::Con(c, a) => Ty::Con(c.clone(), a.iter().map(|x| rename(x, names)).collect()),
            Ty::Fn(p, r) => Ty::Fn(p.iter().map(|x| rename(x, names)).collect(), Box::new(rename(r, names))),
            Ty::Tuple(x) => Ty::Tuple(x.iter().map(|x| rename(x, names)).collect()),
        }
    }
    let mut inf = Infer {
        slots: vec![],
        level: 1,
        locals: FxHashMap::default(),
        globals: &NoGlobals,
        cell: CellId::default(),
        self_ty: None,
        fields: vec![],
        def_ty: None,
    };
    let actual = inf.instantiate(scheme);
    let expected_flexible = flexible(&mut inf, expected, &mut FxHashMap::default());
    inf.unify(&expected_flexible, &actual, None)
        .map_err(|_| (scheme.to_string(), rename(expected, &mut FxHashMap::default()).to_string()))
}

type TResult<T> = Result<T, Diagnostic>;

fn err<T>(span: Span, message: String) -> TResult<T> {
    Err(Diagnostic { node: span, message })
}

/// Type checks a resolved cell.
pub fn check_cell(ir: &CellIr, cell: CellId, globals: &dyn GlobalTypes) -> TResult<CellType> {
    let mut inf =
        Infer { slots: vec![], level: 0, locals: FxHashMap::default(), globals, cell, self_ty: None, fields: vec![], def_ty: None };
    let ct = inf.cell(ir)?;
    // The variables of a definition's type are seen by other cells: uses of
    // loaded documents must work for any type there (rigid, `Gen`). The
    // others are internal (`Var`), and can be anything.
    fn vars(t: &Ty, out: &mut Vec<u32>) {
        match t {
            Ty::Var(v) => out.push(*v),
            Ty::Con(_, a) | Ty::Fn(a, _) | Ty::Tuple(a) => {
                a.iter().for_each(|x| vars(x, out));
                if let Ty::Fn(_, r) = t {
                    vars(r, out);
                }
            }
            Ty::Gen(_) => {}
        }
    }
    let mut escaping = vec![];
    if let Some(t) = inf.def_ty.take() {
        vars(&inf.zonk(&t), &mut escaping);
    }
    fn mark(t: &Ty, rigid: &[u32]) -> Ty {
        match t {
            Ty::Var(v) if rigid.contains(v) => Ty::Gen(*v),
            Ty::Con(c, a) => Ty::Con(c.clone(), a.iter().map(|x| mark(x, rigid)).collect()),
            Ty::Fn(p, r) => Ty::Fn(p.iter().map(|x| mark(x, rigid)).collect(), Box::new(mark(r, rigid))),
            Ty::Tuple(x) => Ty::Tuple(x.iter().map(|x| mark(x, rigid)).collect()),
            other => other.clone(),
        }
    }
    for (slot, t) in std::mem::take(&mut inf.fields) {
        *slot.borrow_mut() = Some(mark(&inf.zonk(&t), &escaping));
    }
    Ok(ct)
}

impl Infer<'_> {
    fn cell(&mut self, ir: &CellIr) -> TResult<CellType> {
        let inf = self;
        match ir {
            CellIr::Def { rec, ann, value, .. } => {
                inf.level += 1;
                if *rec {
                    inf.self_ty = Some(inf.fresh());
                }
                let ty = inf.expr(value)?;
                if let Some(a) = ann {
                    let at = inf.ann(a, &mut FxHashMap::default());
                    inf.unify(&at, &ty, value.span())?;
                }
                if let Some(st) = inf.self_ty.clone() {
                    inf.unify(&st, &ty, value.span())?;
                }
                inf.level -= 1;
                inf.def_ty = Some(ty.clone());
                Ok(CellType::Def(inf.generalize(&ty)))
            }
            CellIr::Expr(e) => {
                inf.level += 1;
                let ty = inf.expr(e)?;
                inf.level -= 1;
                Ok(CellType::Expr(inf.generalize(&ty)))
            }
            CellIr::TypeDef { name, params, ctors } => {
                let mut map: FxHashMap<Rc<str>, Ty> =
                    params.iter().enumerate().map(|(i, p)| (p.clone(), Ty::Gen(i as u32))).collect();
                let ctors = ctors
                    .iter()
                    .map(|(c, fields)| (c.clone(), fields.iter().map(|f| inf.ann(f, &mut map)).collect()))
                    .collect();
                Ok(CellType::TypeDef(TypeInfo { name: name.clone(), params: params.len() as u32, ctors }))
            }
        }
    }
}

impl Infer<'_> {
    fn fresh(&mut self) -> Ty {
        self.slots.push(Slot::Unbound(self.level));
        Ty::Var(self.slots.len() as u32 - 1)
    }

    fn shallow(&self, t: &Ty) -> Ty {
        let mut t = t.clone();
        while let Ty::Var(v) = t {
            match &self.slots[v as usize] {
                Slot::Link(next) => t = next.clone(),
                Slot::Unbound(_) => break,
            }
        }
        t
    }

    /// Fully substitutes solved variables (for display).
    fn zonk(&self, t: &Ty) -> Ty {
        match self.shallow(t) {
            Ty::Con(c, args) => Ty::Con(c, args.iter().map(|a| self.zonk(a)).collect()),
            Ty::Fn(ps, r) => Ty::Fn(ps.iter().map(|p| self.zonk(p)).collect(), Box::new(self.zonk(&r))),
            Ty::Tuple(xs) => Ty::Tuple(xs.iter().map(|x| self.zonk(x)).collect()),
            other => other,
        }
    }

    /// Renders types for error messages with readable variable names.
    fn show(&self, ts: &[&Ty]) -> Vec<String> {
        let mut names = FxHashMap::default();
        fn rename(t: &Ty, names: &mut FxHashMap<u32, u32>) -> Ty {
            match t {
                Ty::Var(v) => {
                    let n = names.len() as u32;
                    Ty::Gen(*names.entry(*v).or_insert(n))
                }
                Ty::Con(c, a) => Ty::Con(c.clone(), a.iter().map(|x| rename(x, names)).collect()),
                Ty::Fn(p, r) => Ty::Fn(p.iter().map(|x| rename(x, names)).collect(), Box::new(rename(r, names))),
                Ty::Tuple(x) => Ty::Tuple(x.iter().map(|x| rename(x, names)).collect()),
                Ty::Gen(g) => Ty::Gen(*g),
            }
        }
        ts.iter().map(|t| rename(&self.zonk(t), &mut names).to_string()).collect()
    }

    /// Occurs check plus level adjustment.
    fn occurs(&mut self, v: u32, level: u32, t: &Ty) -> bool {
        match self.shallow(t) {
            Ty::Var(w) => {
                if w == v {
                    return true;
                }
                if let Slot::Unbound(l) = self.slots[w as usize]
                    && l > level
                {
                    self.slots[w as usize] = Slot::Unbound(level);
                }
                false
            }
            Ty::Con(_, args) => args.iter().any(|a| self.occurs(v, level, a)),
            Ty::Fn(ps, r) => ps.iter().any(|p| self.occurs(v, level, p)) || self.occurs(v, level, &r),
            Ty::Tuple(xs) => xs.iter().any(|x| self.occurs(v, level, x)),
            Ty::Gen(_) => false,
        }
    }

    fn mismatch<T>(&self, expected: &Ty, found: &Ty, span: Span) -> TResult<T> {
        let s = self.show(&[expected, found]);
        err(span, format!("type mismatch: expected `{}`, found `{}`", s[0], s[1]))
    }

    /// Unifies `expected` with `found`.
    fn unify(&mut self, expected: &Ty, found: &Ty, span: Span) -> TResult<()> {
        let (a, b) = (self.shallow(expected), self.shallow(found));
        match (&a, &b) {
            (Ty::Var(x), Ty::Var(y)) if x == y => Ok(()),
            (Ty::Gen(x), Ty::Gen(y)) if x == y => Ok(()),
            (Ty::Var(x), t) | (t, Ty::Var(x)) => {
                let Slot::Unbound(level) = self.slots[*x as usize] else { unreachable!() };
                if self.occurs(*x, level, t) {
                    let s = self.show(&[&a, &b]);
                    return err(span, format!("infinite type: `{}` occurs in `{}`", s[0], s[1]));
                }
                self.slots[*x as usize] = Slot::Link(t.clone());
                Ok(())
            }
            (Ty::Con(c1, a1), Ty::Con(c2, a2)) if c1 == c2 && a1.len() == a2.len() => {
                for (x, y) in a1.iter().zip(a2) {
                    self.unify(x, y, span).or_else(|_| self.mismatch(&a, &b, span))?;
                }
                Ok(())
            }
            (Ty::Fn(p1, r1), Ty::Fn(p2, r2)) if p1.len() == p2.len() => {
                for (x, y) in p1.iter().zip(p2) {
                    self.unify(x, y, span).or_else(|_| self.mismatch(&a, &b, span))?;
                }
                self.unify(r1, r2, span).or_else(|_| self.mismatch(&a, &b, span))
            }
            (Ty::Tuple(x1), Ty::Tuple(x2)) if x1.len() == x2.len() => {
                for (x, y) in x1.iter().zip(x2) {
                    self.unify(x, y, span).or_else(|_| self.mismatch(&a, &b, span))?;
                }
                Ok(())
            }
            _ => self.mismatch(&a, &b, span),
        }
    }

    fn generalize(&self, t: &Ty) -> Scheme {
        let mut map: FxHashMap<u32, u32> = FxHashMap::default();
        fn go(inf: &Infer, t: &Ty, map: &mut FxHashMap<u32, u32>) -> Ty {
            match inf.shallow(t) {
                Ty::Var(v) => match inf.slots[v as usize] {
                    Slot::Unbound(l) if l > inf.level => {
                        let n = map.len() as u32;
                        Ty::Gen(*map.entry(v).or_insert(n))
                    }
                    _ => Ty::Var(v),
                },
                Ty::Con(c, a) => Ty::Con(c, a.iter().map(|x| go(inf, x, map)).collect()),
                Ty::Fn(p, r) => Ty::Fn(p.iter().map(|x| go(inf, x, map)).collect(), Box::new(go(inf, &r, map))),
                Ty::Tuple(x) => Ty::Tuple(x.iter().map(|x| go(inf, x, map)).collect()),
                g @ Ty::Gen(_) => g,
            }
        }
        let ty = go(self, t, &mut map);
        Scheme { vars: map.len() as u32, ty }
    }

    fn instantiate(&mut self, s: &Scheme) -> Ty {
        let vars: Vec<Ty> = (0..s.vars).map(|_| self.fresh()).collect();
        fn go(t: &Ty, vars: &[Ty]) -> Ty {
            match t {
                Ty::Gen(i) => vars[*i as usize].clone(),
                Ty::Con(c, a) => Ty::Con(c.clone(), a.iter().map(|x| go(x, vars)).collect()),
                Ty::Fn(p, r) => Ty::Fn(p.iter().map(|x| go(x, vars)).collect(), Box::new(go(r, vars))),
                Ty::Tuple(x) => Ty::Tuple(x.iter().map(|x| go(x, vars)).collect()),
                v @ Ty::Var(_) => v.clone(),
            }
        }
        go(&s.ty, &vars)
    }

    /// Converts an annotation; type variable names map to fresh variables
    /// (or to the entries already present in `vars`).
    fn ann(&mut self, a: &TyAnn, vars: &mut FxHashMap<Rc<str>, Ty>) -> Ty {
        match a {
            TyAnn::Unit => Ty::con(TyCon::Unit),
            TyAnn::Var(v) => {
                if let Some(t) = vars.get(v) {
                    return t.clone();
                }
                let t = self.fresh();
                vars.insert(v.clone(), t.clone());
                t
            }
            TyAnn::Con(c, args) => Ty::Con(c.clone(), args.iter().map(|x| self.ann(x, vars)).collect()),
            TyAnn::Fn(ps, r) => Ty::Fn(ps.iter().map(|x| self.ann(x, vars)).collect(), Box::new(self.ann(r, vars))),
            TyAnn::Tuple(xs) => Ty::Tuple(xs.iter().map(|x| self.ann(x, vars)).collect()),
        }
    }

    fn ctor_type(&mut self, r: &CtorRef, span: Span) -> TResult<Ty> {
        let scheme = match &r.ty {
            TyCon::List | TyCon::Event | TyCon::Motion | TyCon::Option | TyCon::Result | TyCon::Attr | TyCon::Rich | TyCon::Content => builtin_info(&r.ty).and_then(|info| ctor_scheme(&info, r)),
            TyCon::User(cell, _) => match self.globals.cell_type(*cell) {
                Some(CellType::TypeDef(info)) => ctor_scheme(info, r),
                _ => None,
            },
            _ => None,
        };
        match scheme {
            Some(s) => Ok(self.instantiate(&s)),
            None => err(span, format!("constructor `{}` is not available", r.name)),
        }
    }

    fn lit(&self, l: &Lit) -> Ty {
        Ty::con(match l {
            Lit::Int(_) => TyCon::Int,
            Lit::Str(_) => TyCon::Text,
            Lit::Bool(_) => TyCon::Bool,
            Lit::Unit => TyCon::Unit,
            Lit::Prose(_) => TyCon::Inline,
        })
    }

    fn expr(&mut self, e: &Expr) -> TResult<Ty> {
        let span = e.span();
        match e {
            Expr::Lit(l, _) => Ok(self.lit(l)),
            Expr::Local(v, _) => match self.locals.get(&v.id).cloned() {
                Some(s) => Ok(self.instantiate(&s)),
                None => err(span, format!("internal error: untyped local `{}`", v.name)),
            },
            Expr::Global(c, name, _) => {
                if *c == self.cell {
                    return match &self.self_ty {
                        Some(t) => Ok(t.clone()),
                        None => err(span, format!("`{name}` refers to itself")),
                    };
                }
                match self.globals.cell_type(*c).and_then(CellType::scheme).cloned() {
                    Some(s) => Ok(self.instantiate(&s)),
                    None => err(span, format!("`{name}` has no type (it has errors)")),
                }
            }
            Expr::Field(d, _, slot, _) => {
                let dt = self.expr(d)?;
                self.unify(&Ty::con(TyCon::Doc), &dt, d.span())?;
                let t = self.fresh();
                self.fields.push((slot.clone(), t.clone()));
                Ok(t)
            }
            Expr::Builtin(b, _) => Ok(self.instantiate(&builtin_scheme(*b))),
            Expr::Ctor(r, _) => self.ctor_type(r, span),
            Expr::Call(f, args, _) => {
                let ft = self.expr(f)?;
                // Calling a document visits it.
                if args.is_empty() && self.shallow(&ft) == Ty::con(TyCon::Doc) {
                    return Ok(Ty::con(TyCon::Action));
                }
                if let Ty::Fn(ps, _) = self.shallow(&ft)
                    && ps.len() != args.len()
                {
                    return err(span, format!("expected {} argument(s), found {}", ps.len(), args.len()));
                }
                let mut ats = vec![];
                for a in args {
                    ats.push(self.expr(a)?);
                }
                let ret = self.fresh();
                let expected = Ty::Fn(ats.clone(), Box::new(ret.clone()));
                if let Ty::Fn(ps, _) = self.shallow(&ft) {
                    // Report argument mismatches at the argument.
                    for ((p, a), arg) in ps.iter().zip(&ats).zip(args) {
                        self.unify(p, a, arg.span().or(span))?;
                    }
                }
                self.unify(&ft, &expected, span)?;
                Ok(ret)
            }
            Expr::Fn(params, body, _) => {
                let mut pts = vec![];
                let mut vars = FxHashMap::default();
                for (v, ann) in params {
                    let t = match ann {
                        Some(a) => self.ann(a, &mut vars),
                        None => self.fresh(),
                    };
                    self.locals.insert(v.id, Scheme::mono(t.clone()));
                    pts.push(t);
                }
                let r = self.expr(body)?;
                Ok(Ty::Fn(pts, Box::new(r)))
            }
            Expr::Let(l, _) => {
                self.level += 1;
                let self_t = self.fresh();
                if l.rec {
                    self.locals.insert(l.var.id, Scheme::mono(self_t.clone()));
                }
                let t = self.expr(&l.value)?;
                if let Some(a) = &l.ann {
                    let at = self.ann(a, &mut FxHashMap::default());
                    self.unify(&at, &t, l.value.span())?;
                }
                self.unify(&self_t, &t, l.value.span())?;
                self.level -= 1;
                let s = self.generalize(&t);
                self.locals.insert(l.var.id, s);
                self.expr(&l.body)
            }
            Expr::If(c, t, f, _) => {
                let ct = self.expr(c)?;
                self.unify(&Ty::con(TyCon::Bool), &ct, c.span())?;
                let tt = self.expr(t)?;
                let ft = self.expr(f)?;
                self.unify(&tt, &ft, f.span())?;
                Ok(tt)
            }
            Expr::Match(s, arms, _) => {
                let st = self.expr(s)?;
                let rt = self.fresh();
                for (p, body) in arms {
                    let pt = self.pat(p, body.span())?;
                    self.unify(&st, &pt, body.span())?;
                    let bt = self.expr(body)?;
                    self.unify(&rt, &bt, body.span())?;
                }
                Ok(rt)
            }
            Expr::Binary(op, l, r, _) => {
                use TyCon::*;
                let lt = self.expr(l)?;
                let rt = self.expr(r)?;
                let (operand, result) = match op {
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div => (Ty::con(Int), Ty::con(Int)),
                    BinOp::Concat => (Ty::con(Text), Ty::con(Text)),
                    BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => (Ty::con(Int), Ty::con(Bool)),
                    BinOp::And | BinOp::Or => (Ty::con(Bool), Ty::con(Bool)),
                    BinOp::Eq | BinOp::Ne => (self.fresh(), Ty::con(Bool)),
                };
                self.unify(&operand, &lt, l.span())?;
                self.unify(&operand, &rt, r.span())?;
                Ok(result)
            }
            Expr::Unary(op, x, _) => {
                let t = Ty::con(match op {
                    UnOp::Neg => TyCon::Int,
                    UnOp::Not => TyCon::Bool,
                });
                let xt = self.expr(x)?;
                self.unify(&t, &xt, x.span())?;
                Ok(t)
            }
            Expr::Tuple(xs, _) => Ok(Ty::Tuple(xs.iter().map(|x| self.expr(x)).collect::<TResult<_>>()?)),
            Expr::List(xs, _) => {
                let el = self.fresh();
                for x in xs {
                    let t = self.expr(x)?;
                    self.unify(&el, &t, x.span())?;
                }
                Ok(Ty::Con(TyCon::List, vec![el]))
            }
            Expr::Quote(x, _) => Ok(Ty::Con(TyCon::Code, vec![self.expr(x)?])),
            Expr::Splice(x, _) => {
                let t = self.fresh();
                let xt = self.expr(x)?;
                self.unify(&Ty::Con(TyCon::Code, vec![t.clone()]), &xt, x.span())?;
                Ok(t)
            }
            Expr::Lifted(_) | Expr::Hole(_) => Ok(self.fresh()),
        }
    }

    fn pat(&mut self, p: &Pat, span: Span) -> TResult<Ty> {
        match p {
            Pat::Wild => Ok(self.fresh()),
            Pat::Var(v) => {
                let t = self.fresh();
                self.locals.insert(v.id, Scheme::mono(t.clone()));
                Ok(t)
            }
            Pat::Lit(l) => Ok(self.lit(l)),
            Pat::Tuple(ps) => Ok(Ty::Tuple(ps.iter().map(|p| self.pat(p, span)).collect::<TResult<_>>()?)),
            Pat::Ctor(r, args) => {
                let ct = self.ctor_type(r, span)?;
                match ct {
                    Ty::Fn(fields, result) => {
                        for (f, a) in fields.iter().zip(args) {
                            let at = self.pat(a, span)?;
                            self.unify(f, &at, span)?;
                        }
                        Ok(*result)
                    }
                    t => Ok(t),
                }
            }
        }
    }
}
