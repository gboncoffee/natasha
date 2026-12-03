//! Textual representation of The Software documents.
//!
//! The text format is only a serialization of the program graph: parsing
//! builds nodes in a [`Graph`], printing renders the graph back in canonical
//! form. `/*` opens a prose (rich text) literal and `*/` closes it, so a
//! document reads as literate text interleaved with code.

mod lexer;
mod parser;
mod printer;

use std::fmt;

use sw_graph::{Graph, Node, NodeId};

pub use lexer::is_keyword;
pub use printer::{escape_prose, escape_str, print_document, print_item, print_node};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub offset: usize,
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl ParseError {
    pub(crate) fn at(src: &str, offset: usize, message: impl Into<String>) -> Self {
        let before = &src[..offset.min(src.len())];
        let line = before.matches('\n').count() + 1;
        let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
        ParseError { offset, line, column, message: message.into() }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.line, self.column, self.message)
    }
}

impl std::error::Error for ParseError {}

/// Parses a whole document into `g`, returning the new [`Node::Doc`] root.
pub fn parse_document(g: &mut Graph, src: &str) -> Result<NodeId, ParseError> {
    let items = parse_items(g, src)?;
    Ok(g.add(Node::Doc(items)))
}

/// Parses a sequence of items (detached from any document).
pub fn parse_items(g: &mut Graph, src: &str) -> Result<Vec<NodeId>, ParseError> {
    parser::Parser::new(src, g)?.items()
}

/// Parses exactly one item.
pub fn parse_item(g: &mut Graph, src: &str) -> Result<NodeId, ParseError> {
    let items = parse_items(g, src)?;
    match items.as_slice() {
        [one] => Ok(*one),
        [] => Err(ParseError::at(src, 0, "expected an item")),
        _ => Err(ParseError::at(src, 0, format!("expected one item, found {}", items.len()))),
    }
}

/// Parses a single expression.
pub fn parse_expr(g: &mut Graph, src: &str) -> Result<NodeId, ParseError> {
    let mut p = parser::Parser::new(src, g)?;
    let e = p.expr()?;
    if !p.at_eof() {
        return Err(ParseError::at(src, src.len(), "trailing input after expression"));
    }
    Ok(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = r#"title(1, /*O Software*/); /*
O */; italic(/*software*/); /* quer automatizar tudo.*/

key("F5", command("echo hello world"));
button("Say hello world", command("echo hello world"));
"#;

    fn roundtrip(src: &str) -> String {
        let mut g = Graph::new();
        let doc = parse_document(&mut g, src).unwrap_or_else(|e| panic!("{e}\n{src}"));
        let printed = print_document(&g, doc);
        let mut g2 = Graph::new();
        let doc2 = parse_document(&mut g2, &printed).unwrap_or_else(|e| panic!("{e}\n{printed}"));
        let printed2 = print_document(&g2, doc2);
        assert_eq!(printed, printed2, "printing is not stable");
        printed
    }

    #[test]
    fn example_roundtrip() {
        let printed = roundtrip(EXAMPLE);
        assert_eq!(
            printed,
            "title(1, /*O Software*/);\n/*\nO */\nitalic(/*software*/);\n/* quer automatizar tudo.*/\n\
             key(\"F5\", command(\"echo hello world\"));\n\
             button(\"Say hello world\", command(\"echo hello world\"));\n"
        );
    }

    #[test]
    fn expressions_roundtrip() {
        roundtrip(
            r#"
            type Option<a> = None | Some(a);
            type Tree<a> = | Leaf | Node(Tree<a>, a, Tree<a>);
            let rec len: List<a> -> Int = fn(xs) match xs with | [] => 0 | Cons(_, t) => 1 + len(t) end end;
            let f = fn(x: Int, g: (Int, Int) -> Int) g(x, -x) * (1 + 2) end;
            let t: ((Int, Bool)) -> () = fn(p) () end;
            (1 - 2) - 3; 1 - (2 - 3); -(-1); !true && false || 1 < 2;
            let x = 1 in if x == 1 then "a\n\"b\"" else "c";
            (if true then 1 else 2) + 3;
            [1, 2, 3]; (1, "x", /*y*/);
            quote { 1 + splice { m(quote { 2 }) } };
            match (1, 2) with | (a, b) => a | _ => -1 end;
            "#,
        );
    }

    #[test]
    fn modules_roundtrip() {
        let printed = roundtrip(
            "#no_prelude\nimport std.list;import std.text as t (join, Option);\nimport a.b ();\n\
             let x: list.Option<Int> = list.Some(1);\nmatch x with | list.Some(v) => t.join(\", \", [v]) | _ => \"\" end;",
        );
        assert!(printed.starts_with(
            "#no_prelude\nimport std.list;\nimport std.text as t (join, Option);\nimport a.b ();\nlet x: list.Option<Int> = list.Some(1);\n"
        ), "{printed}");
        let mut g = Graph::new();
        let doc = parse_document(&mut g, "import std.list as l (map);").unwrap();
        let Node::ImportItem(i) = g.get(g.items(doc)[0]) else { panic!() };
        assert_eq!((i.path.join("."), i.qualifier(), i.names.clone()), ("std.list".into(), "l", Some(vec!["map".to_string()])));
    }

    #[test]
    fn qualified_names_cannot_be_defined() {
        let mut g = Graph::new();
        for src in ["let a.b = 1;", "fn(a.b) 1 end;", "match 1 with | a.b => 1 end;", "type a.B = C;", "import a as b.c;"] {
            assert!(parse_document(&mut g, src).is_err(), "{src}");
        }
    }

    #[test]
    fn prose_escapes() {
        let mut g = Graph::new();
        let doc = parse_document(&mut g, r"/* a \*/ b \\ c **/").unwrap();
        let item = g.items(doc)[0];
        let Node::ExprItem(e) = g.get(item) else { panic!() };
        assert_eq!(g.get(*e), &Node::Prose(" a */ b \\ c *".into()));
        roundtrip(r"/* a \*/ b \\ c **/");
    }

    #[test]
    fn errors_have_positions() {
        let mut g = Graph::new();
        let err = parse_document(&mut g, "let x = ;").unwrap_err();
        assert_eq!((err.line, err.column), (1, 9));
        let err = parse_document(&mut g, "a;\n/* open").unwrap_err();
        assert_eq!(err.line, 2);
    }

    #[test]
    fn long_code_is_laid_out_on_lines() {
        let printed = roundtrip(
            "let rec len = fn(xs) match xs with | [] => 0 | Cons(_, r) => 1 + len(r) end end;\n\
             [key(\"Enter\", insert(\"x\")), key(\"Backspace\", delete_backward()), key(\"Delete\", delete_forward())];\n\
             f(1, 2);",
        );
        assert_eq!(
            printed,
            "let rec len = fn(xs)\n  match xs with\n  | [] => 0\n  | Cons(_, r) => 1 + len(r)\n  end\nend;\n\
             [\n  key(\"Enter\", insert(\"x\")),\n  key(\"Backspace\", delete_backward()),\n  key(\"Delete\", delete_forward())\n];\n\
             f(1, 2);\n"
        );
        for line in printed.lines() {
            assert!(line.chars().count() <= printer::WIDTH, "{line}");
        }
    }
}
