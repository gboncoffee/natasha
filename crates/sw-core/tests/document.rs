mod common;

use common::*;
use sw_core::Action;

#[test]
fn user_example_renders() {
    let e = sw_core::Engine::load(include_str!("../../../examples/hello.sw")).unwrap();
    assert!(e.diagnostics().is_empty(), "{:?}", e.diagnostics());
    let doc = e.document();
    assert_eq!(doc.to_markdown(), "# O Software\n\nO *software* quer automatizar tudo.");
    assert_eq!(doc.key("F5"), Some(&Action::Command("echo hello world".into(), None)));
    assert_eq!(doc.button("Say hello world"), Some(&Action::Command("echo hello world".into(), None)));
}

#[test]
fn text_is_kept_as_written_and_outputs() {
    let e = ok(r#"
        /*First   line
of text.

Second */ bold(/*line*/) /*.*/
        1 + 2;
        let greet = fn(name) cat([/*Hello, */, text(name), /*!*/]) end;
        greet("world");
        paragraph(code("x"));
        [title(2, /*A*/), title(3, /*B*/)];
        ();
    "#);
    assert_eq!(
        e.document().to_markdown(),
        "First   line\nof text.\n\nSecond **line**.\n\n```\n3 : Int\n```\n\nHello, world!\n\nx\n\n## A\n\n### B"
    );
}

/// Markup in the text: spans are rich text, lines are blocks; inline code
/// is computed in place.
#[test]
fn markup_is_formatted_text() {
    let e = sw_core::Engine::load(
        "<h1>Title <b>bold</b></h1>\nSome <i>italic <b>both</b></i> and <code>show_inline(1 + 1)</code>.\n\
         <ul>\n<li>one\n  <ol start=\"2\">\n  <li>two</li>\n  </ol>\n</li>\n<li><input type=\"checkbox\" checked/> done</li>\n</ul>\n\
         <pre>\nlet x = 1;\n</pre>\n",
    )
    .unwrap();
    assert!(e.diagnostics().is_empty(), "{:?}", e.diagnostics());
    assert_eq!(
        e.document().to_markdown(),
        "# Title **bold**\n\nSome *italic **both*** and 2.\n\n- one\n\n  2. two\n\n- [X] done"
    );
    let md = e.document().content_value().to_string();
    assert!(md.contains("Heading(1, "), "{md}");
    assert!(md.contains("Item(1, \"2.\", "), "{md}");
    assert!(md.contains("Item(0, \"[X]\", "), "{md}");
}

#[test]
fn errors_are_shown_in_place() {
    let e = engine("/*before*/ 1 + true; /*after*/");
    let md = e.document().to_markdown();
    assert!(md.starts_with("before\n\n> **error:** cell 1: type mismatch"), "{md}");
    assert!(md.ends_with("after"), "{md}");
}

#[test]
fn computed_values_inline() {
    let e = ok(r#"
        let rec fact = fn(n) if n == 0 then 1 else n * fact(n - 1) end;
        /*O fatorial de 5 é */ show_inline(fact(5)) /*; a lista é */ show_inline([1, 2]) /*, o nome é */ show_inline("Ana") /*.*/
        show((1, true));
    "#);
    assert_eq!(
        e.document().to_markdown(),
        "O fatorial de 5 é 120; a lista é [1, 2], o nome é Ana.\n\n```\n\"(1, true)\" : Text\n```"
    );
}

#[test]
fn hypertext_builds_meaning_from_attributes() {
    use sw_core::value::{Attr, Block, Inline};
    let e = ok("title(2, /*A*/); code(\"x\"); underline(strike(color(\"#ff000080\", /*y*/)));");
    let text = |t: &str| Inline::Text(t.into(), None);
    let styled = |a: Attr, i: Inline| Inline::Styled(a, vec![i]);
    let sw_core::Value::Block(b) = e.cell_value(e.items()[0]).unwrap() else { panic!() };
    assert!(matches!(&**b, Block::Line(sw_graph::Markup::Heading(2), None, _)), "{b:?}");
    let sw_core::Value::Inline(i) = e.cell_value(e.items()[1]).unwrap() else { panic!() };
    let code = styled(
        Attr::Font("Liberation Mono".into()),
        styled(Attr::Color([0xe7, 0x8c, 0x45, 255]), styled(Attr::Background([0x14, 0x14, 0x14, 255]), text("x"))),
    );
    assert_eq!(**i, code);
    assert_eq!(e.document().to_markdown().lines().last(), Some("x~~y~~"));
}

#[test]
fn bad_attributes_are_errors() {
    for (src, err) in [
        ("color(\"red\", /*a*/);", "bad color"),
        ("background(\"#12345\", /*a*/);", "bad color"),
        ("size(0, /*a*/);", "size must be between"),
        ("font(\"\", /*a*/);", "needs a family name"),
    ] {
        let md = engine(src).document().to_markdown();
        assert!(md.contains(err), "{src}: {md}");
    }
}

#[test]
fn prose_records_its_origin() {
    use sw_core::value::{Inline, Origin};
    let e = ok("/*ab\n\ncd*/ text(\"x\")");
    let prose_cell = e.items()[0];
    let sw_graph::Node::ExprItem(node) = e.graph().get(prose_cell) else { panic!() };
    let sw_core::Value::Inline(i) = e.cell_value(prose_cell).unwrap() else { panic!() };
    // Prose is kept as it is, newlines included.
    assert_eq!(**i, Inline::Text("ab\n\ncd".into(), Some(Origin { node: *node, start: 0 })));
    let sw_core::Value::Inline(i) = e.cell_value(e.items()[1]).unwrap() else { panic!() };
    assert_eq!(**i, Inline::Text("x".into(), None));
}

#[test]
fn editing_actions_are_values() {
    let e = ok(r#"
        let bindings = [key("a", insert("a")), key("Ctrl+Z", undo()), key("X", seq([move(Left), delete_forward()]))];
        bindings;
        chars("ab");
    "#);
    assert_eq!(ty(&e, 0), "List<Item>");
    assert_eq!(val(&e, 2), r#"["a", "b"]"#);
    let doc = e.document();
    assert_eq!(doc.key("Ctrl+Z"), Some(&Action::Undo));
    assert_eq!(doc.key("X").unwrap().to_string(), "seq([move(Left), delete_forward()])");
}

#[test]
fn bindings_survive_errors_in_their_cell() {
    let mut e = ok("key(\"F7\", insert(\"a\"));");
    e.set_item(0, r#"key("F7", insert(1));"#).unwrap();
    e.update();
    assert!(!e.diagnostics().is_empty());
    assert_eq!(e.document().key("F7"), Some(&Action::Insert("a".into())));
    // Removing the cell removes its bindings.
    e.remove_item(0).unwrap();
    e.update();
    assert_eq!(e.document().key("F7"), None);
}

#[test]
fn event_handlers_are_items_with_state() {
    let e = ok(r#"on_event(0, fn(n, ev) match ev with
          | Key("a") => (n + 1, insert("a"))
          | Click(b, 2, p) => (n, add_cursor(To(p)))
          | _ => (n, pass())
        end end);
        move(DocEnd);
    "#);
    assert_eq!(ty(&e, 0), "Item");
    assert_eq!(ty(&e, 1), "Action");
    let doc = e.document();
    // The document's own handler comes before the editor's.
    assert_eq!(doc.handlers.len(), 2);
    let h = doc.handlers[0].clone();
    let key = |k: &str| sw_core::Value::Data(std::rc::Rc::new(sw_core::value::Data {
        ctor: sw_core::ir::CtorRef::builtin("Key").unwrap(),
        fields: vec![sw_core::Value::text(k)],
    }));
    let r = e.call(&h.handle, vec![h.init.clone(), key("a")]).unwrap();
    assert_eq!(r.to_string(), r#"(1, insert("a"))"#);
    let r = e.call(&h.handle, vec![h.init.clone(), key("b")]).unwrap();
    assert_eq!(r.to_string(), "(0, pass())");
}

#[test]
fn motions_are_typed() {
    let mut e = sw_core::Engine::load_code("move(3);").unwrap();
    e.update();
    assert!(!e.diagnostics().is_empty());
}

#[test]
fn expansions_are_items() {
    let e = ok(r#"[expansion("if", "if ? then ? else ?"), prose_expansion("it", "italic(/**/)")];
        key("Tab", either(expand(), insert("  ")));
    "#);
    assert_eq!(ty(&e, 0), "List<Item>");
    let doc = e.document();
    let names: Vec<(String, bool)> = doc.expansions.iter().map(|x| (x.name.to_string(), x.prose)).collect();
    assert!(names.contains(&("if".to_string(), false)) && names.contains(&("it".to_string(), true)), "{names:?}");
    assert_eq!(doc.key("Tab").unwrap().to_string(), r#"either(expand(), insert("  "))"#);
}

#[test]
fn holes_are_errors_of_their_cell_only() {
    let e = engine("let a = 1 + ?; let ? = 2; let b = fn(?) 1 end; match 1 with | ? => 0 end; let c: ? = 1; let d = 3;");
    for i in 0..5 {
        assert!(!e.cell_errors(e.items()[i]).is_empty(), "cell {i}");
    }
    assert_eq!(val(&e, 5), "3");
    let d = e.diagnostics().join("\n");
    assert!(d.contains("hole (`?`) is still to be filled"), "{d}");
    assert!(d.contains("a name is still to be given"), "{d}");
}
