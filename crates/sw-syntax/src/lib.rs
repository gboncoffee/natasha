//! Textual representation of The Software documents.
//!
//! The text format is only a serialization of the program graph: parsing
//! builds nodes in a [`Graph`], printing renders the graph back in canonical
//! form. A document is text with markup (see [`markup`]) where code is in
//! blocks or between backquotes; inside code, `/*` opens a prose (rich text)
//! literal and `*/` closes it.

mod lexer;
pub mod markup;
mod parser;
mod printer;

use std::fmt;

use sw_graph::{BinOp, Graph, Node, NodeId};

pub use lexer::is_keyword;
pub use printer::{
    Highlight, HighlightSpan, Projection, SlotSpan, escape_prose, escape_str, print_code, print_document, print_item, print_node, project_item, project_node,
};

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
    let items = markup::parse_document_items(g, src)?;
    Ok(g.add(Node::Doc(items)))
}

/// Parses a sequence of items written as code (detached from any document).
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

/// Kinds of the pieces of code written as text, from its tokens alone (the
/// text need not parse): for coloring code that is being typed. Text that
/// does not even tokenize (an unterminated literal) has no kinds.
pub fn highlight_text(src: &str) -> Vec<HighlightSpan> {
    use lexer::{Kw, Tok};
    let Ok(toks) = lexer::tokenize(src) else { return vec![] };
    let mut out = vec![];
    let mut prev: Option<&Tok> = None;
    for t in &toks {
        let kind = match &t.tok {
            Tok::Kw(Kw::True | Kw::False) | Tok::Int(_) => Some(Highlight::Constant),
            Tok::Kw(_) | Tok::Directive(_) => Some(Highlight::Keyword),
            Tok::Str(_) => Some(Highlight::String),
            Tok::Prose(_) => Some(Highlight::Prose),
            Tok::Lower(_) if matches!(prev, Some(Tok::Kw(Kw::Let | Kw::Rec))) => Some(Highlight::Definition),
            Tok::Lower(_) => Some(Highlight::Variable),
            Tok::Upper(_) => Some(Highlight::Constructor),
            Tok::Sym("?") => Some(Highlight::Hole),
            Tok::Sym(s) if matches!(*s, "!" | "->" | "=>") || BinOp::ALL.iter().any(|op| op.symbol() == *s) => {
                Some(Highlight::Operator)
            }
            _ => None,
        };
        if let Some(kind) = kind {
            out.push(HighlightSpan { start: t.pos, end: t.end, kind });
        }
        prev = Some(&t.tok);
    }
    out
}

/// Parses a single pattern.
pub fn parse_pattern(g: &mut Graph, src: &str) -> Result<NodeId, ParseError> {
    let mut p = parser::Parser::new(src, g)?;
    let e = p.pattern()?;
    if !p.at_eof() {
        return Err(ParseError::at(src, src.len(), "trailing input after pattern"));
    }
    Ok(e)
}

