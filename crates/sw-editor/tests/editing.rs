use sw_core::Engine;
use sw_editor::{Editor, NoLayout, Pos};

const KEYS: &str = r#"
let rec map = fn(f, xs) match xs with | [] => [] | Cons(x, r) => Cons(f(x), map(f, r)) end end;
map(fn(c) key(c, insert(c)) end, chars("abcdefghijklmnopqrstuvwxyz é"));
[key("Enter", insert("\n\n")), key("Backspace", delete_backward()), key("Delete", delete_forward()),
 key("Left", cursor_left()), key("Right", cursor_right()), key("Up", cursor_up()), key("Down", cursor_down()),
 key("Home", cursor_line_start()), key("End", cursor_line_end()),
 key("Ctrl+Z", undo()), key("Ctrl+Y", redo()), key("Ctrl+E", toggle_source()), key("Ctrl+Enter", new_code_cell()),
 key("Ctrl+Q", quit())];
"#;

fn editor(doc: &str) -> Editor {
    let engine = Engine::load(&format!("{doc}\n{KEYS}")).unwrap();
    assert!(engine.diagnostics().is_empty(), "{:?}", engine.diagnostics());
    Editor::new(engine, None)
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

/// First line of the view (the document content before the binding chips).
fn first_line(e: &Editor) -> String {
    e.view().plain().lines().next().unwrap_or("").to_string()
}

#[test]
fn nothing_is_built_in() {
    let mut e = Editor::new(Engine::load("/*text*/").unwrap(), None);
    assert!(!e.key("a", &NoLayout));
    assert!(!e.key("Ctrl+Z", &NoLayout));
    assert!(!e.key("Left", &NoLayout));
    assert_eq!(e.engine.source(), "/*text*/\n");
}

#[test]
fn typing_edits_the_prose_node() {
    let mut e = editor("/*Hello*/");
    keys(&mut e, &["End"]);
    assert_eq!(e.cursor_location(), Some((0, 5)));
    typing(&mut e, " world");
    assert_eq!(first_line(&e), "Hello world");
    assert!(e.engine.source().starts_with("/*Hello world*/\n"));
    keys(&mut e, &["Backspace", "Backspace"]);
    assert_eq!(first_line(&e), "Hello wor");
    keys(&mut e, &["Home", "Delete"]);
    assert_eq!(first_line(&e), "ello wor");
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(first_line(&e), "Hello wor");
}

#[test]
fn enter_starts_a_paragraph() {
    let mut e = editor("/*one*/");
    keys(&mut e, &["End"]);
    typing(&mut e, "\ntwo");
    let plain = e.view().plain();
    let mut lines = plain.lines();
    assert_eq!(lines.next(), Some("one"));
    assert_eq!(lines.next(), Some("two"));
}

#[test]
fn accented_characters() {
    let mut e = editor("/*caf*/");
    keys(&mut e, &["End"]);
    typing(&mut e, "é");
    assert_eq!(first_line(&e), "café");
    keys(&mut e, &["Backspace"]);
    assert_eq!(first_line(&e), "caf");
}

#[test]
fn cursor_skips_computed_text() {
    let mut e = editor("/*a*/ show_inline(123) /*b*/");
    assert_eq!(first_line(&e), "a123b");
    keys(&mut e, &["Right", "Right"]);
    // On the computed value: typing there creates new prose after it, never edits it.
    assert_eq!(e.cursor, Some(Pos::Cell(e.engine.items()[1])));
    keys(&mut e, &["Right"]);
    typing(&mut e, "x");
    assert_eq!(first_line(&e), "a123xb");
}

#[test]
fn typing_in_an_empty_document_creates_prose() {
    let engine = Engine::load(KEYS).unwrap();
    let mut e = Editor::new(engine, None);
    keys(&mut e, &["Ctrl+Enter"]);
    // A new code cell was opened; close it empty to remove it again.
    keys(&mut e, &["Ctrl+E"]);
    typing(&mut e, "hi");
    assert!(e.engine.source().contains("/*hi*/"), "{}", e.engine.source());
}

#[test]
fn source_editing_is_live() {
    let mut e = editor("let n = 5;\n/*Value: */ show_inline(n * 2)");
    assert_eq!(e.view().plain().lines().take(2).collect::<Vec<_>>(), [" let n ", "Value: 10"]);
    // Open the source of `let n = 5;` (cursor starts on its chip).
    keys(&mut e, &["Ctrl+E"]);
    assert_eq!(e.source.as_ref().unwrap().buffer, "let n = 5;");
    keys(&mut e, &["End", "Left", "Backspace"]);
    // `let n = ;` does not parse: the graph keeps the last valid version.
    assert!(e.source.as_ref().unwrap().error.is_some());
    assert!(e.view().plain().contains("Value: 10"));
    typing(&mut e, "z");
    // `let n = z;` parses but does not resolve: errors show in place.
    assert!(e.view().plain().contains("unbound name `z`"));
    keys(&mut e, &["Backspace"]);
    // Type a digit through a key bound here on the fly: bindings are just code.
    e.engine.append(r#"key("7", insert("7"));"#).unwrap();
    e.engine.update();
    keys(&mut e, &["7"]);
    assert!(e.view().plain().contains("Value: 14"), "{}", e.view().plain());
    keys(&mut e, &["Ctrl+E"]);
    assert!(e.source.is_none());
    assert!(e.engine.source().starts_with("let n = 7;"));
}

#[test]
fn source_cursor_follows_prose_position() {
    let mut e = editor("title(1, /*Big*/)");
    keys(&mut e, &["Right", "Ctrl+E"]);
    let src = e.source.as_ref().unwrap();
    assert_eq!(src.buffer, "title(1, /*Big*/);");
    assert_eq!(e.cursor, Some(Pos::Source("title(1, /*B".len())));
}

#[test]
fn new_code_cell_and_removal() {
    let mut e = editor("/*x*/");
    let before = e.engine.items().len();
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(e.engine.items().len(), before + 1);
    keys(&mut e, &["Ctrl+E"]);
    assert_eq!(e.engine.items().len(), before);
}

#[test]
fn quit_and_save_are_actions() {
    let dir = std::env::temp_dir().join(format!("sw-editor-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("doc.sw");
    std::fs::write(&path, format!("/*a*/\n{KEYS}\nkey(\"Ctrl+S\", save());")).unwrap();
    let mut e = Editor::open(&path).unwrap();
    keys(&mut e, &["End"]);
    typing(&mut e, "b");
    keys(&mut e, &["Ctrl+S"]);
    assert!(std::fs::read_to_string(&path).unwrap().starts_with("/*ab*/"));
    keys(&mut e, &["Ctrl+Q"]);
    assert!(e.quit);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn broken_binding_cell_keeps_keys() {
    let mut e = editor("/*x*/");
    // Break the cell holding the editing keys: they keep working.
    let keys_cell = e.engine.items().len() - 1;
    e.engine.set_item(keys_cell, r#"[key("Left", cursor_left(1))];"#).unwrap();
    e.engine.update();
    assert!(!e.engine.diagnostics().is_empty());
    assert!(e.key("End", &NoLayout));
    assert!(e.key("Ctrl+Z", &NoLayout));
}

#[test]
fn example_editor_document() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/editor.sw")).unwrap();
    let engine = Engine::load(&src).unwrap();
    assert!(engine.diagnostics().is_empty(), "{:?}", engine.diagnostics());
    let mut e = Editor::new(engine, None);
    assert_eq!(first_line(&e), "The Software");
    keys(&mut e, &["Ctrl+End"]);
    typing(&mut e, "Olá, ação! \"x\" \\ 1+1=2");
    assert!(e.engine.source().contains(r#"/*Olá, ação! "x" \\ 1+1=2*/"#), "{}", e.engine.source());
    assert!(e.view().plain().contains("The factorial of 10 is 3628800."));
}
