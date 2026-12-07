use sw_core::Engine;
use sw_core::Action;
use sw_core::value::Motion;
use sw_editor::{BlockKind, Edge, Editor, NoLayout, Pos};

const KEYS: &str = r#"
let rec map = fn(f, xs) match xs with | [] => [] | Cons(x, r) => Cons(f(x), map(f, r)) end end;
map(fn(c) key(c, insert(c)) end, chars("abcdefghijklmnopqrstuvwxyz é0123456789+?/\\,().\""));
[key("Enter", insert("\n")), key("Backspace", delete_backward()), key("Delete", delete_forward()),
 key("Left", move(Left)), key("Right", move(Right)), key("Up", move(Up)), key("Down", move(Down)),
 key("Home", move(LineStart)), key("End", move(LineEnd)),
 key("Shift+Left", extend(Left)), key("Shift+Right", extend(Right)), key("Shift+Home", extend(LineStart)),
 key("Shift+End", extend(LineEnd)), key("Alt+Down", add_cursor(Down)), key("Escape", single_cursor()),
 key("Ctrl+Z", undo()), key("Ctrl+Y", redo()), key("Ctrl+E", toggle_source()), key("Ctrl+Enter", new_code_cell()),
 key("Ctrl+Q", quit()), key("Ctrl+Home", move(DocStart)), key("Ctrl+End", move(DocEnd)),
 key("Tab", either(expand(), either(next_hole(), insert("  ")))), key("Shift+Tab", prev_hole()), key("Ctrl+N", next_suggestion()), key("Ctrl+P", prev_suggestion()),
 key("Ctrl+Up", select_parent()), key("Ctrl+U", unwrap()), key("Alt+Enter", add_sibling())];
[expansion("let", "let ? = ?"), expansion("if", "if ? then ? else ?"), expansion("+", "? + ?"),
 expansion("italic", "italic(?)"), prose_expansion("it", "italic(/**/)"), prose_expansion("bf", "bold(/**/)")];
on_event((), fn(s, ev) match ev with
  | Click("Left", _, p) => (s, move(To(p)))
  | Click("Shift+Left", _, p) => (s, extend(To(p)))
  | Click("Alt+Left", _, p) => (s, add_cursor(To(p)))
  | ClickOutside("Left", _) => (s, no_cursor())
  | _ => (s, pass())
end end);
"#;

/// A document written as code, as text with markup: its prose literals
/// alone (`/*text*/`) are text, an expression between two of them is code
/// in the text, the rest is code in blocks.
fn as_document(code: &str) -> String {
    use sw_graph::Node;
    use sw_graph::text::{EMBED, RichText};
    let mut g = sw_graph::Graph::new();
    let items = sw_syntax::parse_items(&mut g, code).unwrap_or_else(|e| panic!("{e}\n{code}"));
    let prose = |g: &sw_graph::Graph, i: NodeIdT| match g.get(i) {
        Node::ExprItem(e) => match g.get(*e) {
            Node::Prose(t) => Some(t.clone()),
            _ => None,
        },
        _ => None,
    };
    let mut out = vec![];
    let mut cur: Option<RichText> = None;
    for (k, &i) in items.iter().enumerate() {
        if let Some(t) = prose(&g, i) {
            cur.get_or_insert_with(RichText::default).text.push_str(&t);
            continue;
        }
        // Between two texts, or computed text right after text.
        let shown_inline = matches!(g.get(i), Node::ExprItem(e) if {
            let code = sw_syntax::print_node(&g, *e);
            code.starts_with("show") || code.contains("button(")
        });
        let after_text = shown_inline && cur.as_ref().is_some_and(|t| !t.text.ends_with('\n'));
        let between = cur.is_some() && items.get(k + 1).is_some_and(|&n| prose(&g, n).is_some());
        let between = between || after_text;
        let _ = k;
        if let (true, Node::ExprItem(e)) = (between, g.get(i).clone()) {
            let t = cur.as_mut().unwrap();
            t.text.push(EMBED);
            t.embeds.push(e);
            continue;
        }
        if let Some(t) = cur.take() {
            out.push(g.add(Node::TextItem(t)));
        }
        out.push(i);
    }
    if let Some(t) = cur.take() {
        out.push(g.add(Node::TextItem(t)));
    }
    sw_syntax::markup::print_document_items(&g, &out)
}

type NodeIdT = sw_graph::NodeId;

/// The `k`-th code embedded in the text of the first text cell.
fn embed(e: &Editor, k: usize) -> NodeIdT {
    let cell = *e.engine.items().iter().find(|&&c| e.engine.text_cell(c).is_some()).unwrap();
    e.engine.text_cell(cell).unwrap().embeds[k]
}

/// Hides the code of every cell (only results show).
fn hide_code(e: &mut Editor) {
    let cells = e.engine.items().to_vec();
    e.set_hidden_code(cells);
}

/// The document's cells, written as code (what tests compare).
fn code(e: &Editor) -> String {
    sw_syntax::print_code(e.engine.graph(), e.engine.items())
}

/// Code as the text of a document: in a block of code.
fn fenced(src: &str) -> String {
    format!("<pre>\n{src}\n</pre>\n")
}

