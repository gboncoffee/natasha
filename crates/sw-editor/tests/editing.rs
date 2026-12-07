//! Editing text: typing, moving, selecting, formatting and code.

use sw_doc::text::At;
use sw_editor::{Action, BlockKind, Editor, Markup, Motion, NoLayout, Pos};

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

/// A document from its markup, the cursor at its start.
fn editor(src: &str) -> Editor {
    let mut e = Editor::from_source(src).unwrap();
    e.run(&Action::Move(Motion::DocStart), &NoLayout);
    e
}

fn source(e: &Editor) -> String {
    e.doc.body()
}

fn first_line(e: &Editor) -> String {
    e.view().plain().lines().next().unwrap_or("").to_string()
}

#[test]
fn keys_do_what_the_keymap_says() {
    let mut e = editor("text");
    assert!(!e.key("F9", &NoLayout));
    assert!(!e.key("Ctrl+Alt+F9", &NoLayout));
    assert_eq!(source(&e), "text");
}

#[test]
fn typing_and_deleting() {
    let mut e = editor("Hello");
    keys(&mut e, &["End"]);
    assert_eq!(e.cursor_location(), Some((0, 5)));
    typing(&mut e, " world");
    assert_eq!(first_line(&e), "Hello world");
    keys(&mut e, &["Backspace", "Backspace"]);
    assert_eq!(first_line(&e), "Hello wor");
    keys(&mut e, &["Home", "Delete"]);
    assert_eq!(first_line(&e), "ello wor");
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(first_line(&e), "Hello wor");
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(first_line(&e), "Hello worl");
    // Typing undoes as one step.
    keys(&mut e, &["Ctrl+Z", "Ctrl+Z"]);
    assert_eq!(first_line(&e), "Hello");
    keys(&mut e, &["Ctrl+Y"]);
    assert_eq!(first_line(&e), "Hello world");
}

#[test]
fn enter_starts_a_line_and_accents_are_characters() {
    let mut e = editor("caf");
    keys(&mut e, &["End"]);
    typing(&mut e, "é\ntwo");
    assert_eq!(e.view().plain(), "café\ntwo");
    keys(&mut e, &["Up", "End", "Backspace"]);
    assert_eq!(e.view().plain(), "caf\ntwo");
}

#[test]
fn shift_selects_and_typing_replaces() {
    let mut e = editor("Hello world");
    keys(&mut e, &["End", "Shift+Left", "Shift+Left", "Shift+Left", "Shift+Left", "Shift+Left"]);
    assert_eq!(e.selected_ranges(), vec![(0, 6, 11)]);
    typing(&mut e, "you");
    assert_eq!(first_line(&e), "Hello you");
    assert!(e.selections()[0].is_empty());
    keys(&mut e, &["Shift+Home", "Backspace"]);
    assert_eq!(source(&e), "");
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(first_line(&e), "Hello you");
}

#[test]
fn several_cursors_type_together_and_undo_as_one() {
    let mut e = editor("ab\ncd");
    keys(&mut e, &["Alt+Down"]);
    assert_eq!(e.selections().len(), 2);
    typing(&mut e, "x");
    assert_eq!(e.view().plain(), "xab\nxcd");
    keys(&mut e, &["Right", "Backspace"]);
    assert_eq!(e.view().plain(), "xb\nxd");
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(e.view().plain(), "xab\nxcd");
    keys(&mut e, &["Escape"]);
    assert_eq!(e.selections().len(), 1);
    // Cursors on the same line stay consistent.
    let mut e = editor("abc");
    keys(&mut e, &["Right"]);
    e.pointer("Alt+Left", 1, 0, 3, &NoLayout);
    typing(&mut e, "x");
    assert_eq!(first_line(&e), "axbcx");
    keys(&mut e, &["Backspace"]);
    assert_eq!(first_line(&e), "abc");
}

#[test]
fn text_shows_as_written() {
    let e = editor("one  two\n\n  three");
    assert_eq!(e.view().blocks[0].text(), "one  two\n\n  three");
}

