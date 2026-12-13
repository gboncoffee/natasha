//! Code edited by its structure: its nodes selected and gone through with
//! the arrows, deleted, added, raised and swapped, and templates expanded
//! and wrapped around it, their holes filled.

use natasha_doc::text::At;
use natasha_editor::{Action, BlockKind, Editor, Expansion, Motion, NoLayout, Pos};

fn editor(src: &str) -> Editor {
    Editor::from_source(src).unwrap()
}

/// A document of a block of code in `lang`, then a paragraph.
fn code(lang: &str, body: &str) -> Editor {
    editor(&format!("<pre lang=\"{lang}\">\n{body}\n</pre>\nafter\n"))
}

fn keys(e: &mut Editor, names: &[&str]) {
    for k in names {
        assert!(e.key(k, &NoLayout), "no binding for {k}");
    }
}

fn typing(e: &mut Editor, text: &str) {
    for c in text.chars() {
        let name = if c == '\n' { "Enter".to_string() } else { c.to_string() };
        keys(e, &[&name]);
    }
}

/// The cursor at the `n`-th byte of the text after `needle`.
fn at(e: &mut Editor, needle: &str, n: usize) {
    let o = e.doc.text.text.find(needle).unwrap_or_else(|| panic!("{needle:?} in {:?}", e.doc.text.text)) + n;
    e.run(&Action::Move(Motion::To(Pos::Text(At::new(o, 0)))), &NoLayout);
}

/// The text selected from the start of `from` to the end of `to`.
fn select(e: &mut Editor, from: &str, to: &str) {
    let a = e.doc.text.text.find(from).unwrap();
    let b = e.doc.text.text.find(to).unwrap() + to.len();
    e.run(&Action::Move(Motion::To(Pos::Text(At::new(a, 0)))), &NoLayout);
    e.run(&Action::Extend(Motion::To(Pos::Text(At::new(b, 0)))), &NoLayout);
}

fn text(e: &Editor) -> &str {
    &e.doc.text.text
}

fn selected(e: &Editor) -> String {
    e.selected_text()
}

#[test]
fn the_arrows_go_through_the_tree_of_a_node() {
    let mut e = code("rust", "fn f() {\n    g(a, b);\n    h();\n}");
    at(&mut e, "a, b", 0);
    keys(&mut e, &["Ctrl+Up"]);
    assert_eq!(selected(&e), "a");
    keys(&mut e, &["Right"]);
    assert_eq!(selected(&e), "b");
    // Past the last, to what holds it.
    keys(&mut e, &["Right"]);
    assert_eq!(selected(&e), "(a, b)");
    keys(&mut e, &["Up"]);
    assert_eq!(selected(&e), "g(a, b)");
    keys(&mut e, &["Up"]);
    assert_eq!(selected(&e), "g(a, b);");
    keys(&mut e, &["Right"]);
    assert_eq!(selected(&e), "h();");
    keys(&mut e, &["Left", "Down"]);
    assert_eq!(selected(&e), "g(a, b)");
    keys(&mut e, &["Down"]);
    assert_eq!(selected(&e), "g");
    // Ctrl+Up again goes up too.
    keys(&mut e, &["Ctrl+Up"]);
    assert_eq!(selected(&e), "g(a, b)");
    // Up from the outermost leaves the tree: the arrows move the cursor.
    keys(&mut e, &["Up", "Up", "Up"]);
    assert_eq!(selected(&e), "fn f() {\n    g(a, b);\n    h();\n}");
    keys(&mut e, &["Up"]);
    assert!(e.selections()[0].is_empty());
    keys(&mut e, &["Right", "Right"]);
    assert!(e.selections()[0].is_empty());
    // Any other action leaves the nodes: the arrows move the cursor.
    at(&mut e, "h()", 0);
    keys(&mut e, &["Ctrl+Up", "End"]);
    keys(&mut e, &["Left"]);
    assert!(e.selections()[0].is_empty());
    // Not in code, Ctrl+Up selects nothing.
    at(&mut e, "after", 1);
    assert!(!e.key("Ctrl+Up", &NoLayout) || e.selections()[0].is_empty());
    assert_eq!(e.status, "no node of code here");
}