/// Parses a single type.
pub fn parse_type(g: &mut Graph, src: &str) -> Result<NodeId, ParseError> {
    let mut p = parser::Parser::new(src, g)?;
    let e = p.ty()?;
    if !p.at_eof() {
        return Err(ParseError::at(src, src.len(), "trailing input after type"));
    }
    Ok(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = r#"title(1, /*O Software*/); /*
O */; italic(/*software*/); /* quer automatizar tudo.*/

key("F5", command("echo hello world", ""));
button("Say hello world", command("echo hello world", ""));
"#;

    /// Code printed, parsed and printed again: the same text.
    fn roundtrip(src: &str) -> String {
        let mut g = Graph::new();
        let items = parse_items(&mut g, src).unwrap_or_else(|e| panic!("{e}\n{src}"));
        let printed = print_code(&g, &items);
        let mut g2 = Graph::new();
        let items2 = parse_items(&mut g2, &printed).unwrap_or_else(|e| panic!("{e}\n{printed}"));
        let printed2 = print_code(&g2, &items2);
        assert_eq!(printed, printed2, "printing is not stable");
        printed
    }

    /// A document printed, parsed and printed again: the same text.
    fn doc_roundtrip(src: &str) -> String {
        let mut g = Graph::new();
        let doc = parse_document(&mut g, src).unwrap_or_else(|e| panic!("{e}\n{src}"));
        let printed = print_document(&g, doc);
        let mut g2 = Graph::new();
        let doc2 = parse_document(&mut g2, &printed).unwrap_or_else(|e| panic!("{e}\n{printed}"));
        let printed2 = print_document(&g2, doc2);
        assert_eq!(printed, printed2, "printing is not stable");
        printed
    }

    /// The cells of a document: what each one is, in short. Text is shown
    /// with its marks as `[kind start..end]` and its code as `` `code` ``.
    fn cells(src: &str) -> Vec<String> {
        let mut g = Graph::new();
        let doc = parse_document(&mut g, src).unwrap_or_else(|e| panic!("{e}\n{src}"));
        g.items(doc)
            .iter()
            .map(|&n| match g.get(n) {
                Node::TextItem(t) => {
                    let mut out = format!("{:?}", t.text.replace(sw_graph::text::EMBED, "@"));
                    for m in &t.marks {
                        out.push_str(&format!(" [{:?} {}..{}]", m.kind, m.start, m.end));
                    }
                    for &e in &t.embeds {
                        out.push_str(&format!(" `{}`", print_node(&g, e)));
                    }
                    out
                }
                _ => format!("`{}`", print_item(&g, n)),
            })
            .collect()
    }

    const DOCUMENT: &str = "# O Software\n\nO /software/ quer *automatizar `x + 1` tudo*.\n\
        - um\n  2. dois\n- [ ] três\n- [X] quatro\n```\nlet x = 1;\nkey(\"F5\", insert(\"a\"));\n```\nFim: `show(x)`\n";

    #[test]
    fn documents_are_text_with_markup() {
        assert_eq!(doc_roundtrip(DOCUMENT), DOCUMENT);
        let c = cells(DOCUMENT);
        assert_eq!(c.len(), 4, "{c:?}");
        assert_eq!(
            c[0],
            "\"O Software\\n\\nO software quer automatizar @ tudo.\\num\\ndois\\ntrês\\nquatro\" \
             [Heading(1) 0..10] [Bullet { indent: 0 } 50..52] [Numbered { indent: 1, n: 2 } 53..57] \
             [Check { indent: 0, done: false } 58..63] [Check { indent: 0, done: true } 64..70] \
             [Italic 14..22] [Bold 28..48] `x + 1`"
        );
        assert_eq!(c[1], "`let x = 1;`");
        assert_eq!(c[2], "`key(\"F5\", insert(\"a\"));`");
        assert_eq!(c[3], "\"Fim: @\\n\" `show(x)`");
    }

    #[test]
    fn markers_are_markup_anywhere_and_escaped_in_text() {
        // Not escaped, a marker is markup anywhere, in the middle of a word too.
        assert_eq!(cells("pala*vra* e ita/li/co"), ["\"palavra e italico\" [Bold 4..7] [Italic 13..15]"]);
        assert_eq!(cells("2 * 3 * 4"), ["\"2  3  4\" [Bold 2..5]"]);
        assert_eq!(cells("*a /b/ c*"), ["\"a b c\" [Bold 0..5] [Italic 2..3]"]);
        // Unclosed on its line, or empty, it is text.
        for src in ["a *b\nc d", "* item", "**", "#hashtag", "-dash", "1.5 m"] {
            assert_eq!(cells(src), [format!("{src:?}")], "{src}");
        }
        // In text, markers are always escaped: printing and reading give it back.
        for t in ["see std/editor.sw", "2 * 3 * 4", "a/b/c", "*", "x*y*z"] {
            let printed = markup::print_rich(&Graph::new(), &sw_graph::text::RichText::plain(t));
            assert_eq!(printed, t.replace('*', "\\*").replace('/', "\\/"));
            assert_eq!(cells(&printed), [format!("{t:?}")], "{printed}");
        }
        // Spans in the middle of words, or with spaces at their ends, read back.
        for src in ["pala*vra*", "*ne*gri*to*", "a* b *c", "x/y/z"] {
            assert_eq!(doc_roundtrip(src), src);
        }
    }

    #[test]
    fn text_that_looks_like_markup_is_escaped() {
        let texts = ["*not bold*", "/not italic/", "# not a title", "  - not an item", "3. not numbered", "```", "a `b` \\ c", "x\n- [ ] y"];
        for t in texts {
            let printed = markup::print_rich(&Graph::new(), &sw_graph::text::RichText::plain(t));
            assert_eq!(cells(&printed), [format!("{t:?}")], "{printed}");
        }
        // Inside a span, its closing marker is escaped.
        let t = sw_graph::text::RichText {
            text: "a* b".into(),
            marks: vec![sw_graph::text::Mark::span(0, 4, sw_graph::Markup::Bold)],
            embeds: vec![],
        };
        assert_eq!(markup::print_rich(&Graph::new(), &t), "*a\\* b*");
    }

    #[test]
    fn code_inside_text_and_blocks() {
        // The line breaks around a block of code are the block's.
        let src = "a\n```\nlet x = 1;\n1 + 1;\n```\n`f(1)` b\n\n```\n2;\n```\nc\n";
        assert_eq!(doc_roundtrip(src), src);
        assert_eq!(cells(src), ["\"a\"", "`let x = 1;`", "`1 + 1;`", "\"@ b\\n\" `f(1)`", "`2;`", "\"c\\n\""]);
        assert_eq!(cells("```\n1;\n```\n"), ["`1;`"]);
        assert_eq!(cells("```\n1;\n```\n# T\n"), ["`1;`", "\"T\\n\" [Heading(1) 0..1]"]);
        let mut g = Graph::new();
        assert!(parse_document(&mut g, "```\nlet x = 1;\n").is_err());
        let err = parse_document(&mut g, "a\n```\nlet x = ;\n```\n").unwrap_err();
        assert_eq!((err.line, err.column), (3, 9));
        let err = parse_document(&mut g, "text `1 +` more").unwrap_err();
        assert_eq!(err.line, 1);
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
            "#no_prelude\nlet list = import \"std/list\";import \"./a/b\";\nlet ? = import \"/x\";\n\
             let x: list.Option<Int> = list.Some(1);\nmatch x with | list.Some(v) => v | _ => 0 end;",
        );
        assert!(printed.starts_with(
            "#no_prelude\nlet list = import \"std/list\";\nimport \"./a/b\";\nlet ? = import \"/x\";\nlet x: list.Option<Int> = list.Some(1);\n"
        ), "{printed}");
        let mut g = Graph::new();
        let items = parse_items(&mut g, "let l = import \"std/list\";").unwrap();
        let Node::ImportItem(i) = g.get(items[0]) else { panic!() };
        assert_eq!((i.path.as_str(), i.name.as_deref()), ("std/list", Some("l")));
    }

    #[test]
    fn qualified_names_cannot_be_defined() {
        let mut g = Graph::new();
        for src in ["let a.b = 1;", "fn(a.b) 1 end;", "match 1 with | a.b => 1 end;", "type a.B = C;", "let a.b = import \"x\";", "import std.list;", "1 + import \"x\";", "import \"\";"] {
            assert!(parse_items(&mut g, src).is_err(), "{src}");
        }
    }

    #[test]
    fn holes_roundtrip() {
        let printed = roundtrip("let ? = ?; f(?, x); match ? with | ? => ? | Some(?) => fn(?, y: ?) ? end end; let z: ? -> List<?> = ?;");
        assert_eq!(
            printed,
            "let ? = ?;\nf(?, x);\nmatch ? with\n| ? => ?\n| Some(?) =>\n  fn(?, y: ?)\n    ?\n  end\nend;\nlet z: ? -> List<?> = ?;\n"
        );
        let mut g = Graph::new();
        let item = parse_item(&mut g, "let ? = ?;").unwrap();
        let Node::LetItem(b) = g.get(item) else { panic!() };
        assert_eq!((b.name.as_str(), g.get(b.value)), ("", &Node::Hole));
    }

    #[test]
    fn projection_marks_slots() {
        let mut g = Graph::new();
        let item = parse_item(&mut g, "let f = fn(x) g(x, 1) end;").unwrap();
        let p = project_item(&g, item);
        assert_eq!(p.text, "let f = fn(x)\n  g(x, 1)\nend;");
        let at = |slot: sw_graph::Slot| p.spans.iter().find(|s| s.slot == slot).map(|s| &p.text[s.start..s.end]);
        assert_eq!(at(sw_graph::Slot::Node(item)), Some(p.text.as_str()));
        assert_eq!(at(sw_graph::Slot::Name(item, 0)), Some("f"));
        let Node::LetItem(b) = g.get(item) else { panic!() };
        let Node::Fn(_, body) = g.get(b.value) else { panic!() };
        assert_eq!(at(sw_graph::Slot::Name(b.value, 0)), Some("x"));
        assert_eq!(at(sw_graph::Slot::Node(*body)), Some("g(x, 1)"));
    }

    #[test]
    fn code_is_highlighted_by_kind() {
        use Highlight as H;
        let src = "let f = fn(x: Int) if x > 0 then Some(\"a\") else /*b*/ end;";
        let mut g = Graph::new();
        let item = parse_item(&mut g, src).unwrap();
        let p = project_item(&g, item);
        let kinds = |spans: &[HighlightSpan], text: &str| -> Vec<(String, Highlight)> {
            spans.iter().map(|h| (text[h.start..h.end].to_string(), h.kind)).collect()
        };
        let expected: Vec<(String, Highlight)> = [
            ("let", H::Keyword),
            ("f", H::Definition),
            ("fn", H::Keyword),
            ("x", H::Definition),
            ("Int", H::Type),
            ("if", H::Keyword),
            ("x", H::Variable),
            (">", H::Operator),
            ("0", H::Constant),
            ("then", H::Keyword),
            ("Some", H::Constructor),
            ("\"a\"", H::String),
            ("else", H::Keyword),
            ("/*b*/", H::Prose),
            ("end", H::Keyword),
        ]
        .into_iter()
        .map(|(s, k)| (s.to_string(), k))
        .collect();
        assert_eq!(kinds(&p.highlights, &p.text), expected);
        // From the text alone, the same pieces (parameters and types are
        // only told apart by the graph).
        let from_text = kinds(&highlight_text(src), src);
        assert_eq!(from_text.len(), expected.len());
        assert_eq!(from_text[1], ("f".to_string(), H::Definition));
        assert_eq!(from_text[4], ("Int".to_string(), H::Constructor));
        assert!(highlight_text("f(/* open").is_empty());
    }

    #[test]
    fn prose_escapes() {
        let mut g = Graph::new();
        let items = parse_items(&mut g, r"/* a \*/ b \\ c **/").unwrap();
        let item = items[0];
        let Node::ExprItem(e) = g.get(item) else { panic!() };
        assert_eq!(g.get(*e), &Node::Prose(" a */ b \\ c *".into()));
        roundtrip(r"/* a \*/ b \\ c **/");
    }

    #[test]
    fn errors_have_positions() {
        let mut g = Graph::new();
        let err = parse_items(&mut g, "let x = ;").unwrap_err();
        assert_eq!((err.line, err.column), (1, 9));
        let err = parse_items(&mut g, "a;\n/* open").unwrap_err();
        assert_eq!(err.line, 2);
    }

    #[test]
    fn functions_conditionals_and_matches_always_break() {
        let printed = roundtrip("let rec fact = fn(n) if n == 0 then 1 else n * fact(n - 1) end; match x with | _ => 0 end;");
        assert_eq!(
            printed,
            "let rec fact = fn(n)\n  if n == 0 then\n    1\n  else\n    n * fact(n - 1)\nend;\nmatch x with\n| _ => 0\nend;\n"
        );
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
