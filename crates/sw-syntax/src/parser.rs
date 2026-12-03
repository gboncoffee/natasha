//! Recursive descent parser building nodes directly into a [`Graph`].

use sw_graph::{Arm, BinOp, Binding, CtorDecl, Graph, Import, Node, NodeId, Param, TypeDecl, UnOp};

use crate::ParseError;
use crate::lexer::{Kw, Tok, Token, tokenize};

pub struct Parser<'s, 'g> {
    src: &'s str,
    toks: Vec<Token>,
    i: usize,
    g: &'g mut Graph,
}

type PResult<T> = Result<T, ParseError>;

impl<'s, 'g> Parser<'s, 'g> {
    pub fn new(src: &'s str, g: &'g mut Graph) -> PResult<Self> {
        Ok(Parser { src, toks: tokenize(src)?, i: 0, g })
    }

    fn peek(&self) -> &Tok {
        &self.toks[self.i].tok
    }

    fn peek_at(&self, n: usize) -> &Tok {
        &self.toks[(self.i + n).min(self.toks.len() - 1)].tok
    }

    fn pos(&self) -> usize {
        self.toks[self.i].pos
    }

    fn bump(&mut self) -> Tok {
        let t = self.toks[self.i].tok.clone();
        if self.i < self.toks.len() - 1 {
            self.i += 1;
        }
        t
    }

    fn err<T>(&self, msg: impl Into<String>) -> PResult<T> {
        Err(ParseError::at(self.src, self.pos(), msg))
    }

    fn describe(&self) -> String {
        match self.peek() {
            Tok::Int(n) => format!("integer `{n}`"),
            Tok::Str(_) => "string literal".into(),
            Tok::Prose(_) => "prose literal".into(),
            Tok::Lower(s) | Tok::Upper(s) => format!("`{s}`"),
            Tok::Kw(k) => format!("keyword `{}`", format!("{k:?}").to_lowercase()),
            Tok::Directive(d) => format!("directive `#{d}`"),
            Tok::Sym(s) => format!("`{s}`"),
            Tok::Eof => "end of input".into(),
        }
    }

    fn is_sym(&self, s: &str) -> bool {
        matches!(self.peek(), Tok::Sym(x) if *x == s)
    }

    fn is_kw(&self, k: Kw) -> bool {
        matches!(self.peek(), Tok::Kw(x) if *x == k)
    }