#[test]
fn nodes_are_deleted_and_added_with_their_separators() {
    let mut e = code("rust", "fn f() {\n    g(a, b, c);\n    h();\n}");
    at(&mut e, "b, c", 0);
    keys(&mut e, &["Ctrl+Up", "Backspace"]);
    assert_eq!(text(&e), "fn f() {\n    g(a, c);\n    h();\n}\nafter\n");
    // The one before it is selected.
    assert_eq!(selected(&e), "a");
    // Enter starts another after it.
    keys(&mut e, &["Enter"]);
    typing(&mut e, "x");
    assert_eq!(text(&e), "fn f() {\n    g(a, x, c);\n    h();\n}\nafter\n");
    // Not on a node, Enter and Backspace are as ever.
    keys(&mut e, &["Backspace", "Enter"]);
    assert_eq!(text(&e), "fn f() {\n    g(a, \n    , c);\n    h();\n}\nafter\n");
    keys(&mut e, &["Ctrl+Z", "Ctrl+Z"]);
    assert_eq!(text(&e), "fn f() {\n    g(a, x, c);\n    h();\n}\nafter\n");
    // A statement goes with its line; one is added on a line of its own.
    at(&mut e, "h()", 0);
    keys(&mut e, &["Ctrl+Up", "Up"]);
    assert_eq!(selected(&e), "h()");
    // A node alone in another (the call of a statement) adds after that.
    keys(&mut e, &["Enter"]);
    typing(&mut e, "i();");
    assert_eq!(text(&e), "fn f() {\n    g(a, x, c);\n    h();\n    i();\n}\nafter\n");
    at(&mut e, "h()", 0);
    keys(&mut e, &["Ctrl+Up", "Up", "Up"]);
    assert_eq!(selected(&e), "h();");
    keys(&mut e, &["Delete"]);
    assert_eq!(text(&e), "fn f() {\n    g(a, x, c);\n    i();\n}\nafter\n");
    assert_eq!(selected(&e), "g(a, x, c);");
}

#[test]
fn nodes_swap_with_those_beside_them() {
    let mut e = code("go", "package p\n\nfunc f() {\n\tg(a, b)\n}");
    at(&mut e, "a, b", 0);
    keys(&mut e, &["Ctrl+Up", "Ctrl+Shift+Down"]);
    assert_eq!(text(&e), "package p\n\nfunc f() {\n\tg(b, a)\n}\nafter\n");
    assert_eq!(selected(&e), "a");
    // Still on the node: it goes back.
    keys(&mut e, &["Ctrl+Shift+Up"]);
    assert_eq!(text(&e), "package p\n\nfunc f() {\n\tg(a, b)\n}\nafter\n");
    assert_eq!(selected(&e), "a");
    // Nothing before the first.
    keys(&mut e, &["Ctrl+Shift+Up"]);
    assert_eq!(e.status, "no node beside it");
    // One undo each.
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(text(&e), "package p\n\nfunc f() {\n\tg(b, a)\n}\nafter\n");
}

#[test]
fn ctrl_u_raises_a_node_out_of_what_is_around_it() {
    let mut e = code("rust", "fn f() {\n    foo(x + 1)\n}");
    // At a cursor: its node.
    at(&mut e, "x + 1", 0);
    keys(&mut e, &["Ctrl+U"]);
    assert_eq!(text(&e), "fn f() {\n    foo(x)\n}\nafter\n");
    assert_eq!(selected(&e), "x");
    // On it still: out of the call.
    keys(&mut e, &["Ctrl+U"]);
    assert_eq!(text(&e), "fn f() {\n    x\n}\nafter\n");
    // A block out of an `if`, its lines moved to its indentation.
    let mut e = code("c", "int f(void) {\n  if (a) {\n    g();\n    h();\n  }\n}");
    select(&mut e, "{\n    g", "h();\n  }");
    keys(&mut e, &["Ctrl+Up"]);
    assert_eq!(selected(&e), "{\n    g();\n    h();\n  }");
    keys(&mut e, &["Ctrl+U"]);
    assert_eq!(text(&e), "int f(void) {\n  {\n    g();\n    h();\n  }\n}\nafter\n");
    // On a node with nothing around it, nothing else happens.
    at(&mut e, "int", 0);
    keys(&mut e, &["Ctrl+Up", "Ctrl+U"]);
    assert_eq!(e.status, "nothing around it to replace");
    assert_eq!(text(&e), "int f(void) {\n  {\n    g();\n    h();\n  }\n}\nafter\n");
    // In the text, Ctrl+U removes the formatting, as ever.
    let mut e = editor("a <b>bold</b> word\n");
    at(&mut e, "old", 0);
    keys(&mut e, &["Ctrl+U"]);
    assert_eq!(e.doc.source(), "a bold word\n");
}