#[test]
fn documents_open_without_a_cursor() {
    let mut e = Editor::from_source("Hello").unwrap();
    assert_eq!(e.cursor(), None);
    // Typing without a cursor does nothing.
    keys(&mut e, &["a"]);
    assert_eq!(first_line(&e), "Hello");
    // A motion starts a cursor.
    keys(&mut e, &["End"]);
    assert_eq!(e.cursor_location(), Some((0, 5)));
    // A click outside the text removes it.
    e.pointer_outside("Left", 1, &NoLayout);
    assert_eq!(e.cursor(), None);
    keys(&mut e, &["Right"]);
    assert_eq!(e.cursor_location(), Some((0, 0)));
    // An empty document can be typed into at once.
    let mut e = Editor::from_source("").unwrap();
    typing(&mut e, "hi");
    assert_eq!(source(&e), "hi");
}

#[test]
fn the_mouse_places_selects_and_drags() {
    let mut e = editor("hello world");
    assert!(e.drag("Left", (0, 1), (0, 4), &NoLayout));
    assert_eq!(e.selected_text(), "ell");
    assert!(e.drag("Left", (0, 1), (0, 8), &NoLayout));
    assert_eq!(e.selected_text(), "ello wo");
    assert!(e.pointer("Left", 2, 0, 8, &NoLayout));
    assert_eq!(e.selected_text(), "world");
    assert!(e.pointer("Left", 3, 0, 2, &NoLayout));
    assert_eq!(e.selected_text(), "hello world");
    assert!(e.pointer("Left", 1, 0, 2, &NoLayout));
    assert!(e.pointer("Shift+Left", 1, 0, 5, &NoLayout));
    assert_eq!(e.selected_text(), "llo");
}

#[test]
fn words_selection_and_clipboard() {
    let mut e = editor("one two_2 three");
    keys(&mut e, &["Ctrl+Right", "Ctrl+Shift+Right"]);
    assert_eq!(e.selected_text(), " two_2");
    keys(&mut e, &["Ctrl+C"]);
    assert!(e.copied);
    assert_eq!(e.clipboard, " two_2");
    keys(&mut e, &["End", "Ctrl+V"]);
    assert_eq!(source(&e), "one two_2 three two_2");
    keys(&mut e, &["Ctrl+Backspace", "Ctrl+Backspace"]);
    assert_eq!(source(&e), "one two_2 ");
    keys(&mut e, &["Ctrl+L", "Ctrl+X"]);
    assert_eq!(e.clipboard, "one two_2 ");
    assert_eq!(source(&e), "");
}

#[test]
fn markers_show_only_around_the_cursor() {
    let mut e = editor("a <b>b</b> c\n");
    assert_eq!(e.view().plain(), "a b c\n");
    keys(&mut e, &["Right", "Right"]);
    assert_eq!(e.view().plain(), "a *b* c\n");
    keys(&mut e, &["Right"]);
    assert_eq!(e.cursor_location(), Some((0, 3)));
    keys(&mut e, &["Right", "Right", "Right"]);
    assert_eq!(e.view().plain(), "a b c\n");
    // Lines show their marker while the cursor is on them, else a glyph: a
    // title its level; a bullet item its dot and a checklist item its box always.
    let mut e = editor("<h1>T</h1>\n<ul>\n<li>x</li>\n<li><input type=\"checkbox\" checked/> y</li>\n</ul>\n");
    assert_eq!(e.view().plain(), "#1 T\n\u{2022} x\n\u{2611} y\n");
    assert!(matches!(e.view().blocks[0].kind, BlockKind::Line(Markup::Heading(1), true)));
    keys(&mut e, &["Right", "Right", "Right"]);
    assert_eq!(e.view().plain(), "T\n\u{2022} x\n\u{2611} y\n");
    keys(&mut e, &["Down"]);
    assert_eq!(e.view().plain(), "T\n\u{2022} x\n\u{2611} y\n");
}