    fn eat_sym(&mut self, s: &str) -> bool {
        if self.is_sym(s) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn eat_kw(&mut self, k: Kw) -> bool {
        if self.is_kw(k) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn expect_sym(&mut self, s: &str) -> PResult<()> {
        if self.eat_sym(s) { Ok(()) } else { self.err(format!("expected `{s}`, found {}", self.describe())) }
    }

    fn expect_kw(&mut self, k: Kw) -> PResult<()> {
        if self.eat_kw(k) {
            Ok(())
        } else {
            self.err(format!("expected `{}`, found {}", format!("{k:?}").to_lowercase(), self.describe()))
        }
    }

    fn expect_lower(&mut self) -> PResult<String> {
        match self.peek().clone() {
            Tok::Lower(s) => {
                self.bump();
                Ok(s)
            }
            _ => self.err(format!("expected a name, found {}", self.describe())),
        }
    }

    /// A name that is not qualified (binders: definitions, parameters, …).
    fn expect_simple_lower(&mut self) -> PResult<String> {
        let at = self.pos();
        let name = self.expect_lower()?;
        if name.contains('.') {
            return Err(ParseError::at(self.src, at, format!("`{name}`: a qualified name cannot be defined here")));
        }
        Ok(name)
    }

    /// A binder's name, or `?` for a name still to be given (empty).
    fn binder_name(&mut self) -> PResult<String> {
        if self.eat_sym("?") { Ok(String::new()) } else { self.expect_simple_lower() }
    }

    fn expect_simple_upper(&mut self) -> PResult<String> {
        let at = self.pos();
        let name = self.expect_upper()?;
        if name.contains('.') {
            return Err(ParseError::at(self.src, at, format!("`{name}`: a qualified name cannot be defined here")));
        }
        Ok(name)
    }

    fn expect_upper(&mut self) -> PResult<String> {
        match self.peek().clone() {
            Tok::Upper(s) => {
                self.bump();
                Ok(s)
            }
            _ => self.err(format!("expected a capitalized name, found {}", self.describe())),
        }
    }

    fn add(&mut self, n: Node) -> NodeId {
        self.g.add(n)
    }

    /// Comma separated list until `close` (consumed).
    fn list<T>(&mut self, close: &str, mut f: impl FnMut(&mut Self) -> PResult<T>) -> PResult<Vec<T>> {
        let mut out = Vec::new();
        if self.eat_sym(close) {
            return Ok(out);
        }
        loop {
            out.push(f(self)?);
            if self.eat_sym(close) {
                return Ok(out);
            }
            self.expect_sym(",")?;
        }
    }

    // ---------------------------------------------------------------- items

    pub fn at_eof(&self) -> bool {
        matches!(self.peek(), Tok::Eof)
    }

    /// Parses all items until end of input. Semicolons between items are optional.
    pub fn items(&mut self) -> PResult<Vec<NodeId>> {
        let mut items = Vec::new();
        while self.eat_sym(";") {}
        while !self.at_eof() {
            items.push(self.item()?);
            while self.eat_sym(";") {}
        }
        Ok(items)
    }

    pub fn item(&mut self) -> PResult<NodeId> {
        if let Tok::Directive(d) = self.peek().clone() {
            self.bump();
            return Ok(self.add(Node::DirectiveItem(d)));
        }
        if self.eat_kw(Kw::Import) {
            return self.import_item(None);
        }
        if self.is_kw(Kw::Type) {
            return self.type_item();
        }
        if self.is_kw(Kw::Let) {
            // `let name = import "path"`: a module bound to a name.
            if (matches!(self.peek_at(1), Tok::Lower(_)) || matches!(self.peek_at(1), Tok::Sym(s) if *s == "?"))
                && matches!(self.peek_at(2), Tok::Sym(s) if *s == "=")
                && matches!(self.peek_at(3), Tok::Kw(Kw::Import))
            {
                self.bump();
                let name = self.binder_name()?;
                self.bump();
                self.bump();
                return self.import_item(Some(name));
            }
            self.bump();
            let binding = self.binding()?;
            if self.eat_kw(Kw::In) {
                let body = self.expr()?;
                let e = self.add(Node::LetIn(binding, body));
                return Ok(self.add(Node::ExprItem(e)));
            }
            return Ok(self.add(Node::LetItem(binding)));
        }
        let e = self.expr()?;
        Ok(self.add(Node::ExprItem(e)))
    }

    /// After `import`: the module's path, a string.
    fn import_item(&mut self, name: Option<String>) -> PResult<NodeId> {
        let Tok::Str(path) = self.peek().clone() else {
            return self.err(format!("expected the module's path (a string), found {}", self.describe()));
        };
        self.bump();
        if path.is_empty() {
            return self.err("the module's path is empty");
        }
        Ok(self.add(Node::ImportItem(Import { path, name })))
    }

    /// After `let`: `[rec] name [: type] = expr`.
    fn binding(&mut self) -> PResult<Binding> {
        let rec = self.eat_kw(Kw::Rec);
        let name = self.binder_name()?;
        let ann = if self.eat_sym(":") { Some(self.ty()?) } else { None };
        self.expect_sym("=")?;
        let value = self.expr()?;
        Ok(Binding { name, rec, ann, value })
    }

    fn type_item(&mut self) -> PResult<NodeId> {
        self.expect_kw(Kw::Type)?;
        let name = self.expect_simple_upper()?;
        let params = if self.eat_sym("<") { self.list(">", |p| p.expect_simple_lower())? } else { vec![] };
        self.expect_sym("=")?;
        self.eat_sym("|");
        let mut ctors = vec![];
        loop {
            let cname = self.expect_simple_upper()?;
            let fields = if self.eat_sym("(") { self.list(")", |p| p.ty())? } else { vec![] };
            ctors.push(CtorDecl { name: cname, fields });
            if !self.eat_sym("|") {
                break;
            }
        }
        Ok(self.add(Node::TypeItem(TypeDecl { name, params, ctors })))
    }

    // ---------------------------------------------------------- expressions

    pub fn expr(&mut self) -> PResult<NodeId> {
        self.binary(0)
    }

    fn peek_binop(&self) -> Option<BinOp> {
        match self.peek() {
            Tok::Sym(s) => BinOp::ALL.into_iter().find(|op| op.symbol() == *s),
            _ => None,
        }
    }

    fn binary(&mut self, min: u8) -> PResult<NodeId> {
        let lhs = self.unary()?;
        self.binary_rest(lhs, min)
    }

    fn binary_rest(&mut self, mut lhs: NodeId, min: u8) -> PResult<NodeId> {
        while let Some(op) = self.peek_binop() {
            let prec = op.precedence();
            if prec < min {
                break;
            }
            self.bump();
            let rhs = self.binary(prec + 1)?;
            lhs = self.add(Node::Binary(op, lhs, rhs));
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> PResult<NodeId> {
        if self.eat_sym("-") {
            let e = self.unary()?;
            return Ok(self.add(Node::Unary(UnOp::Neg, e)));
        }
        if self.eat_sym("!") {
            let e = self.unary()?;
            return Ok(self.add(Node::Unary(UnOp::Not, e)));
        }
        self.postfix()
    }

    fn postfix(&mut self) -> PResult<NodeId> {
        let is_prose = matches!(self.peek(), Tok::Prose(_));
        let mut e = self.atom()?;
        if is_prose {
            // Prose is never callable; this keeps `/* text */ (x)` two items.
            return Ok(e);
        }
        while self.eat_sym("(") {
            let args = self.list(")", |p| p.expr())?;
            e = self.add(Node::Call(e, args));
        }
        Ok(e)
    }

    fn atom(&mut self) -> PResult<NodeId> {
        let tok = self.peek().clone();
        let node = match tok {
            Tok::Int(n) => {
                self.bump();
                Node::Int(n)
            }
            Tok::Str(s) => {
                self.bump();
                Node::Str(s)
            }
            Tok::Prose(s) => {
                self.bump();
                Node::Prose(s)
            }
            Tok::Lower(s) | Tok::Upper(s) => {
                self.bump();
                Node::Var(s)
            }
            Tok::Sym("?") => {
                self.bump();
                Node::Hole
            }
            Tok::Kw(Kw::True) => {
                self.bump();
                Node::Bool(true)
            }
            Tok::Kw(Kw::False) => {
                self.bump();
                Node::Bool(false)
            }
            Tok::Sym("(") => {
                self.bump();
                let mut xs = self.list(")", |p| p.expr())?;
                match xs.len() {
                    0 => Node::Unit,
                    1 => return Ok(xs.pop().unwrap()),
                    _ => Node::Tuple(xs),
                }
            }
            Tok::Sym("[") => {
                self.bump();
                Node::List(self.list("]", |p| p.expr())?)
            }
            Tok::Kw(Kw::Quote) | Tok::Kw(Kw::Splice) => {
                self.bump();
                self.expect_sym("{")?;
                let e = self.expr()?;
                self.expect_sym("}")?;
                if tok == Tok::Kw(Kw::Quote) { Node::Quote(e) } else { Node::Splice(e) }
            }
            Tok::Kw(Kw::Let) => {
                self.bump();
                let b = self.binding()?;
                self.expect_kw(Kw::In)?;
                let body = self.expr()?;
                Node::LetIn(b, body)
            }
            Tok::Kw(Kw::If) => {
                self.bump();
                let c = self.expr()?;
                self.expect_kw(Kw::Then)?;
                let t = self.expr()?;
                self.expect_kw(Kw::Else)?;
                let e = self.expr()?;
                Node::If(c, t, e)
            }
            Tok::Kw(Kw::Fn) => {
                self.bump();
                self.expect_sym("(")?;
                let params = self.list(")", |p| {
                    let name = p.binder_name()?;
                    let ann = if p.eat_sym(":") { Some(p.ty()?) } else { None };
                    Ok(Param { name, ann })
                })?;
                let body = self.expr()?;
                self.expect_kw(Kw::End)?;
                Node::Fn(params, body)
            }
            Tok::Kw(Kw::Match) => {
                self.bump();
                let scrut = self.expr()?;
                self.expect_kw(Kw::With)?;
                let mut arms = vec![];
                while self.eat_sym("|") {
                    let pat = self.pattern()?;
                    self.expect_sym("=>")?;
                    let body = self.expr()?;
                    arms.push(Arm { pat, body });
                }
                if arms.is_empty() {
                    return self.err("expected at least one `| pattern => expr` arm");
                }
                self.expect_kw(Kw::End)?;
                Node::Match(scrut, arms)
            }
            Tok::Kw(Kw::Import) => {
                return self.err("`import` is a definition of its own: `let name = import \"path\";` at the top level");
            }
            _ => return self.err(format!("expected an expression, found {}", self.describe())),
        };
        Ok(self.add(node))
    }

    // ------------------------------------------------------------- patterns

    pub fn pattern(&mut self) -> PResult<NodeId> {
        let tok = self.peek().clone();
        let node = match tok {
            Tok::Lower(_) => {
                let s = self.expect_simple_lower()?;
                if s == "_" { Node::PWild } else { Node::PVar(s) }
            }
            Tok::Sym("?") => {
                self.bump();
                Node::Hole
            }
            Tok::Int(n) => {
                self.bump();
                Node::PInt(n)
            }
            Tok::Sym("-") if matches!(self.peek_at(1), Tok::Int(_)) => {
                self.bump();
                let Tok::Int(n) = self.bump() else { unreachable!() };
                Node::PInt(-n)
            }
            Tok::Str(s) => {
                self.bump();
                Node::PStr(s)
            }
            Tok::Kw(Kw::True) => {
                self.bump();
                Node::PBool(true)
            }
            Tok::Kw(Kw::False) => {
                self.bump();
                Node::PBool(false)
            }
            Tok::Sym("(") => {
                self.bump();
                let mut xs = self.list(")", |p| p.pattern())?;
                match xs.len() {
                    0 => Node::PUnit,
                    1 => return Ok(xs.pop().unwrap()),
                    _ => Node::PTuple(xs),
                }
            }
            Tok::Sym("[") => {
                self.bump();
                Node::PList(self.list("]", |p| p.pattern())?)
            }
            Tok::Upper(name) => {
                self.bump();
                let args = if self.eat_sym("(") { self.list(")", |p| p.pattern())? } else { vec![] };
                Node::PCtor(name, args)
            }
            _ => return self.err(format!("expected a pattern, found {}", self.describe())),
        };
        Ok(self.add(node))
    }

    // ---------------------------------------------------------------- types

    pub fn ty(&mut self) -> PResult<NodeId> {
        let (node, group) = match self.peek().clone() {
            Tok::Upper(name) => {
                self.bump();
                let args = if self.eat_sym("<") { self.list(">", |p| p.ty())? } else { vec![] };
                (Some(Node::TCon(name, args)), None)
            }
            Tok::Lower(_) => {
                let name = self.expect_simple_lower()?;
                (Some(Node::TVar(name)), None)
            }
            Tok::Sym("?") => {
                self.bump();
                (Some(Node::Hole), None)
            }
            Tok::Sym("(") => {
                self.bump();
                (None, Some(self.list(")", |p| p.ty())?))
            }
            _ => return self.err(format!("expected a type, found {}", self.describe())),
        };
        if self.eat_sym("->") {
            let params = match (node, group) {
                (Some(n), _) => vec![self.add(n)],
                (None, Some(g)) => g,
                _ => unreachable!(),
            };
            let ret = self.ty()?;
            return Ok(self.add(Node::TFn(params, ret)));
        }
        match (node, group) {
            (Some(n), _) => Ok(self.add(n)),
            (None, Some(mut g)) => match g.len() {
                0 => Ok(self.add(Node::TUnit)),
                1 => Ok(g.pop().unwrap()),
                _ => Ok(self.add(Node::TTuple(g))),
            },
            _ => unreachable!(),
        }
    }
}
