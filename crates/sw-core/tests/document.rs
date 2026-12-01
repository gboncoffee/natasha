mod common;

use common::*;
use sw_core::Action;

#[test]
fn user_example_renders() {
    let e = ok(include_str!("../../../examples/hello.sw"));
    let doc = e.document();
    assert_eq!(doc.to_markdown(), "# O Software\n\nO *software* quer automatizar tudo.");
    assert_eq!(doc.key("F5"), Some(&Action::Command("echo hello world".into())));
    assert_eq!(doc.button("Say hello world"), Some(&Action::Command("echo hello world".into())));
}

#[test]
fn paragraphs_and_outputs() {
    let e = ok(r#"
        /* First   paragraph
           continues here.

           Second */ bold(/*paragraph*/) /*.*/
        1 + 2;
        let greet = fn(name) cat([/*Hello, */, text(name), /*!*/]) end;
        greet("world");
        paragraph(code("x"));
        [title(2, /*A*/), title(3, /*B*/)];
        ();
    "#);
    assert_eq!(
        e.document().to_markdown(),
        "First paragraph continues here.\n\nSecond **paragraph**.\n\n```\n3 : Int\n```\n\nHello, world!\n\n`x`\n\n## A\n\n### B"
    );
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
