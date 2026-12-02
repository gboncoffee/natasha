use sw_core::Engine;
use sw_editor::{Editor, NoLayout, Pos};

const KEYS: &str = r#"
let rec map = fn(f, xs) match xs with | [] => [] | Cons(x, r) => Cons(f(x), map(f, r)) end end;
map(fn(c) key(c, insert(c)) end, chars("abcdefghijklmnopqrstuvwxyz é"));
[key("Enter", insert("\n\n")), key("Backspace", delete_backward()), key("Delete", delete_forward()),
 key("Left", move(Left)), key("Right", move(Right)), key("Up", move(Up)), key("Down", move(Down)),
 key("Home", move(LineStart)), key("End", move(LineEnd)),
 key("Shift+Left", extend(Left)), key("Shift+Right", extend(Right)), key("Shift+Home", extend(LineStart)),
 key("Shift+End", extend(LineEnd)), key("Alt+Down", add_cursor(Down)), key("Escape", single_cursor()),
 key("Ctrl+Z", undo()), key("Ctrl+Y", redo()), key("Ctrl+E", toggle_source()), key("Ctrl+Enter", new_code_cell()),
 key("Ctrl+Q", quit())];
on_event((), fn(s, ev) match ev with
  | Click("Left", _, p) => (s, move(To(p)))
  | Click("Shift+Left", _, p) => (s, extend(To(p)))
  | Click("Alt+Left", _, p) => (s, add_cursor(To(p)))
  | _ => (s, pass())
end end);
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
fn moving_onto_computed_text_edits_its_code() {
    let mut e = editor("/*a*/ show_inline(123) /*b*/");
    assert_eq!(first_line(&e), "a123b");
    keys(&mut e, &["Right", "Right"]);
    // On the computed value: its source opens, the cursor at its start.
    let src = e.source.as_ref().unwrap();
    assert_eq!((src.cell, src.buffer.as_str()), (e.engine.items()[1], "show_inline(123);"));
    assert_eq!(e.cursor(), Some(Pos::Source(0)));
    keys(&mut e, &["End", "Right"]);
    // Leaving the source closes it; the text after the value is edited.
    assert!(e.source.is_none());
    typing(&mut e, "x");
    assert_eq!(first_line(&e), "a123xb");
    // Coming back from the right enters the source at its end.
    keys(&mut e, &["Left", "Left"]);
    assert_eq!(e.cursor(), Some(Pos::Source("show_inline(123);".len())));
    keys(&mut e, &["Home", "Left"]);
    assert!(e.source.is_none());
}

#[test]
fn clicking_computed_text_opens_its_source() {
    let mut e = editor("/*a*/ show_inline(123) /*b*/");
    // "a123b": a click on the "2".
    e.pointer("Left", 1, 0, 2, &NoLayout);
    assert_eq!(e.source.as_ref().map(|s| s.cell), Some(e.engine.items()[1]));
    // A click on prose closes it again.
    let b = e.view().plain().lines().position(|l| l.contains('b')).unwrap();
    let col = e.view().blocks[b].text().find('b').unwrap();
    e.pointer("Left", 1, b, col + 1, &NoLayout);
    assert!(e.source.is_none());
    assert_eq!(first_line(&e), "a123b");
}