#[test]
fn backspace_on_a_marker_removes_the_formatting() {
    let mut e = editor("a <b>b</b> c\n");
    keys(&mut e, &["Right", "Right", "Right", "Backspace"]);
    assert_eq!(source(&e), "a b c\n");
    let mut e = editor("a <i>b</i> c\n");
    keys(&mut e, &["Right", "Right", "Right", "Right", "Right", "Backspace"]);
    assert_eq!(source(&e), "a b c\n");
    let mut e = editor("a <b>b</b> c\n");
    keys(&mut e, &["Right", "Right", "Delete"]);
    assert_eq!(source(&e), "a b c\n");
    let mut e = editor("x\n<h1>Title</h1>\ny\n");
    keys(&mut e, &["Down", "Home", "Right", "Backspace"]);
    assert_eq!(source(&e), "x\nTitle\ny\n");
    let mut e = editor("<ul>\n<li>item</li>\n</ul>\n");
    keys(&mut e, &["Right", "Ctrl+U"]);
    assert_eq!(source(&e), "item\n");
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(source(&e), "<ul>\n<li>item</li>\n</ul>\n");
}

#[test]
fn markup_is_started_by_its_name() {
    let mut e = Editor::from_source("").unwrap();
    // A marker typed is text, offering nothing.
    typing(&mut e, "2 * 3 ");
    assert!(e.suggestions().is_empty());
    assert_eq!(source(&e), "2 * 3 ");
    // \bold (or a prefix of it), then Tab: a span right there.
    typing(&mut e, "\\bo");
    assert_eq!(e.suggestions().first().map(|s| s.name), Some("bold"));
    keys(&mut e, &["Tab"]);
    typing(&mut e, "big");
    assert_eq!(source(&e), "2 * 3 <b>big</b>");
    keys(&mut e, &["Right"]);
    typing(&mut e, " pala\\italic");
    keys(&mut e, &["Tab"]);
    typing(&mut e, "vra");
    assert_eq!(source(&e), "2 * 3 <b>big</b> pala<i>vra</i>");
    // Lines: only alone at the start of a line.
    let mut e = Editor::from_source("").unwrap();
    typing(&mut e, "a \\h2");
    assert!(e.suggestions().iter().all(|s| s.name != "h2"));
    let mut e = Editor::from_source("").unwrap();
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
        source(&e),
        "<h2>Section</h2>\nText\n<ul>\n<li>one</li>\n<li>two</li>\n</ul>\n<ol>\n<li>a</li>\n<li>b</li>\n</ol>\n\
         <ul>\n<li><input type=\"checkbox\"/> todo</li>\n</ul>\n<h1>Top</h1>"
    );
    // \code: code in the text, verbatim.
    let mut e = Editor::from_source("").unwrap();
    typing(&mut e, "is \\code");
    keys(&mut e, &["Tab"]);
    typing(&mut e, "a < b \\bold");
    // No formatting inside code.
    assert!(e.suggestions().is_empty());
    assert_eq!(source(&e), "is <code>a &lt; b \\bold</code>");
}

#[test]
fn links_are_started_by_their_name() {
    let mut e = Editor::from_source("").unwrap();
    typing(&mut e, "see \\link");
    keys(&mut e, &["Tab"]);
    assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Link to: "));
    typing(&mut e, "notes#ideas");
    keys(&mut e, &["Enter"]);
    assert_eq!(source(&e), "see <a href=\"notes#ideas\">notes#ideas</a>");
    keys(&mut e, &["Left", "Backspace", "Backspace", "Backspace", "Backspace", "Backspace", "Backspace"]);
    assert_eq!(source(&e), "see <a href=\"notes#ideas\">notes</a>");
    let mut e = Editor::from_source("").unwrap();
    typing(&mut e, "\\c");
    let names: Vec<&str> = e.suggestions().iter().map(|s| s.name).collect();
    assert_eq!(names, ["code", "check"]);
}