#[test]
fn templates_expand_and_their_holes_are_filled() {
    let mut e = code("rust", "fn f() {\n    \n}");
    at(&mut e, "    \n}", 4);
    typing(&mut e, "i");
    // Only a whole name is offered.
    assert_eq!(e.suggestions(), vec![]);
    typing(&mut e, "f");
    assert_eq!(e.suggestions(), vec![Expansion { name: "if", kind: "if cond { … }", code: true }]);
    keys(&mut e, &["Tab"]);
    assert_eq!(text(&e), "fn f() {\n    if cond {\n      body\n    }\n}\nafter\n");
    assert_eq!(selected(&e), "cond");
    // The holes show as such.
    let pre = e.view().blocks.iter().find(|b| matches!(b.kind, BlockKind::Pre { .. })).unwrap();
    let holes: Vec<&str> = pre.runs.iter().filter(|r| r.style.hole).map(|r| r.text.as_str()).collect();
    assert_eq!(holes, ["cond", "body"]);
    // Tab goes from one to the next, Shift+Tab back.
    keys(&mut e, &["Tab"]);
    assert_eq!(selected(&e), "body");
    keys(&mut e, &["Tab"]);
    assert_eq!(selected(&e), "cond");
    keys(&mut e, &["Shift+Tab"]);
    assert_eq!(selected(&e), "body");
    keys(&mut e, &["Shift+Tab"]);
    typing(&mut e, "ok");
    // Filled, it is no hole: Tab goes to the one left.
    keys(&mut e, &["Tab"]);
    assert_eq!(selected(&e), "body");
    typing(&mut e, "go()");
    assert_eq!(text(&e), "fn f() {\n    if ok {\n      go()\n    }\n}\nafter\n");
    // With none left, Tab indents.
    keys(&mut e, &["Tab"]);
    assert_eq!(text(&e), "fn f() {\n    if ok {\n      go()  \n    }\n}\nafter\n");
    // Undo brings the holes back.
    keys(&mut e, &["Ctrl+Z", "Ctrl+Z"]);
    assert_eq!(text(&e), "fn f() {\n    if ok {\n      body\n    }\n}\nafter\n");
    assert_eq!(selected(&e), "body");
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(text(&e), "fn f() {\n    if cond {\n      body\n    }\n}\nafter\n");
    assert_eq!(selected(&e), "cond");
    keys(&mut e, &["Tab"]);
    assert_eq!(selected(&e), "body");
    // A word naming none: Tab indents.
    let mut e = code("go", "package p");
    at(&mut e, "package p", 9);
    typing(&mut e, "\nx");
    keys(&mut e, &["Tab"]);
    assert_eq!(text(&e), "package p\nx \nafter\n");
    // Templates of Go: `iferr`.
    let mut e = code("go", "func f() error {\n\terr := g()\n\t\n}");
    at(&mut e, "\t\n}", 1);
    typing(&mut e, "iferr");
    keys(&mut e, &["Tab"]);
    assert_eq!(text(&e), "func f() error {\n\terr := g()\n\tif err != nil {\n\t  return err\n\t}\n}\nafter\n");
    assert_eq!(selected(&e), "err");
}

#[test]
fn the_selection_is_wrapped_in_a_template() {
    let mut e = code("rust", "fn f() {\n    a();\n    b();\n}");
    select(&mut e, "a();", "b();");
    keys(&mut e, &["Alt+W"]);
    assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Wrap in: "));
    assert!(e.prompt.as_ref().unwrap().matches.iter().any(|m| m.text == "while"));
    typing(&mut e, "if");
    keys(&mut e, &["Enter"]);
    assert_eq!(text(&e), "fn f() {\n    if cond {\n      a();\n      b();\n    }\n}\nafter\n");
    assert_eq!(selected(&e), "cond");
    // A node, in a template with a hole for it.
    at(&mut e, "cond", 0);
    keys(&mut e, &["Ctrl+Up"]);
    keys(&mut e, &["Alt+W"]);
    typing(&mut e, "Some");
    keys(&mut e, &["Enter"]);
    assert_eq!(text(&e), "fn f() {\n    if Some(cond) {\n      a();\n      b();\n    }\n}\nafter\n");
    // Of SystemVerilog.
    let mut e = code("systemverilog", "module m;\n  x = 1;\nendmodule");
    select(&mut e, "x = 1;", "x = 1;");
    e.run(&Action::Wrap("always_comb".into()), &NoLayout);
    assert_eq!(text(&e), "module m;\n  always_comb begin\n    x = 1;\n  end\nendmodule\nafter\n");
    // No template of that name.
    e.run(&Action::Wrap("nope".into()), &NoLayout);
    assert_eq!(e.status, "no template nope here");
}

#[test]
fn a_document_read_only_is_not_changed_by_its_structure() {
    let mut e = code("rust", "fn f() { g(a, b); }");
    e.run(&Action::Tag("read_only".into()), &NoLayout);
    let before = text(&e).to_string();
    at(&mut e, "a, b", 0);
    keys(&mut e, &["Ctrl+Up"]);
    assert_eq!(selected(&e), "a");
    keys(&mut e, &["Backspace", "Ctrl+Shift+Down", "Ctrl+U"]);
    assert_eq!(text(&e), before);
}

#[test]
fn the_code_menu_runs_the_commands() {
    let mut e = code("rust", "fn f() { g(a, b); }");
    at(&mut e, "a, b", 0);
    e.run(&natasha_editor::keys::command("select-node").unwrap(), &NoLayout);
    assert_eq!(selected(&e), "a");
    e.run(&natasha_editor::keys::command("next-node").unwrap(), &NoLayout);
    assert_eq!(selected(&e), "b");
    e.run(&natasha_editor::keys::command("move-node-up").unwrap(), &NoLayout);
    assert_eq!(text(&e), "fn f() { g(b, a); }\nafter\n");
    e.run(&natasha_editor::keys::command("delete-node").unwrap(), &NoLayout);
    assert_eq!(text(&e), "fn f() { g(a); }\nafter\n");
}