#[test]
fn closing_a_source_keeps_the_cursor_on_its_cell() {
    let mut e = editor("/*a*/ show_inline(123) /*b*/");
    keys(&mut e, &["Right", "Right", "Ctrl+E"]);
    assert!(e.source.is_none());
    assert_eq!(e.cursor(), Some(Pos::Cell(e.engine.items()[1])));
    // Ctrl+E reopens it; typing after closing starts prose after the cell.
    keys(&mut e, &["Ctrl+E"]);
    assert!(e.source.is_some());
    keys(&mut e, &["Ctrl+E"]);
    typing(&mut e, "x");
    assert_eq!(first_line(&e), "a123xb");
    assert!(e.source.is_none());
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
    assert_eq!(e.view().plain().lines().take(2).collect::<Vec<_>>(), ["let n = 5;", "Value: 10"]);
    // The cursor starts on the chip of `let n = 5;`, so its source is open.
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
    assert_eq!(e.cursor(), Some(Pos::Source("title(1, /*B".len())));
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
    e.engine.set_item(keys_cell, r#"[key("Left", move(1))];"#).unwrap();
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
    // The last cell is code: close its source to add prose after it.
    keys(&mut e, &["Ctrl+End", "Ctrl+E"]);
    typing(&mut e, "Olá, ação! \"x\" \\ 1+1=2");
    assert!(e.engine.source().contains(r#"/*Olá, ação! "x" \\ 1+1=2*/"#), "{}", e.engine.source());
    assert!(e.view().plain().contains("The factorial of 10 is 3628800."));
}

#[test]
fn shift_selects_and_typing_replaces() {
    let mut e = editor("/*Hello world*/");
    keys(&mut e, &["End", "Shift+Left", "Shift+Left", "Shift+Left", "Shift+Left", "Shift+Left"]);
    assert_eq!(e.selected_ranges(), vec![(0, 6, 11)]);
    typing(&mut e, "you");
    assert_eq!(first_line(&e), "Hello you");
    assert!(e.selections()[0].is_empty());
    keys(&mut e, &["Shift+Home", "Backspace"]);
    assert_eq!(first_line(&e), "");
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(first_line(&e), "Hello you");
}

#[test]
fn several_cursors_type_together_and_undo_as_one() {
    let mut e = editor("/*ab\n\ncd*/");
    assert_eq!(e.view().plain().lines().take(2).collect::<Vec<_>>(), ["ab", "cd"]);
    keys(&mut e, &["Alt+Down"]);
    assert_eq!(e.selections().len(), 2);
    typing(&mut e, "x");
    assert_eq!(e.view().plain().lines().take(2).collect::<Vec<_>>(), ["xab", "xcd"]);
    keys(&mut e, &["Right", "Backspace"]);
    assert_eq!(e.view().plain().lines().take(2).collect::<Vec<_>>(), ["xb", "xd"]);
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(e.view().plain().lines().take(2).collect::<Vec<_>>(), ["xab", "xcd"]);
    keys(&mut e, &["Escape"]);
    assert_eq!(e.selections().len(), 1);
}

#[test]
fn cursors_on_the_same_text_stay_consistent() {
    let mut e = editor("/*abc*/");
    // Cursors at offsets 1 and 3 of the same prose node.
    keys(&mut e, &["Right"]);
    e.pointer("Alt+Left", 1, 0, 3, &NoLayout);
    assert_eq!(e.selections().len(), 2);
    typing(&mut e, "x");
    assert_eq!(first_line(&e), "axbcx");
    keys(&mut e, &["Backspace"]);
    assert_eq!(first_line(&e), "abc");
}

#[test]
fn clicks_are_events_for_the_document() {
    let mut e = editor("/*Hello world*/");
    e.pointer("Left", 1, 0, 6, &NoLayout);
    assert_eq!(e.cursor_location(), Some((0, 6)));
    e.pointer("Shift+Left", 1, 0, 11, &NoLayout);
    assert_eq!(e.selected_ranges(), vec![(0, 6, 11)]);
    // Unhandled clicks do nothing: there is no built-in mouse behavior.
    assert!(!e.pointer("Right", 1, 0, 0, &NoLayout));
    let mut bare = Editor::new(Engine::load("/*text*/").unwrap(), None);
    assert!(!bare.pointer("Left", 1, 0, 2, &NoLayout));
}

#[test]
fn handlers_keep_state_and_come_before_keys() {
    let mut e = editor(
        r#"/*x*/
        on_event(0, fn(n, ev) match ev with
          | Key("q") => if n == 0 then (1, pass()) else (0, insert("Q"))
          | _ => (n, pass())
        end end);"#,
    );
    keys(&mut e, &["End", "q", "q", "q"]);
    // First q passes to the key binding (inserts q); the second is handled.
    assert_eq!(first_line(&e), "xqQq");
}
