mod common;

use common::*;

#[test]
fn quote_has_code_type() {
    let e = ok("quote { 1 + 2 }; let twice = fn(c) quote { splice { c } + splice { c } } end;");
    assert_eq!(ty(&e, 0), "Code<Int>");
    assert_eq!(ty(&e, 1), "Code<Int> -> Code<Int>");
    assert_eq!(val(&e, 0), "quote { (1 + 2) }");
}

#[test]
fn top_level_splice_is_a_macro() {
    let e = ok("let twice = fn(c) quote { splice { c } + splice { c } } end; splice { twice(quote { 21 }) }");
    assert_eq!(val(&e, 1), "42");
    assert_eq!(ty(&e, 1), "Int");
    let cell = e.items()[1];
    assert_eq!(e.elaborated(cell).unwrap().to_string(), "(21 + 21)");
    assert_eq!(e.stats.expansions, 1);
}

#[test]
fn staged_power() {
    // The classic staged power function: the recursion happens at compile time
    // and leaves a chain of multiplications.
    let src = r#"
        let rec power = fn(n, x) if n == 0 then quote { 1 } else quote { splice { x } * splice { power(n - 1, x) } } end;
        let cube = fn(y) splice { power(3, quote { y }) } end;
        cube(4);
    "#;
    let e = ok(src);
    assert_eq!(val(&e, 2), "64");
    assert_eq!(e.elaborated(e.items()[1]).unwrap().to_string(), "fn(y) (y * (y * (y * 1))) end");
}

#[test]
fn quotation_is_hygienic() {
    // `wrap` puts code under a binder named `x`; the code's own `x` must not be captured.
    let src = r#"
        let wrap = fn(c) quote { let x = 100 in splice { c } + x } end;
        let x = 1;
        splice { wrap(quote { x }) };
        splice { wrap(wrap(quote { 2 })) };
    "#;
    let e = ok(src);
    assert_eq!(val(&e, 2), "101");
    assert_eq!(val(&e, 3), "202");
}

#[test]
fn code_variables_cross_splices() {
    // A binder inside a quotation, referenced from a nested quotation inside a splice.
    let src = r#"
        let apply_to_var = fn(f) quote { fn(v) splice { f(quote { v }) } end } end;
        let inc = splice { apply_to_var(fn(c) quote { splice { c } + 1 } end) };
        inc(41);
    "#;
    let e = ok(src);
    assert_eq!(val(&e, 2), "42");
}

#[test]
fn cross_stage_persistence() {
    // A run-time value captured by a quotation is embedded in the code.
    let src = r#"
        let lift = fn(n) quote { n * 2 } end;
        splice { lift(21) };
    "#;
    assert_eq!(val(&ok(src), 1), "42");
}

#[test]
fn macros_generate_document_content() {
    let src = r#"
        let rec headings = fn(n) if n == 0 then quote { [] } else quote { Cons(title(n, cat([/*Level */, show_inline(n)])), splice { headings(n - 1) }) } end;
        splice { headings(2) };
    "#;
    let e = ok(src);
    assert_eq!(e.document().to_markdown(), "**Level 2**\n\n**Level 1**");
}

#[test]
fn staging_errors() {
    let d = errors("fn(y) splice { y } end");
    assert!(d[0].contains("bound at stage 0 and cannot be used at stage -1"), "{d:?}");
    let d = errors("splice { 1 }");
    assert!(d[0].contains("expected `Code<"), "{d:?}");
    let d = errors("let m = fn(c) quote { splice { c } ++ \"!\" } end; splice { m(quote { 1 }) }");
    assert!(d[0].contains("type mismatch"), "{d:?}");
}