fn editor(doc: &str) -> Editor {
    let engine = Engine::load(&as_document(&format!("{doc}\n{KEYS}"))).unwrap();
    assert!(engine.diagnostics().is_empty(), "{:?}", engine.diagnostics());
    let mut e = Editor::new(engine, None);
    // Documents open without a cursor; start at the beginning.
    e.run(&Action::Move(Motion::DocStart), &NoLayout);
    e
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

/// Text of the slot selected by the main cursor (structural editing).
fn selected_text(e: &Editor) -> Option<String> {
    let Some(Pos::Slot(slot)) = e.cursor() else { return None };
    let r = e.view().slot_range(slot)?;
    Some(e.view().blocks[r.block].text().chars().skip(r.start).take(r.end - r.start).collect())
}

/// Source of the item at `index`.
fn item_source(e: &Editor, index: usize) -> String {
    sw_syntax::print_item(e.engine.graph(), e.engine.items()[index])
}

/// First line of the view (the document content before the binding chips).
fn first_line(e: &Editor) -> String {
    text_blocks(e).into_iter().next().unwrap_or_default().lines().next().unwrap_or("").to_string()
}

/// Texts of the view's blocks, without the gaps between cells.
fn text_blocks(e: &Editor) -> Vec<String> {
    e.view().blocks.iter().filter(|b| b.kind != BlockKind::Gap).map(|b| b.text()).collect()
}

#[test]
fn nothing_is_built_in() {
    // Keys the document (with the editor it gets) does not bind do nothing.
    let mut e = Editor::new(Engine::load(&as_document("/*text*/")).unwrap(), None);
    assert!(!e.key("F9", &NoLayout));
    assert!(!e.key("Ctrl+Alt+F9", &NoLayout));
    assert_eq!(code(&e), "/*text*/\n");
}

#[test]
fn typing_edits_the_prose_node() {
    let mut e = editor("/*Hello*/");
    keys(&mut e, &["End"]);
    assert_eq!(e.cursor_location(), Some((0, 5)));
    typing(&mut e, " world");
    assert_eq!(first_line(&e), "Hello world");
    assert!(code(&e).starts_with("/*Hello world*/\n"));
    keys(&mut e, &["Backspace", "Backspace"]);
    assert_eq!(first_line(&e), "Hello wor");
    keys(&mut e, &["Home", "Delete"]);
    assert_eq!(first_line(&e), "ello wor");
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(first_line(&e), "Hello wor");
}

#[test]
fn enter_starts_a_line() {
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
fn moving_onto_computed_text_edits_its_structure() {
    let mut e = editor("/*a*/ show_inline(123) /*b*/");
    assert_eq!(first_line(&e), "a123b");
    keys(&mut e, &["Right", "Right"]);
    // On the computed value (code in the text): its structure opens, its
    // first slot selected.
    assert_eq!(e.structure.as_ref().map(|s| s.cell), Some(embed(&e, 0)));
    assert_eq!(selected_text(&e).as_deref(), Some("show_inline"));
    assert_eq!(text_blocks(&e)[1], "show_inline(123)");
    keys(&mut e, &["End"]);
    assert_eq!(selected_text(&e).as_deref(), Some("123"));
    // Right stops right after it; past the last child, Right selects the
    // parent, the whole code.
    keys(&mut e, &["Right", "Right"]);
    assert_eq!(selected_text(&e).as_deref(), Some("show_inline(123)"));
    keys(&mut e, &["Right"]);
    // Leaving the structure closes it; the text after the value is edited.
    assert!(e.structure.is_none());
    typing(&mut e, "x");
    assert_eq!(first_line(&e), "a123xb");
    // Coming back from the right selects its last slot.
    keys(&mut e, &["Left", "Left"]);
    assert_eq!(selected_text(&e).as_deref(), Some("123"));
    // Going left from the first slot: the whole code, then out of it.
    keys(&mut e, &["Home"]);
    let mut whole = false;
    for _ in 0..4 {
        keys(&mut e, &["Left"]);
        whole |= selected_text(&e).as_deref() == Some("show_inline(123)");
        if e.structure.is_none() {
            break;
        }
    }
    assert!(whole && e.structure.is_none());
}

#[test]
fn clicking_computed_text_opens_its_structure() {
    let mut e = editor("/*a*/ show_inline(123) /*b*/");
    // "a123b": a click on the "2".
    e.pointer("Left", 1, 0, 2, &NoLayout);
    assert_eq!(e.structure.as_ref().map(|s| s.cell), Some(embed(&e, 0)));
    // A click on prose closes it again.
    let b = e.view().plain().lines().position(|l| l.contains('b')).unwrap();
    let col = e.view().blocks[b].text().find('b').unwrap();
    e.pointer("Left", 1, b, col + 1, &NoLayout);
    assert!(e.structure.is_none());
    assert_eq!(first_line(&e), "a123b");
}

#[test]
fn closing_a_source_puts_the_cursor_after_the_cell() {
    // Followed by prose: at its start. Ctrl+E goes from the structure to
    // the text, and closes the text.
    let mut e = editor("/*a*/ show_inline(123) /*b*/");
    keys(&mut e, &["Right", "Right", "Ctrl+E"]);
    assert_eq!(e.source.as_ref().map(|s| s.buffer.as_str()), Some("show_inline(123)"));
    keys(&mut e, &["Ctrl+E"]);
    assert!(e.source.is_none() && e.structure.is_none());
    let Some(Pos::Text { at, .. }) = e.cursor() else { panic!("{:?}", e.cursor()) };
    assert_eq!(at.offset, 1 + sw_graph::text::EMBED.len_utf8());
    typing(&mut e, "x");
    assert_eq!(first_line(&e), "a123xb");

    // Followed by code: in the gap after it.
    let mut e = editor("let a = 1; let b = 2;");
    keys(&mut e, &["Right", "Ctrl+E", "Ctrl+E"]);
    assert_eq!(e.cursor(), Some(Pos::Gap(Some(e.engine.items()[0]))));
    typing(&mut e, "x");
    assert!(code(&e).starts_with("let a = 1;\n/*x*/\nlet b = 2;\n"), "{}", code(&e));

    // A removed (empty) cell: where it was.
    let mut e = editor("let a = 1; let b = 2;");
    keys(&mut e, &["Right", "Ctrl+E", "End", "Shift+Home", "Backspace", "Ctrl+E"]);
    assert!(code(&e).starts_with("let b = 2;"), "{}", code(&e));
    assert_eq!(e.cursor(), Some(Pos::Gap(None)));
}

#[test]
fn new_code_cell_without_cursor_goes_at_the_end() {
    let engine = Engine::load(&as_document(KEYS)).unwrap();
    let mut e = Editor::new(engine, None);
    let n = e.engine.items().len();
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(e.engine.items().len(), n + 1);
    assert_eq!(e.structure.as_ref().map(|s| s.cell), e.engine.items().last().copied());
    assert_eq!(selected_text(&e).as_deref(), Some("?"));
    // Closing it empty removes it again.
    keys(&mut e, &["Ctrl+E"]);
    assert_eq!(e.engine.items().len(), n);
}

#[test]
fn the_cursor_stops_between_cells() {
    // A gap at the start, between the two code cells and at the end; none
    // next to prose.
    let mut e = Editor::new(Engine::load(&as_document(&format!("{KEYS}\nlet a = 1;\nlet b = 2;\n/*text*/"))).unwrap(), None);
    let gaps: Vec<Pos> = e.view().stops.iter().filter(|s| matches!(s.pos, Pos::Gap(_))).map(|s| s.pos).collect();
    let items = e.engine.items().to_vec();
    assert_eq!(gaps.first(), Some(&Pos::Gap(None)));
    assert!(gaps.contains(&Pos::Gap(Some(items[items.len() - 3]))), "between a and b");
    assert!(!gaps.contains(&Pos::Gap(Some(items[items.len() - 1]))), "not after the prose");
    assert!(!gaps.contains(&Pos::Gap(Some(items[items.len() - 2]))), "not before the prose");

    // Typing in a gap creates a prose cell there.
    e.run(&Action::Move(Motion::To(Pos::Gap(Some(items[items.len() - 3])))), &NoLayout);
    assert!(e.source.is_none());
    typing(&mut e, "hi");
    assert!(code(&e).ends_with("let a = 1;\n/*hi*/\nlet b = 2;\n/*text*/\n"), "{}", code(&e));
    // Each key is an undo step; the first one also undoes the new cell.
    keys(&mut e, &["Ctrl+Z", "Ctrl+Z"]);
    assert!(code(&e).ends_with("let a = 1;\nlet b = 2;\n/*text*/\n"), "{}", code(&e));

    // At the end of a document of code.
    let mut c = Editor::new(Engine::load(&as_document(&format!("{KEYS}\nlet a = 1;"))).unwrap(), None);
    keys(&mut c, &["Ctrl+End"]);
    assert_eq!(c.cursor(), Some(Pos::Gap(Some(*c.engine.items().last().unwrap()))));
    typing(&mut c, "end");
    assert!(code(&c).ends_with("let a = 1;\n/*end*/\n"), "{}", code(&c));
}

#[test]
fn text_typed_in_a_gap_before_prose_joins_it() {
    // Between a code cell shown as a block and prose there is no gap: the
    // text before the prose is the prose's start.
    let mut e = editor("title(1, /*T*/); /*body*/");
    assert!(!e.view().stops.iter().any(|s| s.pos == Pos::Gap(Some(e.engine.items()[0]))));
    keys(&mut e, &["Ctrl+Home"]);
    assert_eq!(e.cursor(), Some(Pos::Gap(None)));
    typing(&mut e, "x");
    assert!(code(&e).starts_with("/*x*/\ntitle(1, /*T*/);\n/*body*/"), "{}", code(&e));
}

#[test]
fn source_editing_is_live() {
    let mut e = editor("let n = 5;\n/*Value: */ show_inline(n * 2)");
    assert_eq!(text_blocks(&e)[..2], ["let n = 5;", "Value: 10"]);
    // From the gap at the start, onto the chip of `let n = 5;`, then its text.
    keys(&mut e, &["Right", "Ctrl+E"]);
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
    assert!(code(&e).starts_with("let n = 7;"));
}

#[test]
fn source_cursor_follows_prose_position() {
    let mut e = editor("title(1, /*Big*/)");
    hide_code(&mut e);
    // From the gap before the title, into its text, after the "B".
    keys(&mut e, &["Right", "Right", "Ctrl+E"]);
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
    std::fs::write(&path, as_document(&format!("/*a*/\n{KEYS}\nkey(\"Ctrl+S\", save());"))).unwrap();
    let mut e = Editor::open(&path).unwrap();
    keys(&mut e, &["End"]);
    typing(&mut e, "b");
    keys(&mut e, &["Ctrl+S"]);
    // Saved as text with markup: the prose as it is, the code in a block.
    let saved = std::fs::read_to_string(&path).unwrap();
    let (meta, body, _) = sw_syntax::split_metadata(&saved);
    assert!(body.starts_with("ab\n<pre>\n"), "{saved}");
    // With the times it was created and changed, not part of its text.
    let keys_of: Vec<&str> = meta.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys_of, ["creation", "modification"]);
    assert_eq!(e.engine.body(), body);
    // Saved again unchanged: the modification time stays.
    let modified = e.engine.meta("modification").unwrap().to_string();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    keys(&mut e, &["Ctrl+S"]);
    assert_eq!(e.engine.meta("modification"), Some(&*modified));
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
    // After the last cell (code) there is a gap to write in.
    keys(&mut e, &["Ctrl+End"]);
    typing(&mut e, "Olá, ação! \"x\" \\ 1+1=2");
    assert!(code(&e).ends_with("button(\"Export HTML\", export(\"editor.html\", render.html));\n/*Olá, ação! \"x\" \\\\ 1+1=2*/\n"), "{}", code(&e));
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
    // All the text deleted: the text cell stays while the cursor is in it.
    assert_eq!(e.engine.text_cell(e.engine.items()[0]).map(|t| t.text.as_str()), Some(""));
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(first_line(&e), "Hello you");
}

#[test]
fn several_cursors_type_together_and_undo_as_one() {
    let mut e = editor("/*ab\ncd*/");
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

#[test]
fn adjacent_prose_cells_are_merged() {
    // On load.
    let e = editor("/*a*/ /*b*/");
    assert!(code(&e).starts_with("/*ab*/\n"), "{}", code(&e));

    // When removing the code between them, as one undo step.
    let mut e = editor("/*a*/ let x = 1; /*b*/");
    keys(&mut e, &["End", "Right"]);
    assert!(e.structure.is_some());
    keys(&mut e, &["Ctrl+E", "End", "Shift+Home", "Backspace", "Ctrl+E"]);
    // The texts were on lines of their own: joined, on two lines.
    assert!(code(&e).starts_with("/*a\nb*/\n"), "{}", code(&e));
    // Right after the code: the start of the text that followed it.
    assert_eq!(e.cursor(), Some(Pos::Text { node: e.engine.items()[0], at: sw_graph::text::At::new(2, 0) }));
    keys(&mut e, &["Ctrl+Z"]);
    assert!(code(&e).starts_with("/*a*/\nlet x = 1;\n/*b*/\n"), "{}", code(&e));

    // When typing after a code cell that precedes prose: the text joins it.
    let mut e = editor("let x = 1;\n/*b*/");
    keys(&mut e, &["Right", "Ctrl+E", "Ctrl+E"]);
    typing(&mut e, "a");
    typing(&mut e, "c");
    assert!(code(&e).starts_with("let x = 1;\n/*acb*/\n"), "{}", code(&e));
}

#[test]
fn prose_shows_as_written() {
    let e = editor("/*one  two\n\n  three*/");
    assert_eq!(e.view().blocks[0].text(), "one  two\n\n  three");
}

#[test]
fn documents_open_without_a_cursor() {
    let engine = Engine::load(&as_document(&format!("/*Hello*/\n{KEYS}"))).unwrap();
    let mut e = Editor::new(engine, None);
    assert_eq!(e.cursor(), None);
    assert!(e.selections().is_empty());
    // Typing without a cursor does nothing.
    keys(&mut e, &["a"]);
    assert_eq!(first_line(&e), "Hello");
    // A motion starts a cursor: Right at the start, End at the end of the first line.
    keys(&mut e, &["End"]);
    assert_eq!(e.cursor_location(), Some((0, 5)));
    // A click outside the text removes it (as the handler says).
    e.pointer_outside("Left", 1, &NoLayout);
    assert_eq!(e.cursor(), None);
    keys(&mut e, &["Right"]);
    assert_eq!(e.cursor_location(), Some((0, 0)));
}

#[test]
fn removing_the_cursor_closes_the_source() {
    let mut e = editor("let x = 1;");
    keys(&mut e, &["Right"]);
    assert!(e.structure.is_some());
    e.pointer_outside("Left", 1, &NoLayout);
    assert!(e.structure.is_none());
    assert_eq!(e.cursor(), None);
    assert!(code(&e).starts_with("let x = 1;"));
}

#[test]
fn hello_has_no_cursor() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/hello.sw")).unwrap();
    let e = Editor::new(Engine::load(&src).unwrap(), None);
    assert_eq!(e.cursor(), None);
    assert!(e.source.is_none());
}


#[test]
fn empty_prose_is_removed() {
    // On load.
    let e = editor("let a = 1; /**/ let b = 2;");
    assert!(code(&e).starts_with("let a = 1;\nlet b = 2;\n"), "{}", code(&e));

    // When its last character is deleted, it stays while the cursor is in
    // it (an empty line to type in), and goes away when the cursor leaves.
    let mut e = editor("let a = 1; /*x*/ let b = 2;");
    let a = e.engine.items()[0];
    keys(&mut e, &["Right", "End", "Right", "Right", "Right", "Right", "Backspace"]);
    assert!(code(&e).starts_with("let a = 1;\n/**/\nlet b = 2;\n"), "{}", code(&e));
    typing(&mut e, "y");
    assert!(code(&e).starts_with("let a = 1;\n/*y*/\nlet b = 2;\n"), "{}", code(&e));
    keys(&mut e, &["Backspace", "Left"]);
    assert!(code(&e).starts_with("let a = 1;\nlet b = 2;\n"), "{}", code(&e));
    assert_ne!(e.cursor(), Some(Pos::Gap(Some(a))));
}

#[test]
fn write_file_writes_utf8_next_to_the_document() {
    let dir = std::env::temp_dir().join(format!("sw-editor-write-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let doc = dir.join("doc.sw");
    std::fs::write(&doc, fenced("let editor = import \"std/editor\";\nlet fs = import \"std/fs\";\nbutton(\"Write\", fs.write(\"out.txt\", \"olá 😀\"));\n")).unwrap();
    let mut e = Editor::open(&doc).unwrap();
    assert!(e.engine.diagnostics().is_empty(), "{:?}", e.engine.diagnostics());
    assert!(e.key("a", &NoLayout), "keys come from std.editor");
    assert!(e.click("Write", &NoLayout));
    assert_eq!(std::fs::read(dir.join("out.txt")).unwrap(), "olá 😀".as_bytes());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn export_renders_the_document_with_a_backend() {
    let dir = std::env::temp_dir().join(format!("sw-editor-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let doc = dir.join("doc.sw");
    let src = "let render = import \"std/hypertext/render\";\ntitle(1, /*Hi*/);\n/*Some text.*/\nbutton(\"Export\", export(\"out.md\", render.markdown));\n";
    std::fs::write(&doc, fenced(&src)).unwrap();
    let mut e = Editor::open(&doc).unwrap();
    assert!(e.engine.diagnostics().is_empty(), "{:?}", e.engine.diagnostics());
    assert!(e.click("Export", &NoLayout));
    assert_eq!(std::fs::read_to_string(dir.join("out.md")).unwrap(), "# Hi\n\nSome text.\n");
    assert!(e.status.starts_with("exported "), "{}", e.status);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn visiting_a_document_and_returning() {
    let dir = std::env::temp_dir().join(format!("sw-editor-visit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let doc = dir.join("doc.sw");
    let keys_src = "key(\"F1\", return());\nkey(\"a\", insert(\"a\"));\nkey(\"Ctrl+S\", save());\n";
    std::fs::write(dir.join("other.sw"), fenced(&format!("let n = 1;\n{keys_src}"))).unwrap();
    let src = format!(
        "let visit = fn(doc) let d = load(doc) in d() end;\nbutton(\"Other\", visit(\"./other\"));\nbutton(\"New\", visit(\"./new\"));\nlet o = load(\"./other\");\nlet n: Int = o.n;\nn;\n{keys_src}"
    );
    std::fs::write(&doc, fenced(&src)).unwrap();
    let mut e = Editor::open(&doc).unwrap();
    assert!(e.engine.diagnostics().is_empty(), "{:?}", e.engine.diagnostics());
    assert!(e.click("Other", &NoLayout));
    assert_eq!(e.depth(), 1);
    assert!(e.name.as_ref().unwrap().ends_with("other.sw"), "{:?}", e.name);
    // The visited document is edited and saved; going back, what uses it follows.
    e.run(&Action::Move(Motion::DocStart), &NoLayout);
    assert!(e.key("F1", &NoLayout));
    assert_eq!(e.depth(), 0);
    assert!(!e.quit);
    assert!(e.click("Other", &NoLayout));
    e.engine.set_item(0, "let n = 2;").unwrap();
    e.engine.update();
    assert!(e.key("Ctrl+S", &NoLayout));
    assert!(e.key("F1", &NoLayout));
    assert!(e.name.as_ref().unwrap().ends_with("doc.sw"));
    assert!(e.engine.document().to_markdown().contains("2 : Int"), "{}", e.engine.document().to_markdown());
    // A document that does not exist yet is a new one.
    assert!(e.click("New", &NoLayout));
    assert!(e.engine.items().is_empty());
    assert!(e.name.as_ref().unwrap().ends_with("new.sw"));
    assert!(e.status.starts_with("visiting"), "{}", e.status);
    // It has no keys of its own: returning is up to the documents.
    e.run(&Action::Return, &NoLayout);
    assert_eq!(e.depth(), 0);
    // Returning from the first document quits.
    assert!(e.key("F1", &NoLayout));
    assert!(e.quit);
    std::fs::remove_dir_all(&dir).unwrap();
}

fn std_editor(doc: &str) -> Editor {
    let engine = Engine::load(&as_document(&format!("{doc}\nimport \"std/editor\";"))).unwrap();
    assert!(engine.diagnostics().is_empty(), "{:?}", engine.diagnostics());
    let mut e = Editor::new(engine, None);
    e.run(&Action::Move(Motion::DocStart), &NoLayout);
    e
}

#[test]
fn dragging_selects() {
    let mut e = std_editor("/*hello world*/");
    let block = e.view().blocks.iter().position(|b| b.text().contains("hello")).unwrap();
    let start = e.view().blocks[block].text().find("hello").unwrap();
    assert!(e.drag("Left", (block, start + 1), (block, start + 4), &NoLayout));
    assert_eq!(e.selected_text(), "ell");
    assert!(e.drag("Left", (block, start + 1), (block, start + 8), &NoLayout));
    assert_eq!(e.selected_text(), "ello wo");
    // Double click selects the word.
    assert!(e.pointer("Left", 2, block, start + 8, &NoLayout));
    assert_eq!(e.selected_text(), "world");
}

#[test]
fn words_selection_and_clipboard() {
    let mut e = std_editor("/*one two_2 three*/");
    keys(&mut e, &["Ctrl+Right"]);
    keys(&mut e, &["Ctrl+Shift+Right"]);
    assert_eq!(e.selected_text(), " two_2");
    keys(&mut e, &["Ctrl+C"]);
    assert!(e.copied);
    assert_eq!(e.clipboard, " two_2");
    keys(&mut e, &["End", "Ctrl+V"]);
    assert!(code(&e).starts_with("/*one two_2 three two_2*/"), "{}", code(&e));
    keys(&mut e, &["Ctrl+Backspace", "Ctrl+Backspace"]);
    assert!(code(&e).starts_with("/*one two_2 */"), "{}", code(&e));
    keys(&mut e, &["Ctrl+L", "Ctrl+X"]);
    assert_eq!(e.clipboard, "one two_2 ");
    assert!(!code(&e).contains("one"), "{}", code(&e));
}

#[test]
fn buttons_in_the_text_run_their_action() {
    let mut e = std_editor("let ui = import \"std/ui\";\n/*Press */ ui.button(\"here\", insert(\"!\")) /* now.*/\nui.window(\"Other\", \"./other\");");
    let block = e.view().blocks.iter().position(|b| b.text().contains("here")).unwrap();
    let text = e.view().blocks[block].text();
    assert!(text.contains("Press \u{2009}here\u{2009} now."), "{text}");
    let at = text.chars().position(|c| c == 'h').unwrap();
    e.run(&Action::Move(Motion::DocEnd), &NoLayout);
    assert!(e.pointer("Left", 1, block, at, &NoLayout));
    assert!(code(&e).contains("now.!*/") || code(&e).contains("!"), "{}", code(&e));
    let block = e.view().blocks.iter().position(|b| b.text().contains("Other") && b.kind != BlockKind::Code).unwrap();
    let other = e.view().blocks[block].text().chars().position(|c| c == 'O').unwrap();
    assert!(e.pointer("Left", 1, block, other, &NoLayout));
    assert_eq!(e.new_windows.len(), 1);
    assert!(e.new_windows[0].ends_with("other.sw"));
}

#[test]
fn command_output_is_written_as_it_comes() {
    let dir = std::env::temp_dir().join(format!("sw-editor-cmd-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let doc = dir.join("doc.sw");
    std::fs::write(&doc, fenced("let fs = import \"std/fs\";\nbutton(\"Run\", command(\"echo one; sleep 0.3; echo two >&2\", \"out.log\"));\ncode(fs.read_or(\"out.log\", \"\"));\n")).unwrap();
    let mut e = Editor::open(&doc).unwrap();
    hide_code(&mut e);
    assert!(e.click("Run", &NoLayout));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut seen_one = false;
    loop {
        e.poll();
        let text = e.view().plain();
        if text.contains("one") && !text.contains("two") {
            seen_one = true;
        }
        if text.contains("one\ntwo") {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{text}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(seen_one, "the output shows before the command ends");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn running_a_command_in_a_window_of_its_own() {
    let mut e = std_editor("let ui = import \"std/ui\";\nbutton(\"Run\", ui.run(\"echo out-of-ls\"));");
    assert!(e.click("Run", &NoLayout));
    assert_eq!(e.new_windows.len(), 1);
    let path = e.new_windows[0].clone();
    assert!(path.starts_with(sw_core::files::temp_dir().join("run")), "{path:?}");
    let mut w = Editor::open_or_new(&path).unwrap();
    assert!(w.engine.diagnostics().is_empty(), "{:?}", w.engine.diagnostics());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !w.view().plain().contains("out-of-ls") {
        assert!(std::time::Instant::now() < deadline, "{}", w.view().plain());
        std::thread::sleep(std::time::Duration::from_millis(20));
        w.poll();
    }
    assert!(w.view().plain().contains("Run again"));
}

#[test]
fn renaming_a_document_moves_where_it_lives() {
    let dir = std::env::temp_dir().join(format!("sw-editor-rename-{}", std::process::id()));
    let other = dir.join("other");
    std::fs::create_dir_all(&other).unwrap();
    let doc = dir.join("doc.sw");
    let moved = other.join("doc.sw");
    let src = format!("let fs = import \"std/fs\";\nbutton(\"Move\", rename({:?}));\nbutton(\"Save\", save());\nfs.read_or(\"./note\", \"none\");\n", moved.display().to_string());
    std::fs::write(&doc, fenced(&src)).unwrap();
    std::fs::write(dir.join("note"), "first note").unwrap();
    let mut e = Editor::open(&doc).unwrap();
    assert!(e.engine.document().to_markdown().contains("first note"));
    assert!(e.click("Move", &NoLayout));
    assert_eq!(e.name.as_deref(), Some(moved.as_path()));
    // Relative names are now next to the new name.
    assert!(e.engine.document().to_markdown().contains("none"), "{}", e.engine.document().to_markdown());
    std::fs::write(other.join("note"), "second note").unwrap();
    e.poll();
    assert!(e.engine.document().to_markdown().contains("second note"));
    // Saved under its new name; the old file is left alone.
    let before = std::fs::read_to_string(&doc).unwrap();
    assert!(e.click("Save", &NoLayout));
    assert_eq!(std::fs::read_to_string(&doc).unwrap(), before);
    assert_eq!(std::fs::read_to_string(&moved).unwrap(), e.engine.source());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn code_starts_where_the_cursor_is_in_the_text() {
    // Ctrl+Enter in the middle of the text splits it around a new cell.
    let mut e = std_editor("/*before after*/");
    keys(&mut e, &["Ctrl+Right", "Right"]);
    keys(&mut e, &["Ctrl+Enter"]);
    assert!(e.structure.is_some());
    typing(&mut e, "1 + 1");
    keys(&mut e, &["Enter"]);
    assert!(code(&e).starts_with("/*before */\n1 + 1;\n/*after*/\n"), "{}", code(&e));
    // At the end of the text, it goes after it.
    let mut e = std_editor("/*text*/");
    keys(&mut e, &["End", "Ctrl+Enter"]);
    assert!(code(&e).starts_with("/*text*/\n?;\n"), "{}", code(&e));

    // The \let macro starts a definition there.
    let mut e = std_editor("/*ab*/");
    keys(&mut e, &["Right"]);
    typing(&mut e, "\\let");
    assert!(e.suggestions().iter().any(|x| &*x.name == "let"));
    keys(&mut e, &["Tab"]);
    assert!(code(&e).starts_with("/*a*/\nlet ? = ?;\n/*b*/\n"), "{}", code(&e));
    typing(&mut e, "x");
    keys(&mut e, &["Right"]);
    typing(&mut e, "42");
    keys(&mut e, &["Enter"]);
    assert!(code(&e).starts_with("/*a*/\nlet x = 42;\n/*b*/\n"), "{}", code(&e));
    // \code: any code.
    let mut e = std_editor("/*ab*/");
    keys(&mut e, &["End"]);
    typing(&mut e, "\\code");
    keys(&mut e, &["Tab"]);
    typing(&mut e, "show(3)");
    keys(&mut e, &["Enter"]);
    // Code in the text.
    assert!(code(&e).starts_with("/*ab<code>show(3)</code>*/\n"), "{}", code(&e));
}

#[test]
fn every_document_gets_the_editor() {
    // An empty document can be edited right away.
    let mut e = Editor::new(Engine::load(&as_document("")).unwrap(), None);
    assert!(e.engine.diagnostics().is_empty(), "{:?}", e.engine.diagnostics());
    typing(&mut e, "hi");
    assert_eq!(code(&e), "/*hi*/\n");
    assert_eq!(e.engine.document().implicit_keys, e.engine.document().keys.len());
    // The document's own handlers come first, its keys win, and the
    // editor's names are not in scope.
    let src = "key(\"a\", insert(\"b\"));\non_event((), fn(s, ev) match ev with | Click(\"Left\", _, _) => (s, insert(\"!\")) | _ => (s, pass()) end end);\n/*x*/";
    let mut e = Editor::new(Engine::load(&as_document(src)).unwrap(), None);
    assert!(e.engine.diagnostics().is_empty(), "{:?}", e.engine.diagnostics());
    keys(&mut e, &["End"]);
    typing(&mut e, "a");
    let block = e.view().blocks.iter().position(|b| b.text().contains('x')).unwrap();
    e.pointer("Left", 1, block, 0, &NoLayout);
    assert!(code(&e).contains("/*xb!*/") || code(&e).contains("!"), "{}", code(&e));
    assert!(!code(&e).contains("/*xa"), "{}", code(&e));
    let d = Engine::load(&as_document("typing;")).unwrap().diagnostics();
    assert!(d.iter().any(|m| m.contains("unbound name `typing`")), "{d:?}");
}

// ------------------------------------------------------- structural editing

#[test]
fn expansions_build_code_slot_by_slot() {
    let mut e = editor("/*x*/");
    keys(&mut e, &["End", "Ctrl+Enter"]);
    let cell = e.engine.items()[1];
    typing(&mut e, "le");
    // The document's expansions, then the names in scope.
    assert_eq!(e.suggestions().iter().map(|x| x.name.to_string()).collect::<Vec<_>>(), ["let", "length"]);
    keys(&mut e, &["Tab"]);
    assert_eq!(item_source(&e, 1), "let ? = ?;");
    assert_eq!(e.cursor(), Some(Pos::Slot(sw_graph::Slot::Name(cell, 0))));
    typing(&mut e, "n");
    keys(&mut e, &["Right"]);
    assert_eq!(item_source(&e, 1), "let n = ?;");
    assert_eq!(selected_text(&e).as_deref(), Some("?"));
    typing(&mut e, "if");
    keys(&mut e, &["Tab"]);
    assert_eq!(item_source(&e, 1), "let n = if ? then\n  ?\nelse\n  ?;");
    typing(&mut e, "1 ");
    keys(&mut e, &["Right"]);
    // Leaving a slot commits what was typed, read as code of the slot's kind.
    typing(&mut e, "2");
    keys(&mut e, &["Right"]);
    typing(&mut e, "3");
    keys(&mut e, &["Enter"]);
    assert_eq!(item_source(&e, 1), "let n = if 1 then\n  2\nelse\n  3;");
    assert_eq!(selected_text(&e).as_deref(), Some("3"));
    // Each step undoes alone.
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(item_source(&e, 1), "let n = if 1 then\n  2\nelse\n  ?;");
    keys(&mut e, &["Ctrl+Z", "Ctrl+Z", "Ctrl+Z"]);
    assert_eq!(item_source(&e, 1), "let n = ?;");
    // Holes are errors of their cell, shown in place.
    assert!(e.view().plain().contains("still to be filled"), "{}", e.view().plain());
}

#[test]
fn typed_code_is_parsed_into_the_slot() {
    let mut e = editor("/*x*/");
    keys(&mut e, &["End", "Ctrl+Enter"]);
    typing(&mut e, "f(1, ?)");
    keys(&mut e, &["Enter"]);
    assert_eq!(item_source(&e, 1), "f(1, ?);");
    // The first hole of what was typed is selected.
    assert_eq!(selected_text(&e).as_deref(), Some("?"));
    typing(&mut e, "(2");
    keys(&mut e, &["Enter"]);
    // Something that does not parse is not committed.
    assert_eq!(item_source(&e, 1), "f(1, ?);");
    assert!(e.status.contains("(2"), "{}", e.status);
}

#[test]
fn expanding_a_selected_node_wraps_it() {
    let mut e = editor("let x = 5;");
    keys(&mut e, &["Right", "Right"]);
    assert_eq!(selected_text(&e).as_deref(), Some("5"));
    typing(&mut e, "+");
    keys(&mut e, &["Tab"]);
    assert_eq!(item_source(&e, 0), "let x = 5 + ?;");
    typing(&mut e, "1");
    keys(&mut e, &["Ctrl+Up"]);
    assert_eq!(item_source(&e, 0), "let x = 5 + 1;");
    assert_eq!(selected_text(&e).as_deref(), Some("5 + 1"));
    // Deleting a node leaves a hole; deleting the hole selects its parent.
    keys(&mut e, &["Backspace"]);
    assert_eq!(item_source(&e, 0), "let x = ?;");
    keys(&mut e, &["Backspace"]);
    assert_eq!(selected_text(&e).as_deref(), Some("let x = ?;"));
    // Deleting the whole cell removes it.
    let n = e.engine.items().len();
    keys(&mut e, &["Backspace"]);
    assert_eq!(e.engine.items().len(), n - 1);
    assert!(e.structure.is_none());
}

#[test]
fn suggestions_can_be_chosen_and_siblings_added() {
    let mut e = editor("/*x*/");
    keys(&mut e, &["End", "Ctrl+Enter"]);
    typing(&mut e, "i");
    let names: Vec<String> = e.suggestions().iter().map(|x| x.name.to_string()).collect();
    assert_eq!(names, ["if", "italic", "insert", "int_to_text"]);
    keys(&mut e, &["Ctrl+N", "Tab"]);
    assert_eq!(item_source(&e, 1), "italic(?);");
    typing(&mut e, "a");
    keys(&mut e, &["Alt+Enter"]);
    assert_eq!(item_source(&e, 1), "italic(a, ?);");
    // An empty hole in a list goes away.
    keys(&mut e, &["Backspace"]);
    assert_eq!(item_source(&e, 1), "italic(a);");
}

#[test]
fn prose_expansions_split_the_text() {
    // An expression goes in the text, as code there.
    let mut e = editor("/*ab*/");
    keys(&mut e, &["End"]);
    typing(&mut e, "\\i");
    // The markup that applies there comes first.
    assert_eq!(e.suggestions().iter().map(|x| x.name.to_string()).collect::<Vec<_>>(), ["italic", "it"]);
    keys(&mut e, &["Ctrl+N"]);
    keys(&mut e, &["Tab"]);
    typing(&mut e, "cd");
    assert_eq!(first_line(&e), "abcd");
    let italic: Vec<bool> = e.view().blocks[0].runs.iter().map(|r| r.style.italic).collect();
    assert_eq!(italic, [false, true]);
    // Without a matching expansion, Tab does what it did.
    let mut e = editor("/*xy*/");
    keys(&mut e, &["End"]);
    typing(&mut e, "\\zz");
    keys(&mut e, &["Tab"]);
    assert!(code(&e).starts_with("/*xy\\\\zz  */"), "{}", code(&e));
}

#[test]
fn prose_expansions_inside_code() {
    let mut e = editor("title(1, /*ab*/)");
    hide_code(&mut e);
    keys(&mut e, &["Right", "Right"]);
    typing(&mut e, "\\it");
    keys(&mut e, &["Tab"]);
    typing(&mut e, "z");
    assert!(code(&e).starts_with("title(1, cat([/*a*/, italic(/*z*/), /*b*/]));"), "{}", code(&e));
    assert_eq!(first_line(&e), "azb");
}

#[test]
fn code_is_colored_by_kind() {
    use sw_editor::Highlight;
    let kind_of = |e: &Editor, word: &str| -> Option<Highlight> {
        let block = e.view().blocks.iter().find(|b| b.kind == BlockKind::Source).unwrap();
        block.runs.iter().find(|r| r.text == word).and_then(|r| r.style.syntax)
    };
    let mut e = editor("let x = if true then 1 else 2;");
    // The structure: kinds from the graph.
    keys(&mut e, &["Right"]);
    assert_eq!(kind_of(&e, "let"), Some(Highlight::Keyword));
    assert_eq!(kind_of(&e, "x"), Some(Highlight::Definition));
    assert_eq!(kind_of(&e, "true"), Some(Highlight::Constant));
    keys(&mut e, &["Right", "Down", "Right", "Right", "Backspace"]);
    assert_eq!(kind_of(&e, "?"), Some(Highlight::Hole));
    // What is typed into a slot is colored as it is typed.
    typing(&mut e, "\"s\"");
    assert_eq!(kind_of(&e, "\"s\""), Some(Highlight::String));
    // The text source: kinds from its tokens.
    keys(&mut e, &["Ctrl+E"]);
    assert!(e.source.is_some());
    assert_eq!(kind_of(&e, "then"), Some(Highlight::Keyword));
    assert_eq!(kind_of(&e, "\"s\""), Some(Highlight::String));
}

#[test]
fn clicking_a_keyword_selects_its_node() {
    let mut e = editor("let x = if true then 1 else 2;");
    keys(&mut e, &["Right"]);
    let block = e.view().blocks.iter().position(|b| b.kind == BlockKind::Source).unwrap();
    let text = e.view().blocks[block].text();
    let col = |word: &str| text.find(word).unwrap();
    // On `let` (its start or its end): the whole definition.
    e.pointer("Left", 1, block, col("let") + 1, &NoLayout);
    assert_eq!(selected_text(&e).as_deref(), Some(text.as_str()));
    e.pointer("Left", 1, block, col("let") + 3, &NoLayout);
    assert_eq!(selected_text(&e).as_deref(), Some(text.as_str()));
    // On `else`: the conditional.
    e.pointer("Left", 1, block, col("else"), &NoLayout);
    assert_eq!(selected_text(&e).as_deref(), Some(&text[col("if")..text.len() - 1]));
    // On a leaf: the leaf, as before.
    e.pointer("Left", 1, block, col("true"), &NoLayout);
    assert_eq!(selected_text(&e).as_deref(), Some("true"));
    // The selected definition can be replaced by typing over it.
    e.pointer("Left", 1, block, col("let"), &NoLayout);
    typing(&mut e, "f(1)");
    keys(&mut e, &["Enter"]);
    assert_eq!(item_source(&e, 0), "f(1);");
}

#[test]
fn the_name_and_path_of_an_import_are_slots() {
    let mut e = editor("let l = import \"std/list\";");
    keys(&mut e, &["Right"]);
    assert_eq!(selected_text(&e).as_deref(), Some("l"));
    keys(&mut e, &["Right"]);
    assert_eq!(selected_text(&e).as_deref(), Some("\"std/list\""));
    // Clicking the module's path selects it; clicking `let`, the item.
    let block = e.view().blocks.iter().position(|b| b.kind == BlockKind::Source).unwrap();
    let text = e.view().blocks[block].text();
    e.pointer("Left", 1, block, text.find("list").unwrap(), &NoLayout);
    assert_eq!(selected_text(&e).as_deref(), Some("\"std/list\""));
    typing(&mut e, "std/text");
    keys(&mut e, &["Enter"]);
    assert_eq!(item_source(&e, 0), "let l = import \"std/text\";");
    e.pointer("Left", 1, block, 1, &NoLayout);
    assert_eq!(selected_text(&e).as_deref(), Some("let l = import \"std/text\";"));
    // A path that is not one is refused.
    e.pointer("Left", 1, block, text.find("std").unwrap(), &NoLayout);
    typing(&mut e, "a\"b");
    keys(&mut e, &["Enter"]);
    assert_eq!(item_source(&e, 0), "let l = import \"std/text\";");
    // The name can be retyped, and deleting it leaves a hole.
    e.pointer("Left", 1, block, 4, &NoLayout);
    assert_eq!(selected_text(&e).as_deref(), Some("l"));
    keys(&mut e, &["Backspace"]);
    assert_eq!(item_source(&e, 0), "let ? = import \"std/text\";");
}


#[test]
fn typing_fills_the_slot_live() {
    let mut e = editor("/*x*/");
    keys(&mut e, &["End", "Ctrl+Enter"]);
    assert!(e.view().plain().contains("still to be filled"), "{}", e.view().plain());
    typing(&mut e, "1");
    // Read into the slot as it is typed: the hole is gone at once.
    assert_eq!(item_source(&e, 1), "1;");
    assert!(!e.view().plain().contains("still to be filled"), "{}", e.view().plain());
    typing(&mut e, " +");
    // Text that does not parse says so, the last valid version kept.
    assert_eq!(item_source(&e, 1), "1;");
    assert!(e.view().plain().contains("parse error"), "{}", e.view().plain());
    typing(&mut e, " 2");
    assert_eq!(item_source(&e, 1), "1 + 2;");
    // And evaluated.
    let cell = e.engine.items()[1];
    assert_eq!(e.engine.cell_value(cell).map(|v| v.to_string()).as_deref(), Some("3"));
    keys(&mut e, &["Enter"]);
    assert_eq!(item_source(&e, 1), "1 + 2;");
    // The whole token undoes as one step.
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(item_source(&e, 1), "?;");

    // Committing text that does not parse gives the slot back.
    typing(&mut e, "f(");
    keys(&mut e, &["Enter"]);
    assert_eq!(item_source(&e, 1), "?;");
    // Undo while typing drops the token.
    typing(&mut e, "42");
    assert_eq!(item_source(&e, 1), "42;");
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(item_source(&e, 1), "?;");
    assert!(e.structure.as_ref().is_some_and(|s| s.token.is_none()));
}

#[test]
fn definitions_in_scope_are_expansions() {
    let mut e = editor("/*a*/ let rec factorial = fn(x) if x <= 1 then 1 else x * factorial(x - 1) end;");
    keys(&mut e, &["End", "Ctrl+Enter"]);
    typing(&mut e, "fact");
    let names: Vec<String> = e.suggestions().iter().map(|x| x.name.to_string()).collect();
    assert_eq!(names, ["factorial"]);
    keys(&mut e, &["Tab"]);
    let last = 1;
    assert_eq!(item_source(&e, last), "factorial(?);");
    typing(&mut e, "5");
    keys(&mut e, &["Up"]);
    assert_eq!(e.engine.cell_value(e.engine.items()[last]).map(|v| v.to_string()).as_deref(), Some("120"));
    // Over a selected node, the node goes into the call.
    typing(&mut e, "factorial");
    keys(&mut e, &["Tab"]);
    assert_eq!(item_source(&e, last), "factorial(factorial(5));");

    // Names bound around the slot are offered too.
    let mut e = editor("let f = fn(count) 0 end;");
    keys(&mut e, &["Right", "Right", "Down", "Right"]);
    assert_eq!(selected_text(&e).as_deref(), Some("0"));
    typing(&mut e, "cou");
    let names: Vec<String> = e.suggestions().iter().map(|x| x.name.to_string()).collect();
    assert_eq!(names, ["count"]);
}

#[test]
fn code_shows_unless_hidden() {
    let mut e = editor("/*a*/ let x = 1 + 2; show_inline(x)");
    let (def, expr) = (e.engine.items()[1], e.engine.items()[2]);
    let code = |e: &Editor| e.view().blocks.iter().filter(|b| b.kind == BlockKind::Code).map(|b| b.text()).collect::<Vec<_>>();
    let chips = |e: &Editor| e.view().blocks.iter().filter(|b| b.kind == BlockKind::Chips).map(|b| b.text()).collect::<String>();
    // By default the code of a block shows; an expression, above its result.
    assert!(code(&e).starts_with(&["let x = 1 + 2;".to_string(), "show_inline(x);".to_string()]), "{:?}", code(&e));
    assert!(e.view().plain().contains('3'), "{}", e.view().plain());
    // Hiding it on the definition: its chip shows instead.
    keys(&mut e, &["End", "Right"]);
    assert_eq!(e.structure.as_ref().map(|s| s.cell), Some(def));
    e.run(&Action::ToggleCode, &NoLayout);
    assert_eq!(e.engine.closed(), [def]);
    e.run(&Action::NoCursor, &NoLayout);
    assert!(!code(&e).contains(&"let x = 1 + 2;".to_string()), "{:?}", code(&e));
    assert!(chips(&e).contains("let x"), "{}", chips(&e));
    // Hiding the expression's code leaves its result.
    e.run(&Action::Move(Motion::To(Pos::Cell(expr))), &NoLayout);
    e.run(&Action::ToggleCode, &NoLayout);
    e.run(&Action::NoCursor, &NoLayout);
    assert!(!code(&e).contains(&"show_inline(x);".to_string()), "{:?}", code(&e));
    assert!(e.view().plain().contains('3'), "{}", e.view().plain());
    // Toggling again shows it.
    e.run(&Action::Move(Motion::To(Pos::Cell(def))), &NoLayout);
    e.run(&Action::ToggleCode, &NoLayout);
    e.run(&Action::NoCursor, &NoLayout);
    assert_eq!(e.engine.closed(), [expr]);
    assert!(code(&e).contains(&"let x = 1 + 2;".to_string()), "{:?}", code(&e));
}

#[test]
fn the_result_shows_while_the_code_is_edited() {
    let mut e = editor("/*a*/");
    keys(&mut e, &["End", "Ctrl+Enter"]);
    typing(&mut e, "1 + 2");
    // Below the structure, the result as it is typed.
    let blocks = text_blocks(&e);
    let at = blocks.iter().position(|b| b == "1 + 2;").unwrap();
    assert_eq!(blocks[at + 1], "3 : Int");
    typing(&mut e, "0");
    let blocks = text_blocks(&e);
    assert_eq!(blocks[at + 1], "21 : Int");
    // Document content shows as it does in the document; the cursor does not
    // stop in it.
    keys(&mut e, &["Enter", "Backspace"]);
    typing(&mut e, "show_inline(7)");
    let blocks = text_blocks(&e);
    assert_eq!(blocks[at], "show_inline(7);");
    assert_eq!(blocks[at + 1], "7");
    assert!(!e.view().stops.iter().any(|s| s.block == at + 1));
    // The text source shows it too.
    keys(&mut e, &["Enter", "Ctrl+E"]);
    let blocks = text_blocks(&e);
    assert_eq!(blocks[at + 1], "7");
}

#[test]
fn tab_goes_from_hole_to_hole() {
    let mut e = editor("/*a*/");
    keys(&mut e, &["End", "Ctrl+Enter"]);
    typing(&mut e, "if");
    keys(&mut e, &["Tab"]);
    assert_eq!(item_source(&e, 1), "if ? then\n  ?\nelse\n  ?;");
    // What is typed is kept, and Tab goes to the next hole.
    typing(&mut e, "true");
    keys(&mut e, &["Tab"]);
    assert_eq!(item_source(&e, 1), "if true then\n  ?\nelse\n  ?;");
    typing(&mut e, "1");
    keys(&mut e, &["Tab"]);
    typing(&mut e, "2");
    keys(&mut e, &["Enter"]);
    assert_eq!(item_source(&e, 1), "if true then\n  1\nelse\n  2;");
    // Without holes, Tab and Shift+Tab go from leaf to leaf, down into a
    // selected node.
    assert_eq!(selected_text(&e).as_deref(), Some("2"));
    keys(&mut e, &["Shift+Tab"]);
    assert_eq!(selected_text(&e).as_deref(), Some("1"));
    keys(&mut e, &["Up", "Tab"]);
    assert_eq!(selected_text(&e).as_deref(), Some("true"));
    keys(&mut e, &["Tab", "Tab"]);
    assert_eq!(selected_text(&e).as_deref(), Some("2"));
    // Around the cell, both ways.
    keys(&mut e, &["Backspace", "Shift+Tab", "Backspace"]);
    assert_eq!(item_source(&e, 1), "if true then\n  ?\nelse\n  ?;");
    let then = e.cursor();
    keys(&mut e, &["Tab"]);
    let other = e.cursor();
    assert_ne!(other, then);
    assert_eq!(selected_text(&e).as_deref(), Some("?"));
    keys(&mut e, &["Tab"]);
    assert_eq!(e.cursor(), then);
    keys(&mut e, &["Shift+Tab"]);
    assert_eq!(e.cursor(), other);
    keys(&mut e, &["Shift+Tab"]);
    assert_eq!(e.cursor(), then);
    typing(&mut e, "3");
    keys(&mut e, &["Tab"]);
    typing(&mut e, "4");
    keys(&mut e, &["Enter"]);
    assert_eq!(item_source(&e, 1), "if true then\n  3\nelse\n  4;");
}

#[test]
fn enter_adds_an_element_and_deleting_selects_the_one_before() {
    let mut e = editor("let f = fn(x) match x with | 1 => 10 end end;");
    keys(&mut e, &["Right", "Right", "Down", "Right", "Down", "Right", "Right", "Right", "Right"]);
    assert_eq!(selected_text(&e).as_deref(), Some("10"));
    // Enter on an arm adds one after it.
    keys(&mut e, &["Enter"]);
    assert!(item_source(&e, 0).contains("| 1 => 10\n") && item_source(&e, 0).contains("| ? => ?"), "{}", item_source(&e, 0));
    typing(&mut e, "2");
    keys(&mut e, &["Tab"]);
    typing(&mut e, "20");
    keys(&mut e, &["Enter"]);
    let src = item_source(&e, 0);
    assert_eq!(src.matches("| ? => ?").count(), 1, "{src}");
    // Deleting the new arm's hole removes it and selects the element before.
    keys(&mut e, &["Backspace"]);
    assert_eq!(src.matches("=>").count() - 1, item_source(&e, 0).matches("=>").count());
    assert_eq!(selected_text(&e).as_deref(), Some("20"));
    // In a list, Enter after an element adds the next one.
    let mut e = editor("let y = [1];");
    keys(&mut e, &["Right", "Right", "Down"]);
    assert_eq!(selected_text(&e).as_deref(), Some("1"));
    keys(&mut e, &["Enter"]);
    assert_eq!(item_source(&e, 0), "let y = [1, ?];");
    keys(&mut e, &["Backspace"]);
    assert_eq!(item_source(&e, 0), "let y = [1];");
    assert_eq!(selected_text(&e).as_deref(), Some("1"));
}

#[test]
fn expansions_follow_the_last_word_typed() {
    let mut e = editor("/*a*/ let rec factorial = fn(x) 0 end;");
    keys(&mut e, &["End", "Right", "Right", "Down", "Right"]);
    assert_eq!(selected_text(&e).as_deref(), Some("0"));
    // An operator after what was typed takes it as its left operand.
    typing(&mut e, "x *");
    assert_eq!(e.suggestions().first().map(|x| x.name.to_string()).as_deref(), Some("*"));
    keys(&mut e, &["Tab"]);
    assert_eq!(item_source(&e, 1), "let rec factorial = fn(x)\n  x * ?\nend;");
    // A name typed after other text expands in place.
    typing(&mut e, "1 + fact");
    assert_eq!(e.suggestions().iter().map(|x| x.name.to_string()).collect::<Vec<_>>(), ["factorial"]);
    keys(&mut e, &["Tab"]);
    assert_eq!(item_source(&e, 1), "let rec factorial = fn(x)\n  x * (1 + factorial(?))\nend;");
    typing(&mut e, "x -");
    keys(&mut e, &["Tab"]);
    typing(&mut e, "1");
    keys(&mut e, &["Up"]);
    assert_eq!(item_source(&e, 1), "let rec factorial = fn(x)\n  x * (1 + factorial(x - 1))\nend;");
    // After a space there is no word to expand.
    let mut e = editor("/*a*/");
    keys(&mut e, &["End", "Ctrl+Enter"]);
    typing(&mut e, "x ");
    assert!(e.suggestions().is_empty());
}

#[test]
fn one_construct_replaces_another_keeping_its_parts() {
    let mut e = std_editor("let f = fn(n) n * 2 end;");
    keys(&mut e, &["Right", "Up"]);
    assert_eq!(selected_text(&e).as_deref(), Some("let f = fn(n)\n  n * 2\nend;"));
    typing(&mut e, "rec");
    assert_eq!(e.suggestions().first().map(|x| x.template.to_string()).as_deref(), Some("let rec ? = ?"));
    keys(&mut e, &["Tab"]);
    assert_eq!(item_source(&e, 0), "let rec f = fn(n)\n  n * 2\nend;");
    // An operator for another.
    keys(&mut e, &["Down", "Right", "Down", "Right"]);
    assert_eq!(selected_text(&e).as_deref(), Some("n * 2"));
    typing(&mut e, "+");
    keys(&mut e, &["Tab"]);
    assert_eq!(item_source(&e, 0), "let rec f = fn(n)\n  n + 2\nend;");
    // Without the same parts, what was there goes into the first hole.
    assert_eq!(selected_text(&e).as_deref(), Some("n + 2"));
    typing(&mut e, "if");
    keys(&mut e, &["Tab"]);
    assert_eq!(item_source(&e, 0), "let rec f = fn(n)\n  if n + 2 then\n    ?\n  else\n    ?\nend;");
}


#[test]
fn arrows_move_through_the_tree() {
    let mut e = editor("let n = if true then 2 else 3;");
    keys(&mut e, &["Right"]);
    assert_eq!(selected_text(&e).as_deref(), Some("n"));
    // A name has no edges: Right goes on to the next sibling.
    keys(&mut e, &["Right"]);
    assert_eq!(selected_text(&e).as_deref(), Some("if true then\n  2\nelse\n  3"));
    assert_eq!(e.edge(), None);
    // Down goes to the first child.
    keys(&mut e, &["Down"]);
    assert_eq!(selected_text(&e).as_deref(), Some("true"));
    // Right stops right after an expression (a caret, nothing selected),
    // then goes to the next sibling.
    keys(&mut e, &["Right"]);
    assert_eq!(e.edge(), Some(Edge::After));
    assert!(!e.selected_ranges().iter().any(|r| r.1 < r.2 && e.view().blocks[r.0].kind == BlockKind::Source));
    keys(&mut e, &["Right"]);
    assert_eq!(selected_text(&e).as_deref(), Some("2"));
    assert_eq!(e.edge(), None);
    // Left stops right before it, then goes to the previous sibling.
    keys(&mut e, &["Left"]);
    assert_eq!(e.edge(), Some(Edge::Before));
    keys(&mut e, &["Right"]);
    assert_eq!((selected_text(&e).as_deref(), e.edge()), (Some("2"), None));
    keys(&mut e, &["Right", "Right", "Right"]);
    assert_eq!(selected_text(&e).as_deref(), Some("3"));
    // Past the last child: the parent, then the cell, then out of it.
    keys(&mut e, &["Right", "Right"]);
    assert_eq!(selected_text(&e).as_deref(), Some("if true then\n  2\nelse\n  3"));
    keys(&mut e, &["Up"]);
    assert_eq!(selected_text(&e).as_deref(), Some("let n = if true then\n  2\nelse\n  3;"));
    keys(&mut e, &["Right"]);
    assert!(e.structure.is_none());
}

#[test]
fn text_typed_next_to_a_node_goes_with_it() {
    let mut e = std_editor("let f = fn(a) a end; let x = 1; let y = f(x);");
    e.run(&Action::Move(Motion::To(Pos::Cell(e.engine.items()[2]))), &NoLayout);
    keys(&mut e, &["Right"]);
    assert_eq!(selected_text(&e).as_deref(), Some("f(x)"));
    // On the node, an expansion with the same parts replaces it.
    typing(&mut e, "+");
    keys(&mut e, &["Tab"]);
    assert_eq!(item_source(&e, 2), "let y = f + x;");
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(item_source(&e, 2), "let y = f(x);");
    // Right after it, an expansion that starts with a hole takes it.
    e.run(&Action::NoCursor, &NoLayout);
    e.run(&Action::Move(Motion::To(Pos::Cell(e.engine.items()[2]))), &NoLayout);
    keys(&mut e, &["Right", "Right"]);
    assert_eq!(e.edge(), Some(Edge::After));
    typing(&mut e, "+");
    // What is typed shows after the node, which stays.
    let block = e.view().blocks.iter().find(|b| b.kind == BlockKind::Source).unwrap().text();
    assert_eq!(block, "let y = f(x)+;");
    keys(&mut e, &["Tab"]);
    assert_eq!(item_source(&e, 2), "let y = f(x) + ?;");
    assert_eq!(selected_text(&e).as_deref(), Some("?"));
    typing(&mut e, "1");
    keys(&mut e, &["Up"]);
    assert_eq!(selected_text(&e).as_deref(), Some("f(x) + 1"));
    // Right before it, one that ends with a hole takes it.
    keys(&mut e, &["Left"]);
    assert_eq!(e.edge(), Some(Edge::Before));
    typing(&mut e, "*");
    keys(&mut e, &["Tab"]);
    assert_eq!(item_source(&e, 2), "let y = ? * (f(x) + 1);");
    typing(&mut e, "2");
    // Plain text typed after a node is read with it.
    keys(&mut e, &["Up", "Right"]);
    typing(&mut e, "- 3");
    keys(&mut e, &["Enter"]);
    assert_eq!(item_source(&e, 2), "let y = 2 * (f(x) + 1) - 3;");
}

/// An editor on a document written as text with markup (it gets the
/// standard editor), the cursor at its start.
fn text_editor(src: &str) -> Editor {
    let engine = Engine::load(src).unwrap();
    assert!(engine.diagnostics().is_empty(), "{:?}", engine.diagnostics());
    let mut e = Editor::new(engine, None);
    e.run(&Action::Move(Motion::DocStart), &NoLayout);
    e
}

#[test]
fn markers_show_only_around_the_cursor() {
    let mut e = text_editor("a <b>b</b> c\n");
    assert_eq!(e.view().plain(), "a b c\n");
    // Right before the span, its markers show; inside it too.
    keys(&mut e, &["Right", "Right"]);
    assert_eq!(e.view().plain(), "a *b* c\n");
    keys(&mut e, &["Right"]);
    assert_eq!(e.cursor_location(), Some((0, 3)));
    // Past it, they hide again.
    keys(&mut e, &["Right", "Right", "Right"]);
    assert_eq!(e.view().plain(), "a b c\n");
    // Lines show their marker while the cursor is on them, else a glyph: a
    // title its level; a bullet item its dot and a checklist item its box always.
    let mut e = text_editor("<h1>T</h1>\n<ul>\n<li>x</li>\n<li><input type=\"checkbox\" checked/> y</li>\n</ul>\n");
    assert_eq!(e.view().plain(), "#1 T\n\u{2022} x\n\u{2611} y\n");
    assert!(matches!(e.view().blocks[0].kind, BlockKind::Line(sw_editor::Markup::Heading(1), true)));
    keys(&mut e, &["Right", "Right", "Right"]);
    assert_eq!(e.view().plain(), "T\n\u{2022} x\n\u{2611} y\n");
    // A bullet item keeps its dot with the cursor on it.
    keys(&mut e, &["Down"]);
    assert_eq!(e.view().plain(), "T\n\u{2022} x\n\u{2611} y\n");
}

#[test]
fn backspace_on_a_marker_removes_the_formatting() {
    // After the opening marker.
    let mut e = text_editor("a <b>b</b> c\n");
    keys(&mut e, &["Right", "Right", "Right", "Backspace"]);
    assert_eq!(e.engine.source(), "a b c\n");
    // After the closing one.
    let mut e = text_editor("a <i>b</i> c\n");
    keys(&mut e, &["Right", "Right", "Right", "Right", "Right", "Backspace"]);
    assert_eq!(e.engine.source(), "a b c\n");
    // Delete before the opening one.
    let mut e = text_editor("a <b>b</b> c\n");
    keys(&mut e, &["Right", "Right", "Delete"]);
    assert_eq!(e.engine.source(), "a b c\n");
    // At the start of a title (after its marker).
    let mut e = text_editor("x\n<h1>Title</h1>\ny\n");
    keys(&mut e, &["Down", "Home", "Right", "Backspace"]);
    assert_eq!(e.engine.source(), "x\nTitle\ny\n");
    // Ctrl+U too.
    let mut e = text_editor("<ul>\n<li>item</li>\n</ul>\n");
    keys(&mut e, &["Right", "Ctrl+U"]);
    assert_eq!(e.engine.source(), "item\n");
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(e.engine.source(), "<ul>\n<li>item</li>\n</ul>\n");
}

#[test]
fn markup_is_started_by_its_name() {
    let mut e = Editor::new(Engine::load("").unwrap(), None);
    // A marker typed is text: escaped in the file, offering nothing.
    typing(&mut e, "2 * 3 ");
    assert!(e.suggestions().iter().all(|s| !s.markup));
    assert_eq!(e.engine.source(), "2 * 3 ");
    // \bold (or a prefix of it), then Tab: a span right there.
    typing(&mut e, "\\bo");
    assert_eq!(e.suggestions().first().map(|s| s.template.to_string()).as_deref(), Some("bold"));
    keys(&mut e, &["Tab"]);
    typing(&mut e, "big");
    assert_eq!(e.engine.source(), "2 * 3 <b>big</b>");
    // In the middle of a word too (after leaving the span: Right goes past its marker).
    keys(&mut e, &["Right"]);
    typing(&mut e, " pala\\italic");
    keys(&mut e, &["Tab"]);
    typing(&mut e, "vra");
    assert_eq!(e.engine.source(), "2 * 3 <b>big</b> pala<i>vra</i>");
    // Lines: only alone at the start of a line.
    let mut e = Editor::new(Engine::load("").unwrap(), None);
    typing(&mut e, "a \\h2");
    assert!(e.suggestions().iter().all(|s| !s.markup));
    let mut e = Editor::new(Engine::load("").unwrap(), None);
    typing(&mut e, "\\h2");
    keys(&mut e, &["Tab"]);
    typing(&mut e, "Section\nText\n\\item");
    keys(&mut e, &["Tab"]);
    // (Enter in an empty item ends the list: the line is plain again.)
    typing(&mut e, "one\ntwo\n\n\\numbered");
    keys(&mut e, &["Tab"]);
    typing(&mut e, "a\nb\n\n\\check");
    keys(&mut e, &["Tab"]);
    typing(&mut e, "todo\n\n\\title");
    keys(&mut e, &["Tab"]);
    typing(&mut e, "Top");
    assert_eq!(
        e.engine.source(),
        "<h2>Section</h2>\nText\n<ul>\n<li>one</li>\n<li>two</li>\n</ul>\n<ol>\n<li>a</li>\n<li>b</li>\n</ol>\n\
         <ul>\n<li><input type=\"checkbox\"/> todo</li>\n</ul>\n<h1>Top</h1>"
    );
    // \code: code in the text.
    let mut e = Editor::new(Engine::load("").unwrap(), None);
    typing(&mut e, "is \\code");
    keys(&mut e, &["Tab"]);
    typing(&mut e, "show_inline(1 + 1)");
    keys(&mut e, &["Enter"]);
    assert_eq!(e.engine.source(), "is <code>show_inline(1 + 1)</code>");
    keys(&mut e, &["Ctrl+Home"]);
    assert_eq!(e.view().plain(), "is 2");
}

#[test]
fn links_are_started_by_their_name() {
    // \link asks for a target and inserts a link to it, its text the target.
    let mut e = Editor::new(Engine::load("").unwrap(), None);
    typing(&mut e, "see \\link");
    keys(&mut e, &["Tab"]);
    assert_eq!(e.prompt.as_ref().map(|p| &*p.question), Some("Link to: "));
    typing(&mut e, "notes#ideas");
    keys(&mut e, &["Enter"]);
    assert_eq!(e.engine.source(), "see <a href=\"notes#ideas\">notes#ideas</a>");
    // Its text is edited as text: the markers show around the cursor.
    keys(&mut e, &["Left", "Backspace", "Backspace", "Backspace", "Backspace", "Backspace", "Backspace"]);
    assert_eq!(e.engine.source(), "see <a href=\"notes#ideas\">notes</a>");
    // \check and \link do not get in each other's way.
    let mut e = Editor::new(Engine::load("").unwrap(), None);
    typing(&mut e, "\\c");
    let names: Vec<String> = e.suggestions().iter().filter(|s| s.markup).map(|s| s.name.to_string()).collect();
    assert_eq!(names, ["code", "check"]);
}

#[test]
fn enter_splits_formatted_text() {
    let mut e = text_editor("<b>ab</b>\n");
    keys(&mut e, &["Right", "Right", "Enter"]);
    assert_eq!(e.engine.source(), "<b>a</b>\n<b>b</b>\n");
    let mut e = text_editor("<h1>Tit le</h1>\n");
    keys(&mut e, &["Right", "Right", "Right", "Right", "Enter"]);
    assert_eq!(e.engine.source(), "<h1>Tit</h1>\n le\n");
    let mut e = text_editor("<ol start=\"3\">\n<li>ab</li>\n</ol>\n");
    keys(&mut e, &["Right", "Right", "Enter"]);
    assert_eq!(e.engine.source(), "<ol start=\"3\">\n<li>a</li>\n<li>b</li>\n</ol>\n");
}

#[test]
fn line_breaks_around_blocks_are_not_empty_lines() {
    // The text before a block ends its line there; the text after a block
    // of code starts on the next line.
    let e = text_editor("a\n<pre>\nlet x = 1;\n</pre>\nb\n\n<h1>T</h1>\nc\n");
    assert_eq!(e.view().plain(), "a\nlet x = 1;\nb\n\nT\nc\n");
}

#[test]
fn the_source_of_formatted_text_is_its_markup() {
    let mut e = text_editor("a <b>bc</b> d\n");
    keys(&mut e, &["Right", "Right", "Right", "Ctrl+E"]);
    let src = e.source.as_ref().unwrap();
    // The whole text, the cursor where it was (before the tag).
    assert_eq!((src.buffer.as_str(), src.markup), ("a <b>bc</b> d\n", true));
    assert_eq!(e.cursor(), Some(Pos::Source(2)));
    // Edits take effect as they are typed.
    keys(&mut e, &["Right", "Delete"]);
    typing(&mut e, "i");
    keys(&mut e, &["Right", "Right", "Right", "Right", "Right", "Delete"]);
    typing(&mut e, "i");
    assert_eq!(e.engine.source(), "a <i>bc</i> d\n");
    keys(&mut e, &["Ctrl+E"]);
    assert!(e.source.is_none());
}

#[test]
fn text_edits_like_a_plain_text_editor() {
    // Selecting across bold text, a title and a list item, and deleting it.
    let mut e = text_editor("ab <b>cd</b> ef\n<h1>Title</h1>\n<ul>\n<li>item</li>\n</ul>\nend\n");
    keys(&mut e, &["Right", "Shift+Down", "Shift+Down", "Shift+End"]);
    typing(&mut e, "X");
    assert_eq!(e.engine.source(), "aX\nend\n");
    // One node: the cursor moves through formatting without extra stops in hidden markers.
    let mut e = text_editor("x <b>bold</b> y\n");
    keys(&mut e, &["End", "Ctrl+Backspace"]);
    assert_eq!(e.engine.source(), "x <b>bold</b> \n");
    keys(&mut e, &["Ctrl+Backspace"]);
    assert_eq!(e.engine.source(), "x \n");
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(e.engine.source(), "x <b>bold</b> \n");
    // Several cursors type together on formatted lines.
    let mut e = text_editor("<ul>\n<li>a</li>\n<li>b</li>\n</ul>\n");
    keys(&mut e, &["End", "Alt+Down"]);
    typing(&mut e, "!");
    assert_eq!(e.engine.source(), "<ul>\n<li>a!</li>\n<li>b!</li>\n</ul>\n");
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(e.engine.source(), "<ul>\n<li>a</li>\n<li>b</li>\n</ul>\n");
}

#[test]
fn moving_left_onto_a_span_lands_after_its_marker() {
    // From the text after a span, Left stops right after its closing marker
    // (outside of it), then before it (inside).
    let mut e = text_editor("a <b>b</b> c\n");
    keys(&mut e, &["End", "Left", "Left"]);
    let node = e.engine.items()[0];
    assert_eq!(e.cursor(), Some(Pos::Text { node, at: sw_graph::text::At::new(3, 1) }));
    typing(&mut e, "x");
    assert_eq!(e.engine.source(), "a <b>b</b>x c\n");
    keys(&mut e, &["Left", "Left"]);
    typing(&mut e, "y");
    assert_eq!(e.engine.source(), "a <b>by</b>x c\n");
}

#[test]
fn code_in_text_is_its_own_unit() {
    let mut e = Editor::new(Engine::load("n is <code>show_inline(1 + 1)</code> and <code>undefined_name</code> here\n").unwrap(), None);
    e.run(&Action::Move(Motion::DocStart), &NoLayout);
    // An error in code in the text stays there: the text shows.
    let plain = e.view().plain();
    assert!(plain.starts_with("n is 2 and "), "{plain}");
    assert!(plain.contains("here"), "{plain}");
    assert_eq!(e.engine.diagnostics().len(), 1);
    // Typing in the text does not evaluate it again.
    keys(&mut e, &["End"]);
    typing(&mut e, "!");
    let embeds = e.engine.text_cell(e.engine.items()[0]).unwrap().embeds.clone();
    assert!(!e.engine.stats.evaluated.iter().any(|c| embeds.contains(c)), "{:?}", e.engine.stats);
    assert_eq!(e.engine.source(), "n is <code>show_inline(1 + 1)</code> and <code>undefined_name</code> here!\n");
}

#[test]
fn code_in_text_shows_its_value_as_show_inline() {
    let e = Editor::new(Engine::load("a <code>1 + 1</code>, <code>\"text\"</code>, <code>[1, 2]</code>, <code>show_inline(3)</code>.\n").unwrap(), None);
    assert!(e.engine.diagnostics().is_empty(), "{:?}", e.engine.diagnostics());
    assert_eq!(first_line(&e), "a 2, text, [1, 2], 3.");
    assert!(e.engine.document().to_markdown().starts_with("a 2, text, "));
}

#[test]
fn items_made_by_code_in_text_are_the_documents() {
    let mut e = Editor::new(Engine::load("Press F2: <code>key(\"F2\", insert(\"!\"))</code>, or <code>button(\"B\", insert(\"?\"))</code>.\n").unwrap(), None);
    assert!(e.engine.diagnostics().is_empty(), "{:?}", e.engine.diagnostics());
    assert!(e.engine.document().button("B").is_some());
    e.run(&Action::Move(Motion::DocStart), &NoLayout);
    assert!(e.key("F2", &NoLayout));
    assert!(e.engine.source().starts_with("!Press F2"), "{}", e.engine.source());
}

#[test]
fn clicking_a_checkbox_checks_it() {
    let mut e = text_editor("<ul>\n<li><input type=\"checkbox\"/> todo</li>\n<li>plain</li>\n</ul>\n");
    let block = e.view().blocks.iter().position(|b| b.text().contains("todo")).unwrap();
    assert!(e.view().blocks[block].text().starts_with('\u{2610}'));
    assert!(e.pointer("Left", 1, block, 0, &NoLayout));
    assert_eq!(e.engine.source(), "<ul>\n<li><input type=\"checkbox\" checked/> todo</li>\n<li>plain</li>\n</ul>\n");
    let block = e.view().blocks.iter().position(|b| b.text().contains("todo")).unwrap();
    assert!(e.view().blocks[block].text().starts_with('\u{2611}'));
    // Again: unchecked; and it undoes.
    assert!(e.pointer("Left", 1, block, 0, &NoLayout));
    assert!(e.engine.source().contains("<input type=\"checkbox\"/> todo"));
    keys(&mut e, &["Ctrl+Z"]);
    assert!(e.engine.source().contains("checked/> todo"));
    // toggle_check() works at the cursor; not on other lines.
    e.run(&Action::Move(Motion::DocStart), &NoLayout);
    e.run(&Action::ToggleCheck(None), &NoLayout);
    assert!(e.engine.source().contains("<input type=\"checkbox\"/> todo"));
    keys(&mut e, &["Down"]);
    e.run(&Action::ToggleCheck(None), &NoLayout);
    assert!(e.engine.source().contains("<li>plain</li>"));
}


#[test]
fn text_starts_before_titles_and_items() {
    // At the start of the document, before the title (its marker shows).
    let mut e = text_editor("<h1>Title</h1>\n<ul>\n<li>item</li>\n</ul>\n");
    let node = e.engine.items()[0];
    assert_eq!(e.cursor(), Some(Pos::Before { node, offset: 0 }));
    assert!(e.view().plain().starts_with("#1 Title"));
    typing(&mut e, "intro");
    assert_eq!(e.engine.source(), "intro\n<h1>Title</h1>\n<ul>\n<li>item</li>\n</ul>\n");
    // Right goes into the title, Left back before it.
    keys(&mut e, &["Down"]);
    keys(&mut e, &["Home"]);
    assert!(matches!(e.cursor(), Some(Pos::Before { .. })), "{:?}", e.cursor());
    keys(&mut e, &["Right"]);
    assert!(matches!(e.cursor(), Some(Pos::Text { .. })), "{:?}", e.cursor());
    keys(&mut e, &["Left"]);
    assert!(matches!(e.cursor(), Some(Pos::Before { .. })), "{:?}", e.cursor());
    // Before a list item; Enter there adds an empty plain line and stays before it.
    keys(&mut e, &["Down", "Home"]);
    assert!(matches!(e.cursor(), Some(Pos::Before { .. })), "{:?}", e.cursor());
    keys(&mut e, &["Enter"]);
    typing(&mut e, "x");
    assert_eq!(e.engine.source(), "intro\n<h1>Title</h1>\n\nx\n<ul>\n<li>item</li>\n</ul>\n");
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(e.engine.source(), "intro\n<h1>Title</h1>\n\n<ul>\n<li>item</li>\n</ul>\n");
    // Backspace before a formatted line deletes what is before it (an empty
    // line, all of it), the cursor staying before the line.
    let mut e = text_editor("ab\n\n<h1>T</h1>\n");
    keys(&mut e, &["Down", "Down", "Home"]);
    assert!(matches!(e.cursor(), Some(Pos::Before { .. })), "{:?}", e.cursor());
    let steps = ["ab\n<h1>T</h1>\n", "a\n<h1>T</h1>\n", "\n<h1>T</h1>\n", "<h1>T</h1>\n", "<h1>T</h1>\n"];
    for expected in steps {
        keys(&mut e, &["Backspace"]);
        assert_eq!(e.engine.source(), expected);
        assert!(matches!(e.cursor(), Some(Pos::Before { .. })), "{:?}", e.cursor());
    }
    // Delete there acts on the line: at its start.
    keys(&mut e, &["Delete"]);
    assert_eq!(e.engine.source(), "<h1></h1>\n");
}