#[test]
fn enter_splits_formatted_text() {
    let mut e = editor("<b>ab</b>\n");
    keys(&mut e, &["Right", "Right", "Enter"]);
    assert_eq!(source(&e), "<b>a</b>\n<b>b</b>\n");
    let mut e = editor("<h1>Tit le</h1>\n");
    keys(&mut e, &["Right", "Right", "Right", "Right", "Enter"]);
    assert_eq!(source(&e), "<h1>Tit</h1>\n le\n");
    let mut e = editor("<ol start=\"3\">\n<li>ab</li>\n</ol>\n");
    keys(&mut e, &["Right", "Right", "Enter"]);
    assert_eq!(source(&e), "<ol start=\"3\">\n<li>a</li>\n<li>b</li>\n</ol>\n");
}

#[test]
fn the_source_of_the_document_is_its_markup() {
    let mut e = editor("a <b>bc</b> d\n");
    keys(&mut e, &["Right", "Right", "Right", "Ctrl+E"]);
    let src = e.source.as_ref().unwrap();
    // The whole text, the cursor where it was (before the tag).
    assert_eq!(src.buffer, "a <b>bc</b> d\n");
    assert_eq!(e.cursor(), Some(Pos::Source(2)));
    assert_eq!(e.view().blocks[0].kind, BlockKind::Source);
    // Edits take effect as they are typed.
    keys(&mut e, &["Right", "Delete"]);
    typing(&mut e, "i");
    keys(&mut e, &["Right", "Right", "Right", "Right", "Right", "Delete"]);
    typing(&mut e, "i");
    assert_eq!(source(&e), "a <i>bc</i> d\n");
    // What does not read keeps the last version, and says why.
    keys(&mut e, &["Ctrl+End"]);
    typing(&mut e, "<ul>");
    assert!(e.source.as_ref().unwrap().error.is_some());
    assert_eq!(source(&e), "a <i>bc</i> d\n&lt;ul");
    keys(&mut e, &["Backspace", "Backspace", "Backspace", "Backspace"]);
    assert!(e.source.as_ref().unwrap().error.is_none());
    keys(&mut e, &["Left", "Left", "Left", "Left", "Left", "Left", "Ctrl+E"]);
    assert!(e.source.is_none());
    // The cursor goes back to the text, where it was (after `bc`).
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(4, 0))));
}

#[test]
fn text_edits_like_a_plain_text_editor() {
    let mut e = editor("ab <b>cd</b> ef\n<h1>Title</h1>\n<ul>\n<li>item</li>\n</ul>\nend\n");
    keys(&mut e, &["Right", "Shift+Down", "Shift+Down", "Shift+End"]);
    typing(&mut e, "X");
    assert_eq!(source(&e), "aX\nend\n");
    let mut e = editor("x <b>bold</b> y\n");
    keys(&mut e, &["End", "Ctrl+Backspace"]);
    assert_eq!(source(&e), "x <b>bold</b> \n");
    keys(&mut e, &["Ctrl+Backspace"]);
    assert_eq!(source(&e), "x \n");
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(source(&e), "x <b>bold</b> \n");
    let mut e = editor("<ul>\n<li>a</li>\n<li>b</li>\n</ul>\n");
    keys(&mut e, &["End", "Alt+Down"]);
    typing(&mut e, "!");
    assert_eq!(source(&e), "<ul>\n<li>a!</li>\n<li>b!</li>\n</ul>\n");
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(source(&e), "<ul>\n<li>a</li>\n<li>b</li>\n</ul>\n");
}

#[test]
fn moving_left_onto_a_span_lands_after_its_marker() {
    let mut e = editor("a <b>b</b> c\n");
    keys(&mut e, &["End", "Left", "Left"]);
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(3, 1))));
    typing(&mut e, "x");
    assert_eq!(source(&e), "a <b>b</b>x c\n");
    keys(&mut e, &["Left", "Left"]);
    typing(&mut e, "y");
    assert_eq!(source(&e), "a <b>by</b>x c\n");
}

