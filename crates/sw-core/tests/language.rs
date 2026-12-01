mod common;

use common::*;

#[test]
fn arithmetic_and_text() {
    assert_eq!(last("1 + 2 * 3 - 4 / 2"), "5");
    assert_eq!(last(r#""a" ++ int_to_text(42)"#), r#""a42""#);
    assert_eq!(last("!(1 < 2) || 3 >= 3 && 1 != 2"), "true");
    assert_eq!(last("(1, true, \"x\") == (1, true, \"x\")"), "true");
}

#[test]
fn functions_and_closures() {
    assert_eq!(last("let add = fn(x) fn(y) x + y end end; let add2 = add(2); add2(40)"), "42");
    assert_eq!(last("let compose = fn(f, g) fn(x) f(g(x)) end end; compose(fn(x) x * 2 end, fn(x) x + 1 end)(4)"), "10");
}

#[test]
fn recursion() {
    assert_eq!(last("let rec fact = fn(n) if n == 0 then 1 else n * fact(n - 1) end; fact(10)"), "3628800");
    assert_eq!(
        last("let rec even = fn(n) if n == 0 then true else let rec odd = fn(m) if m == 0 then false else even(m - 1) end in odd(n - 1) end; even(10)"),
        "true"
    );
    assert_eq!(last("let rec go = fn(n, acc) if n == 0 then acc else go(n - 1, acc + n) end in go(100, 0)"), "5050");
}

#[test]
fn algebraic_data_types() {
    let src = r#"
        type Shape = Circle(Int) | Rect(Int, Int);
        let area = fn(s) match s with | Circle(r) => 3 * r * r | Rect(w, h) => w * h end end;
        area(Circle(2)) + area(Rect(2, 5));
    "#;
    assert_eq!(last(src), "22");
    let src = r#"
        type Option<a> = None | Some(a);
        let rec find = fn(p, xs) match xs with
          | [] => None
          | Cons(x, rest) => if p(x) then Some(x) else find(p, rest)
        end end;
        (find(fn(x) x > 2 end, [1, 2, 3, 4]), find(fn(x) x > 9 end, [1]));
    "#;
    assert_eq!(last(src), "(Some(3), None)");
}

#[test]
fn definitions_are_order_independent() {
    let e = ok("double(21); let double = fn(x) x * 2 end;");
    assert_eq!(val(&e, 0), "42");
}

#[test]
fn let_polymorphism() {
    let e = ok("let id = fn(x) x end; (id(1), id(\"a\")); let pair = fn(x) (x, x) end;");
    assert_eq!(ty(&e, 0), "a -> a");
    assert_eq!(ty(&e, 1), "(Int, Text)");
    assert_eq!(ty(&e, 2), "a -> (a, a)");
    let e = ok("let rec map = fn(f, xs) match xs with | [] => [] | Cons(x, r) => Cons(f(x), map(f, r)) end end;");
    assert_eq!(ty(&e, 0), "(a -> b, List<a>) -> List<b>");
}

#[test]
fn annotations() {
    let e = ok("let f: Int -> Int = fn(x) x end; let g = fn(x: Text) x end;");
    assert_eq!(ty(&e, 0), "Int -> Int");
    assert_eq!(ty(&e, 1), "Text -> Text");
    let d = errors("let f: Int -> Text = fn(x) x end;");
    assert!(d[0].contains("type mismatch"), "{d:?}");
}

#[test]
fn type_errors() {
    let cases = [
        ("1 + true", "type mismatch: expected `Int`, found `Bool`"),
        ("if 1 then 2 else 3", "expected `Bool`, found `Int`"),
        ("[1, \"a\"]", "expected `Int`, found `Text`"),
        ("fn(x) x(x) end", "infinite type"),
        ("title(1)", "expected 2 argument(s), found 1"),
        ("let f = fn(x) x end; f(1, 2)", "expected 1 argument(s), found 2"),
        ("nope(1)", "unbound name `nope`"),
        ("match 1 with | Foo => 1 end", "unknown constructor `Foo`"),
        ("let x: List = 1;", "type `List` expects 1 argument(s)"),
        ("let x = 1; let x = 2;", "`x` is already defined"),
        ("let a = b; let b = a;", "cycle"),
        ("let f = fn(n) f(n) end;", "use `let rec`"),
    ];
    for (src, expected) in cases {
        let d = errors(src);
        assert!(d.iter().any(|m| m.contains(expected)), "{src}: expected `{expected}` in {d:#?}");
    }
}

#[test]
fn errors_block_only_dependents() {
    let e = engine("let a = 1 + true; let b = a + 1; let c = 2; c * 2");
    let d = e.diagnostics();
    assert_eq!(d.len(), 2, "{d:#?}");
    assert!(d[1].contains("depends on `a`, which has errors"));
    assert_eq!(val(&e, 3), "4");
}

#[test]
fn runtime_errors() {
    let d = errors("1 / 0");
    assert!(d[0].contains("division by zero"));
    let d = errors("match 3 with | 1 => 1 end");
    assert!(d[0].contains("no match arm"));
    let d = errors("let rec loop = fn(n) loop(n + 1) + 1 end; loop(0)");
    assert!(d[0].contains("call depth exceeded"), "{d:?}");
}