#[test]
fn clicking_a_checkbox_checks_it() {
    let mut e = editor("<ul>\n<li><input type=\"checkbox\"/> todo</li>\n<li>plain</li>\n</ul>\n");
    let block = e.view().blocks.iter().position(|b| b.text().contains("todo")).unwrap();
    assert!(e.view().blocks[block].text().starts_with('\u{2610}'));
    assert!(e.pointer("Left", 1, block, 0, &NoLayout));
    assert_eq!(source(&e), "<ul>\n<li><input type=\"checkbox\" checked/> todo</li>\n<li>plain</li>\n</ul>\n");
    assert!(e.pointer("Left", 1, block, 0, &NoLayout));
    assert!(source(&e).contains("<input type=\"checkbox\"/> todo"));
    keys(&mut e, &["Ctrl+Z"]);
    assert!(source(&e).contains("checked/> todo"));
    e.run(&Action::Move(Motion::DocStart), &NoLayout);
    keys(&mut e, &["Ctrl+Space"]);
    assert!(source(&e).contains("<input type=\"checkbox\"/> todo"));
    keys(&mut e, &["Down"]);
    e.run(&Action::ToggleCheck(None), &NoLayout);
    assert!(source(&e).contains("<li>plain</li>"));
}

#[test]
fn text_starts_before_titles_and_items() {
    let mut e = editor("<h1>Title</h1>\n<ul>\n<li>item</li>\n</ul>\n");
    assert_eq!(e.cursor(), Some(Pos::Before(0)));
    assert!(e.view().plain().starts_with("#1 Title"));
    typing(&mut e, "intro");
    assert_eq!(source(&e), "intro\n<h1>Title</h1>\n<ul>\n<li>item</li>\n</ul>\n");
    keys(&mut e, &["Down", "Home"]);
    assert!(matches!(e.cursor(), Some(Pos::Before(_))), "{:?}", e.cursor());
    keys(&mut e, &["Right"]);
    assert!(matches!(e.cursor(), Some(Pos::Text(_))), "{:?}", e.cursor());
    keys(&mut e, &["Left"]);
    assert!(matches!(e.cursor(), Some(Pos::Before(_))), "{:?}", e.cursor());
    keys(&mut e, &["Down", "Home"]);
    assert!(matches!(e.cursor(), Some(Pos::Before(_))), "{:?}", e.cursor());
    keys(&mut e, &["Enter"]);
    typing(&mut e, "x");
    assert_eq!(source(&e), "intro\n<h1>Title</h1>\n\nx\n<ul>\n<li>item</li>\n</ul>\n");
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(source(&e), "intro\n<h1>Title</h1>\n\n<ul>\n<li>item</li>\n</ul>\n");
    let mut e = editor("ab\n\n<h1>T</h1>\n");
    keys(&mut e, &["Down", "Down", "Home"]);
    assert!(matches!(e.cursor(), Some(Pos::Before(_))), "{:?}", e.cursor());
    for expected in ["ab\n<h1>T</h1>\n", "a\n<h1>T</h1>\n", "\n<h1>T</h1>\n", "<h1>T</h1>\n", "<h1>T</h1>\n"] {
        keys(&mut e, &["Backspace"]);
        assert_eq!(source(&e), expected);
        assert!(matches!(e.cursor(), Some(Pos::Before(_))), "{:?}", e.cursor());
    }
    keys(&mut e, &["Delete"]);
    assert_eq!(source(&e), "<h1></h1>\n");
}

#[test]
fn blocks_of_code_are_verbatim_lines() {
    let src = "a\n<pre lang=\"rust\">\nlet x = 1;\n</pre>\nb\n";
    let mut e = editor(src);
    // A block of its own, between the text around it.
    let kinds: Vec<BlockKind> = e.view().blocks.iter().map(|b| b.kind).collect();
    assert_eq!(kinds.len(), 3);
    assert!(matches!(kinds[1], BlockKind::Pre(l) if &*l.get() == "rust"));
    assert_eq!(e.view().plain(), "a\nlet x = 1;\nb\n");
    // Typing in it: markers and backslashes are only text.
    keys(&mut e, &["Down", "End"]);
    typing(&mut e, " // *x* \\bold");
    assert!(e.suggestions().is_empty());
    keys(&mut e, &["Tab"]);
    assert_eq!(source(&e), "a\n<pre lang=\"rust\">\nlet x = 1; // *x* \\bold  \n</pre>\nb\n");
    // Enter goes on in code; on an empty last line, it ends the block.
    let mut e = editor(src);
    keys(&mut e, &["Down", "End"]);
    typing(&mut e, "\nlet y = 2;\n\n");
    assert_eq!(source(&e), "a\n<pre lang=\"rust\">\nlet x = 1;\nlet y = 2;\n</pre>\n\nb\n");
    typing(&mut e, "after");
    assert_eq!(source(&e), "a\n<pre lang=\"rust\">\nlet x = 1;\nlet y = 2;\n</pre>\nafter\nb\n");
    // Empty lines inside the block stay in it.
    let mut e = editor(src);
    // (Home goes before the block, Right into its first line.)
    keys(&mut e, &["Down", "Home"]);
    assert_eq!(e.cursor(), Some(Pos::Before(2)));
    keys(&mut e, &["Right"]);
    typing(&mut e, "\n");
    assert!(source(&e).contains("<pre lang=\"rust\">\n\nlet x = 1;\n</pre>"), "{}", source(&e));
    // Backspace at the start of a line of code joins it with the line
    // before; at the start of the block, the line is no longer code.
    keys(&mut e, &["Backspace"]);
    assert!(source(&e).contains("<pre lang=\"rust\">\nlet x = 1;\n</pre>"), "{}", source(&e));
    keys(&mut e, &["Backspace"]);
    assert_eq!(source(&e), "a\nlet x = 1;\nb\n");
    // Pasting several lines into code keeps them code, empty ones too.
    let mut e = editor(src);
    keys(&mut e, &["Down", "End"]);
    e.clipboard = "\n\nz".into();
    keys(&mut e, &["Ctrl+V"]);
    assert_eq!(source(&e), "a\n<pre lang=\"rust\">\nlet x = 1;\n\nz\n</pre>\nb\n");
}

#[test]
fn blocks_of_code_are_started_by_name() {
    let mut e = Editor::from_source("").unwrap();
    typing(&mut e, "Run:\n\\block");
    keys(&mut e, &["Tab"]);
    assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Language: "));
    typing(&mut e, "sh\nls -la\n\nDone.");
    assert_eq!(source(&e), "Run:\n<pre lang=\"sh\">\nls -la\n</pre>\nDone.");
    // \block only alone on its line.
    let mut e = Editor::from_source("").unwrap();
    typing(&mut e, "x \\block");
    assert!(e.suggestions().iter().all(|s| s.name != "block"));
}

#[test]
fn anchors_are_places_with_names() {
    let mut e = Editor::from_source("").unwrap();
    typing(&mut e, "one \\anchor");
    keys(&mut e, &["Tab"]);
    assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Anchor: "));
    typing(&mut e, "here\n");
    typing(&mut e, "two");
    assert_eq!(source(&e), "one <a id=\"here\"></a>two");
    // It shows where a cursor is.
    assert!(!e.view().plain().contains("here"));
    keys(&mut e, &["Left", "Left", "Left"]);
    assert!(e.view().plain().contains("\u{2693}here"), "{}", e.view().plain());
    keys(&mut e, &["Ctrl+U"]);
    assert_eq!(source(&e), "one two");
}

#[test]
fn undo_restores_the_cursors() {
    let mut e = editor("abc");
    keys(&mut e, &["End"]);
    typing(&mut e, "def");
    keys(&mut e, &["Home"]);
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(source(&e), "abc");
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(3, 0))));
    keys(&mut e, &["Ctrl+Y"]);
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(6, 0))));
    // Moving between typing makes two steps.
    typing(&mut e, "g");
    keys(&mut e, &["Left", "Right"]);
    typing(&mut e, "h");
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(source(&e), "abcdefg");
}
