//! Editing text: typing, moving, selecting, formatting and code.

use natasha_doc::text::At;
use natasha_editor::{Action, BlockKind, Editor, Markup, Motion, Name, NoLayout, Pos};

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

/// A document whose verses are scanned by hand only (see `manual_scansion`).
fn manual(src: &str) -> Editor {
    editor(&format!("<meta tags=\"manual_scansion\"/>\n{src}"))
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
fn every_line_is_a_paragraph() {
    let mut e = editor("one  two\n\n  three");
    let blocks: Vec<(BlockKind, String)> = e.view().blocks.iter().map(|b| (b.kind, b.text())).collect();
    let para = |s: &str| (BlockKind::Paragraph, s.to_string());
    assert_eq!(blocks, [para("one  two"), para(""), para("  three")]);
    // Enter starts a new paragraph, Backspace at its start joins it with the one before.
    keys(&mut e, &["Ctrl+Home", "Ctrl+Right"]);
    keys(&mut e, &["Enter"]);
    assert_eq!(e.view().blocks.len(), 4);
    assert_eq!(e.cursor_location(), Some((1, 0)));
    keys(&mut e, &["Backspace"]);
    assert_eq!(e.view().blocks[0].text(), "one  two");
    // Right from the end of a paragraph goes to the start of the next.
    keys(&mut e, &["End", "Right"]);
    assert_eq!(e.cursor_location(), Some((1, 0)));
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
fn clicks_past_the_text_reach_its_end() {
    // Below the text: its end, after the block it ends with.
    let mut e = editor("ab\n<verse>\nv\n</verse>\n");
    let end = e.doc.text.text.len();
    assert!(e.pointer_end("Left", &NoLayout));
    assert_eq!(e.cursor(), Some(Pos::After(end)));
    typing(&mut e, "x");
    assert_eq!(source(&e), "ab\n<verse>\nv\n</verse>\nx");
    // Shift selects up to it, Alt adds a cursor there.
    let mut e = editor("one two");
    assert!(e.pointer("Left", 1, 0, 0, &NoLayout));
    assert!(e.pointer_end("Shift+Left", &NoLayout));
    assert_eq!(e.selected_text(), "one two");
    let mut e = editor("one two");
    assert!(e.pointer("Left", 1, 0, 0, &NoLayout));
    assert!(e.pointer_end("Alt+Left", &NoLayout));
    assert_eq!(e.selections().len(), 2);
    // Near a link, between blocks, a click does not follow it.
    let mut e = editor("<a href=\"#x\">link</a>\n<a id=\"x\"></a>there");
    assert!(e.pointer_near("Left", 1, 0, 2, &NoLayout));
    assert_eq!(e.cursor_location(), Some((0, 2)));
    assert!(e.pointer("Left", 1, 0, 2, &NoLayout));
    let there = e.doc.text.text.find("there").unwrap();
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(there, 0))));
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
    assert!(matches!(e.view().blocks[0].kind, BlockKind::Line(Markup::Heading(1, _), true)));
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
fn images_are_started_by_their_name() {
    let mut e = Editor::from_source("").unwrap();
    typing(&mut e, "a \\ima");
    keys(&mut e, &["Tab"]);
    assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Image: "));
    typing(&mut e, "pics/cat.png");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(source(&e), "a <img src=\"pics/cat.png\"/>");
    // Its text describes it, plain: no formatting starts in it (the cursor
    // is at its end, inside it).
    typing(&mut e, " \\bo");
    assert!(e.suggestions().is_empty());
    keys(&mut e, &["Backspace", "Backspace", "Backspace"]);
    typing(&mut e, "of a cat");
    assert_eq!(source(&e), "a <img src=\"pics/cat.png\" alt=\"pics/cat.png of a cat\"/>");
    // The selection is made one by the command, its text describing it.
    let mut e = editor("A cat, sleeping.");
    keys(&mut e, &["Shift+Right", "Shift+Right", "Shift+Right", "Shift+Right", "Shift+Right", "Alt+X"]);
    typing(&mut e, "make-image");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Image: "));
    typing(&mut e, "~/cat.png");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(source(&e), "<img src=\"~/cat.png\" alt=\"A cat\"/>, sleeping.");
    // Its block shows its picture, and its text as an image's.
    let b = &e.view().blocks[0];
    assert_eq!(b.images, [(Name::new("~/cat.png"), Name::new(""))]);
    assert!(b.runs.iter().any(|r| r.style.image && r.text == "A cat"), "{:?}", b.runs);
    // Not in code.
    let mut e = editor("<code>x</code>");
    keys(&mut e, &["Right", "Shift+Right", "Alt+X"]);
    typing(&mut e, "make-image");
    keys(&mut e, &["Ctrl+Enter"]);
    typing(&mut e, "x.png");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(source(&e), "<code>x</code>");
    assert!(e.status.starts_with("an image is"), "{}", e.status);
}

#[test]
fn a_span_emptied_from_inside_stays_while_the_cursor_is_in_it() {
    // A link's whole text deleted from inside it: typed again, it is the link's.
    let mut e = Editor::from_source("").unwrap();
    typing(&mut e, "see \\link");
    keys(&mut e, &["Tab"]);
    typing(&mut e, "notes");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(source(&e), "see <a href=\"notes\">notes</a>");
    keys(&mut e, &["Backspace", "Backspace", "Backspace", "Backspace", "Backspace"]);
    // Empty, it is not written; the cursor is in it, its markers shown.
    assert_eq!(source(&e), "see ");
    assert_eq!(first_line(&e), "see [](notes)");
    typing(&mut e, "ideas");
    assert_eq!(source(&e), "see <a href=\"notes\">ideas</a>");
    // Once the cursor leaves it, empty, it goes.
    keys(&mut e, &["Backspace", "Backspace", "Backspace", "Backspace", "Backspace", "Left"]);
    assert!(e.doc.text.marks.is_empty(), "{:?}", e.doc.text.marks);
    keys(&mut e, &["Right"]);
    typing(&mut e, "x");
    assert_eq!(source(&e), "see x");
    // Deleting forward, and the selected text, from inside it, as well.
    let mut e = editor("a <b>bold</b> c");
    keys(&mut e, &["Right", "Right", "Right", "Delete", "Delete", "Delete", "Delete"]);
    typing(&mut e, "B");
    assert_eq!(source(&e), "a <b>B</b> c");
    keys(&mut e, &["Shift+Left"]);
    typing(&mut e, "new");
    assert_eq!(source(&e), "a <b>new</b> c");
    // Not when its markers are deleted with it.
    let mut e = editor("a <b>bold</b> c");
    keys(&mut e, &["Right", "Right", "Shift+End", "Shift+Left", "Shift+Left"]);
    typing(&mut e, "x");
    assert_eq!(source(&e), "a x c");
    // An empty span made by its name goes too, once left.
    let mut e = Editor::from_source("").unwrap();
    typing(&mut e, "a \\bold");
    keys(&mut e, &["Tab", "Left", "Right"]);
    typing(&mut e, "b");
    assert_eq!(source(&e), "a b");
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
fn blocks_of_code_are_tangled_to_the_file_they_name() {
    let mut e = editor("a\n<pre lang=\"rust\">\nlet x = 1;\nlet y = 2;\n</pre>\nb\n");
    // Not in code: no file to set.
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "tangle-to");
    keys(&mut e, &["Enter"]);
    assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Tangle to: "));
    typing(&mut e, "src/x.rs");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(e.status, "not in a block of code");
    // In the block, every line of it goes to the file.
    keys(&mut e, &["Down", "Down", "Down", "Alt+X"]);
    typing(&mut e, "tangle-to");
    keys(&mut e, &["Enter"]);
    typing(&mut e, "src/x.rs");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(source(&e), "a\n<pre lang=\"rust\" tangle=\"src/x.rs\">\nlet x = 1;\nlet y = 2;\n</pre>\nb\n");
    assert_eq!(e.status, "the block is tangled to src/x.rs");
    assert!(matches!(e.view().blocks[2].kind, BlockKind::Pre { tangle, .. } if &*tangle.get() == "src/x.rs"));
    // The files offered: those of the document, then none (then those of
    // the directory tangled in).
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "tangle-to");
    keys(&mut e, &["Enter"]);
    let offered: Vec<String> = e.prompt.as_ref().unwrap().matches.iter().map(|m| m.text.clone()).collect();
    assert_eq!(offered[..2], ["src/x.rs", "no"]);
    keys(&mut e, &["Escape"]);
    // Lines added to the block go to its file; making a line code keeps it.
    keys(&mut e, &["End", "Enter"]);
    typing(&mut e, "z");
    assert!(source(&e).contains("tangle=\"src/x.rs\">\nlet x = 1;\nlet y = 2;\nz\n</pre>"), "{}", source(&e));
    e.run(&Action::MakeBlock("rust".into()), &NoLayout);
    assert!(source(&e).contains("tangle=\"src/x.rs\">\nlet x = 1;\nlet y = 2;\nz\n</pre>"), "{}", source(&e));
    // Undone, the block names no file again.
    keys(&mut e, &["Ctrl+Z", "Ctrl+Z", "Ctrl+Z"]);
    assert_eq!(source(&e), "a\n<pre lang=\"rust\">\nlet x = 1;\nlet y = 2;\n</pre>\nb\n");
}

#[test]
fn documents_set_the_defaults_of_their_blocks_of_code() {
    let mut e = editor("Intro\n");
    let run = |e: &mut Editor, command: &str| {
        keys(e, &["Alt+X"]);
        typing(e, command);
        keys(e, &["Ctrl+Enter"]);
    };
    run(&mut e, "default-language");
    assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Default language: "));
    typing(&mut e, "rust");
    keys(&mut e, &["Enter"]);
    assert_eq!((e.doc.meta("lang"), e.status.as_str()), (Some("rust"), "the default language is rust"));
    assert!(e.modified());
    run(&mut e, "default-tangle-to");
    assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Default tangle to: "));
    typing(&mut e, "src/main.rs");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(e.doc.meta("tangle"), Some("src/main.rs"));
    assert_eq!(e.status, "blocks of code are tangled to src/main.rs by default");
    // A block started by name offers the default language, chosen.
    keys(&mut e, &["Ctrl+End"]);
    typing(&mut e, "\\block");
    keys(&mut e, &["Tab"]);
    assert_eq!(e.prompt.as_ref().and_then(|p| p.choice()), Some("rust"));
    keys(&mut e, &["Enter"]);
    assert_eq!(source(&e), "Intro\n<pre lang=\"rust\">\n\n</pre>\n");
    // Offered first when setting it again; answered empty, as typed, there is none.
    run(&mut e, "default-language");
    assert_eq!(e.prompt.as_ref().and_then(|p| p.choice()), Some("rust"));
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!((e.doc.meta("lang"), e.status.as_str()), (None, "no default language"));
    run(&mut e, "default-tangle-to");
    assert_eq!(e.prompt.as_ref().and_then(|p| p.choice()), Some("src/main.rs"));
    typing(&mut e, "no");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!((e.doc.meta("tangle"), e.status.as_str()), (None, "blocks of code are not tangled by default"));
    // The directory relative files are in.
    run(&mut e, "tangle-dir");
    assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Tangle directory: "));
    typing(&mut e, "~/src/calc");
    keys(&mut e, &["Enter"]);
    assert_eq!((e.doc.meta("tangle-dir"), e.status.as_str()), (Some("~/src/calc"), "blocks of code are tangled in ~/src/calc"));
    run(&mut e, "tangle-dir");
    assert_eq!(e.prompt.as_ref().and_then(|p| p.choice()), Some("~/src/calc"));
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!((e.doc.meta("tangle-dir"), e.status.as_str()), (None, "blocks of code are tangled next to the document"));
}

#[test]
fn the_source_shows_the_metadata() {
    let mut e = editor("<meta creation=\"2026\"/>\na <b>b</b>\n");
    assert!(!e.modified());
    keys(&mut e, &["Right", "Ctrl+E"]);
    // The metadata line first, the cursor after it, where it was.
    let meta = "<meta creation=\"2026\"/>\n";
    assert_eq!(e.source.as_ref().unwrap().buffer, format!("{meta}a <b>b</b>\n"));
    assert_eq!(e.cursor(), Some(Pos::Source(meta.len() + 1)));
    // Editing it edits the metadata: a change of the document.
    keys(&mut e, &["Ctrl+Home"]);
    for _ in 0..5 {
        keys(&mut e, &["Right"]);
    }
    typing(&mut e, " lang=\"rust\"");
    assert_eq!(e.doc.meta("lang"), Some("rust"));
    assert_eq!(e.doc.text.text, "a b\n");
    assert!(e.modified());
    // Closed from the metadata line, the cursor goes to the start of the text.
    keys(&mut e, &["Ctrl+E"]);
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(0, 0))));
    assert_eq!(e.doc.source(), "<meta lang=\"rust\" creation=\"2026\"/>\na <b>b</b>\n");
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
    // Before a title, Backspace deletes nothing: what is before it is
    // another line. Delete deletes from the title.
    let mut e = editor("ab\n<h1>T</h1>\n");
    keys(&mut e, &["Down", "Home"]);
    assert!(matches!(e.cursor(), Some(Pos::Before(_))), "{:?}", e.cursor());
    keys(&mut e, &["Backspace"]);
    assert_eq!(source(&e), "ab\n<h1>T</h1>\n");
    assert!(matches!(e.cursor(), Some(Pos::Before(_))), "{:?}", e.cursor());
    keys(&mut e, &["Delete"]);
    assert_eq!(source(&e), "ab\n<h1></h1>\n");
}

#[test]
fn blocks_of_code_are_verbatim_lines() {
    let src = "a\n<pre lang=\"rust\">\nlet x = 1;\n</pre>\nb\n";
    let mut e = editor(src);
    // A block of its own, between the text around it, with a gap before and after it.
    let kinds: Vec<BlockKind> = e.view().blocks.iter().map(|b| b.kind).collect();
    assert_eq!(kinds.len(), 6);
    assert_eq!((kinds[1], kinds[3]), (BlockKind::Gap, BlockKind::Gap));
    // The text ends with a line break: an empty paragraph after "b".
    assert_eq!((kinds[4], kinds[5]), (BlockKind::Paragraph, BlockKind::Paragraph));
    assert!(matches!(kinds[2], BlockKind::Pre { lang, .. } if &*lang.get() == "rust"));
    assert_eq!(e.view().plain(), "a\nlet x = 1;\nb\n");
    // Typing in it: markers and backslashes are only text.
    keys(&mut e, &["Down", "Down", "End"]);
    typing(&mut e, " // *x* \\bold");
    assert!(e.suggestions().is_empty());
    // Tab indents to the next level: two columns a level, without a
    // `.editorconfig` saying otherwise.
    keys(&mut e, &["Tab"]);
    assert_eq!(source(&e), "a\n<pre lang=\"rust\">\nlet x = 1; // *x* \\bold \n</pre>\nb\n");
    // Enter always goes on in the block, empty lines too.
    let mut e = editor(src);
    keys(&mut e, &["Down", "Down", "End"]);
    typing(&mut e, "\n\n\nlet y = 2;\n");
    assert_eq!(source(&e), "a\n<pre lang=\"rust\">\nlet x = 1;\n\n\nlet y = 2;\n\n</pre>\nb\n");
    // The place after it is outside of it: typing there is text.
    keys(&mut e, &["Down"]);
    let end = e.doc.text.text.find("\nb").unwrap();
    assert_eq!(e.cursor(), Some(Pos::After(end)));
    typing(&mut e, "after");
    assert_eq!(source(&e), "a\n<pre lang=\"rust\">\nlet x = 1;\n\n\nlet y = 2;\n\n</pre>\nafter\nb\n");
    // Enter there starts an empty line after the block, the cursor on it.
    let mut e = editor(src);
    keys(&mut e, &["Down", "Down", "Down", "Enter"]);
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(13, 0))));
    assert_eq!(source(&e), "a\n<pre lang=\"rust\">\nlet x = 1;\n</pre>\n\nb\n");
    // So is the place before it.
    let mut e = editor(src);
    keys(&mut e, &["Down"]);
    assert_eq!(e.cursor(), Some(Pos::Before(2)));
    typing(&mut e, "intro");
    assert_eq!(source(&e), "a\nintro\n<pre lang=\"rust\">\nlet x = 1;\n</pre>\nb\n");
    // Left and right go through them: before the block, its text, after it.
    let mut e = editor(src);
    keys(&mut e, &["Down", "Down", "End", "Right"]);
    assert_eq!(e.cursor(), Some(Pos::After(12)));
    keys(&mut e, &["Right"]);
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(13, 0))));
    keys(&mut e, &["Left", "Left"]);
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(12, 0))));
    keys(&mut e, &["Home", "Left"]);
    assert_eq!(e.cursor(), Some(Pos::Before(2)));
    keys(&mut e, &["Left"]);
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(1, 0))));
    // After the block, Delete deletes nothing (what is after it is another
    // line), and Backspace the end of the block. Before it, Backspace
    // deletes nothing, and Delete the start of the block.
    let mut e = editor("a\n<pre>\nxy\n</pre>\nb\n");
    keys(&mut e, &["Down", "Down", "End", "Right", "Delete"]);
    assert_eq!(source(&e), "a\n<pre>\nxy\n</pre>\nb\n");
    assert_eq!(e.cursor(), Some(Pos::After(4)));
    keys(&mut e, &["Backspace"]);
    assert_eq!(source(&e), "a\n<pre>\nx\n</pre>\nb\n");
    keys(&mut e, &["Home", "Left", "Backspace"]);
    assert_eq!(e.cursor(), Some(Pos::Before(2)));
    assert_eq!(source(&e), "a\n<pre>\nx\n</pre>\nb\n");
    keys(&mut e, &["Delete"]);
    assert_eq!(source(&e), "a\n<pre>\n\n</pre>\nb\n");
    // Backspace at the start of a line of code joins it with the line
    // before; at the start of the block, the line is no longer code.
    let mut e = editor(src);
    keys(&mut e, &["Down", "Down", "Home"]);
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(2, 0))));
    typing(&mut e, "\n");
    assert!(source(&e).contains("<pre lang=\"rust\">\n\nlet x = 1;\n</pre>"), "{}", source(&e));
    keys(&mut e, &["Backspace"]);
    assert!(source(&e).contains("<pre lang=\"rust\">\nlet x = 1;\n</pre>"), "{}", source(&e));
    keys(&mut e, &["Backspace"]);
    assert_eq!(source(&e), "a\nlet x = 1;\nb\n");
    // A click in an empty block is in it, and Backspace makes its line
    // text; a click on the gap before it is before it.
    let mut e = editor("abc\n<pre>\n\n</pre>\n");
    assert!(e.pointer("Left", 1, 1, 0, &NoLayout));
    assert_eq!(e.cursor(), Some(Pos::Before(4)));
    assert!(e.pointer("Left", 1, 2, 0, &NoLayout));
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(4, 0))));
    keys(&mut e, &["Backspace"]);
    assert_eq!(source(&e), "abc\n");
    // Pasting several lines into code keeps them code, empty ones too.
    let mut e = editor(src);
    keys(&mut e, &["Down", "Down", "End"]);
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
    typing(&mut e, "sh\nls -la");
    // Down leaves the block: what is typed after it is text.
    keys(&mut e, &["Down"]);
    typing(&mut e, "Done.");
    assert_eq!(source(&e), "Run:\n<pre lang=\"sh\">\nls -la\n</pre>\nDone.");
    // \block only alone on its line.
    let mut e = Editor::from_source("").unwrap();
    typing(&mut e, "x \\block");
    assert!(e.suggestions().iter().all(|s| s.name != "block"));
}

#[test]
fn verses_are_scanned_by_hand_as_typed() {
    let mut e = manual("");
    typing(&mut e, "\\verse");
    keys(&mut e, &["Tab"]);
    // `.` separates syllables and `'` stresses the one being typed (a
    // space after a separator adds none).
    typing(&mut e, "'As. 'ar.mas. 'e. os. ba.'rões. as.si.na.'la.dos");
    assert_eq!(source(&e), "<verse>\nˈAs‧ˈ ar‧mas‧ˈ e‧ os‧ ba‧ˈrões‧ as‧si‧na‧ˈla‧dos\n</verse>\n");
    // Its syllables show apart, the letters of the stressed ones as such,
    // and the line counts its syllables up to the last stressed one.
    let verse = e.view().blocks.iter().find(|b| b.kind == BlockKind::Verse { quote: false }).unwrap().clone();
    assert_eq!(verse.text(), "As\u{b7} ar\u{b7}mas\u{b7} e\u{b7} os\u{b7} ba\u{b7}rões\u{b7} as\u{b7}si\u{b7}na\u{b7}la\u{b7}dos");
    let stressed: Vec<&str> = verse.runs.iter().filter(|r| r.style.stress).map(|r| r.text.as_str()).collect();
    assert_eq!(stressed, ["As", "ar", "e", "rões", "la"]);
    assert_eq!(verse.counts, [(verse.len, 11)]);
    // Not its punctuation.
    let e = manual("<verse>\nˈ«ar!»‧x\n</verse>\n");
    let runs: Vec<(&str, bool)> = e.view().blocks[1].runs.iter().map(|r| (r.text.as_str(), r.style.stress)).collect();
    assert_eq!(runs, [("«", false), ("ar", true), ("!»", false), ("\u{b7}", false), ("x", false)]);
    // A line not scanned has no count.
    let e = manual("<verse>\nAs armas\n</verse>\n");
    assert!(e.view().blocks.iter().all(|b| b.counts.is_empty()));
}

#[test]
fn verses_are_scanned_automatically_as_typed() {
    let mut e = Editor::from_source("").unwrap();
    typing(&mut e, "\\verse");
    keys(&mut e, &["Tab"]);
    typing(&mut e, "As armas e os barões assinalados");
    // Words are not joined: e‧ os is two syllables.
    assert_eq!(source(&e), "<verse>\nAs‧ˈ ar‧mas‧ e‧ os‧ ba‧ˈrões‧ as‧si‧na‧ˈla‧dos\n</verse>\n");
    let verse = e.view().blocks.iter().find(|b| b.kind == BlockKind::Verse { quote: false }).unwrap().clone();
    assert_eq!(verse.counts, [(verse.len, 11)]);
    // What is typed and its scansion undo together.
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(source(&e), "<verse>\n\n</verse>\n");
    // Joined by hand (a synalepha), they stay joined as the line goes on.
    typing(&mut e, "As armas e os");
    keys(&mut e, &["Alt+Backspace"]);
    typing(&mut e, " barões assinalados");
    assert_eq!(source(&e), "<verse>\nAs‧ˈ ar‧mas‧ e os‧ ba‧ˈrões‧ as‧si‧na‧ˈla‧dos\n</verse>\n");
    let verse = e.view().blocks.iter().find(|b| b.kind == BlockKind::Verse { quote: false }).unwrap().clone();
    assert_eq!(verse.counts, [(verse.len, 10)]);
    // Over each syllable that counts, its place in the line: from its
    // first letter to its last.
    let chars: Vec<char> = verse.text().chars().collect();
    let numbered: Vec<(String, usize)> = verse.syllables.iter().map(|&(a, b, n)| (chars[a..b].iter().collect(), n)).collect();
    let want = ["As", "ar", "mas", "e os", "ba", "rões", "as", "si", "na", "la"];
    assert_eq!(numbered, want.iter().enumerate().map(|(i, s)| (s.to_string(), i + 1)).collect::<Vec<_>>());
    // What is scanned by hand stays as the line goes on: a separator typed
    // (sa‧u‧da‧de), a syllable joined (ain‧da).
    let mut e = editor("<verse>\n\n</verse>\n");
    keys(&mut e, &["Right"]);
    typing(&mut e, "saudade");
    assert_eq!(source(&e), "<verse>\nsau‧ˈda‧de\n</verse>\n");
    keys(&mut e, &["Home", "Right", "Right"]);
    typing(&mut e, ".");
    keys(&mut e, &["End"]);
    typing(&mut e, "s ainda");
    assert_eq!(source(&e), "<verse>\nsa‧u‧ˈda‧des‧ a‧ˈin‧da\n</verse>\n");
    keys(&mut e, &["Left", "Left", "Left", "Alt+Backspace", "End"]);
    typing(&mut e, " além");
    assert_eq!(source(&e), "<verse>\nsa‧u‧ˈda‧des‧ˈ ain‧da‧ a‧ˈlém\n</verse>\n");
    // A line that has no scansion is scanned whole once edited.
    let mut e = editor("<verse>\nAs armas\n</verse>\n");
    keys(&mut e, &["Right", "End"]);
    typing(&mut e, " e");
    assert_eq!(source(&e), "<verse>\nAs‧ˈ ar‧mas‧ e\n</verse>\n");
}

#[test]
fn verses_are_scanned_anew_and_by_hand_by_commands() {
    // scan-verse scans the verse anew, in place of what it had (undone as
    // one step), even scanned by hand only.
    let mut e = manual("<verse>\nsa‧u‧da‧de\nˈAs ar‧mas\n</verse>\nafter");
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "scan-verse\n");
    assert_eq!(source(&e), "<verse>\nsau‧ˈda‧de\nAs‧ˈ ar‧mas\n</verse>\nafter");
    assert_eq!(e.status, "the verse is scanned anew");
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(source(&e), "<verse>\nsa‧u‧da‧de\nˈAs ar‧mas\n</verse>\nafter");
    // Out of a verse, it does nothing.
    keys(&mut e, &["Ctrl+End", "Alt+X"]);
    typing(&mut e, "scan-verse\n");
    assert_eq!(e.status, "not in a verse");
    // toggle-auto-scansion tags the document manual_scansion: its verses
    // are scanned by hand only, a space breaking a syllable once scanned.
    let mut e = editor("<verse>\n\n</verse>\n");
    keys(&mut e, &["Right", "Alt+X"]);
    typing(&mut e, "toggle-auto-scansion\n");
    assert_eq!(e.doc.meta("tags"), Some("manual_scansion"));
    typing(&mut e, "sau.dade nos");
    assert_eq!(source(&e), "<verse>\nsau‧dade‧ nos\n</verse>\n");
    // Again, they are scanned as typed.
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "toggle-auto-scansion\n");
    assert_eq!((e.doc.meta("tags"), e.status.as_str()), (None, "verses are scanned as they are typed"));
}

#[test]
fn spaces_break_the_syllables_of_scanned_verses() {
    let mut e = manual("");
    typing(&mut e, "\\verse");
    keys(&mut e, &["Tab"]);
    // Until a line of the verse is scanned, a space is a space.
    typing(&mut e, "Canto  one\n");
    // Then it breaks the syllable, unless it has only spaces so far (after
    // a separator, at the start of a line) or ends there already.
    typing(&mut e, "  'As 'ar.mas 'e os ba.'rões as.si.na.'la.dos");
    let line = "ˈ  As‧ˈ ar‧mas‧ˈ e‧ os‧ ba‧ˈrões‧ as‧si‧na‧ˈla‧dos";
    assert_eq!(source(&e), format!("<verse>\nCanto  one\n{line}\n</verse>\n"));
    // A syllable across words is made by joining them: Backspace after
    // the separator between them (`e· os`: after its dot, the 16th place).
    keys(&mut e, &["Home"]);
    keys(&mut e, &vec!["Right"; 16]);
    keys(&mut e, &["Backspace"]);
    assert_eq!(source(&e), format!("<verse>\nCanto  one\n{}\n</verse>\n", line.replace("e‧ os", "e os")));
    let verse = e.view().blocks.iter().find(|b| b.kind == BlockKind::Verse { quote: false }).unwrap().clone();
    assert_eq!(verse.counts, [(verse.len, 10)]);
    // A space typed before a separator adds none.
    keys(&mut e, &["Right", "Right", "Right"]);
    typing(&mut e, " ");
    assert!(source(&e).contains("ˈ e os ‧ ba‧"), "{}", source(&e));
    // In code, a space is a space.
    keys(&mut e, &["End"]);
    typing(&mut e, " \\code");
    keys(&mut e, &["Tab"]);
    typing(&mut e, "a b");
    assert!(source(&e).contains("ˈla‧dos‧ <code>a b</code>\n"), "{}", source(&e));
}

#[test]
fn the_cursor_is_on_both_sides_of_a_separator_and_not_on_a_stress() {
    // ˈ is 2 bytes, ‧ is 3: "ˈab‧ˈcd" has places at 0 (before the
    // stress), 3, 4 (before the separator), 7 (after it), 10 and 11.
    let e = manual("<verse>\nˈab‧ˈcd\n</verse>\n");
    let places: Vec<(usize, usize)> = e
        .view()
        .stops
        .iter()
        .filter_map(|s| match s.pos {
            Pos::Text(a) => Some((a.offset, s.display)),
            _ => None,
        })
        .collect();
    assert_eq!(places, [(0, 0), (3, 1), (4, 2), (7, 3), (10, 4), (11, 5)]);
    // Backspace after a separator and Delete before it join two syllables,
    // stressed when either was.
    for (moves, key) in [(4, "Backspace"), (3, "Delete")] {
        for src in ["ˈab‧ˈcd", "ab‧ˈcd"] {
            let mut e = manual(&format!("<verse>\n{src}\n</verse>\n"));
            keys(&mut e, &vec!["Right"; moves]);
            keys(&mut e, &[key]);
            assert_eq!(source(&e), "<verse>\nˈabcd\n</verse>\n", "{key} in {src}");
            // Typing goes on where the separator was.
            typing(&mut e, "x");
            assert_eq!(source(&e), "<verse>\nˈabxcd\n</verse>\n", "{key} in {src}");
        }
    }
    // Delete before a stressed syllable deletes its first letter.
    let mut e = manual("<verse>\nˈab‧ˈcd\n</verse>\n");
    keys(&mut e, &["Right", "Right", "Right", "Right", "Delete"]);
    assert_eq!(source(&e), "<verse>\nˈab‧ˈd\n</verse>\n");
    // Typed at the start of a stressed syllable, text is in it.
    typing(&mut e, "c");
    assert_eq!(source(&e), "<verse>\nˈab‧ˈcd\n</verse>\n");
}

#[test]
fn stresses_toggle_and_backslashes_type_as_it_is() {
    let mut e = manual("<verse>\nˈab‧ˈcd\n</verse>\n");
    keys(&mut e, &["Right", "End", "Left"]);
    // `'` in a stressed syllable unstresses it, and stresses it again.
    typing(&mut e, "'");
    assert_eq!(source(&e), "<verse>\nˈab‧cd\n</verse>\n");
    typing(&mut e, "'x");
    assert_eq!(source(&e), "<verse>\nˈab‧ˈcxd\n</verse>\n");
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(source(&e), "<verse>\nˈab‧ˈcd\n</verse>\n");
    // After a backslash, `.` and `'` are typed as they are; `[` always is.
    let mut e = manual("");
    typing(&mut e, "\\verse");
    keys(&mut e, &["Tab"]);
    typing(&mut e, "d\\'á.gua [e] ar.te\\.");
    assert_eq!(source(&e), "<verse>\nd'á‧gua‧ [e]‧ ar‧te.\n</verse>\n");
    // Outside a verse, and in code in one, they are characters.
    let mut e = manual("");
    typing(&mut e, "a.b'c\n\\verse");
    keys(&mut e, &["Tab"]);
    typing(&mut e, "\\code");
    keys(&mut e, &["Tab"]);
    typing(&mut e, "x.y'z");
    assert_eq!(source(&e), "a.b'c\n<verse>\n<code>x.y'z</code>\n</verse>\n");
}

#[test]
fn syllables_are_gone_through_and_joined_by_keys() {
    // ˈ 0, ‧ 4, ˈ 7, ‧ 12, m 15; next line: b 19, ‧ 21, ˈ 24, its end 31.
    let mut e = editor("<verse>\nˈAs‧ˈ ar‧mas\nba‧ˈrões\n</verse>\nafter");
    let at = |e: &Editor| match e.cursor() {
        Some(Pos::Text(a)) => a.offset,
        p => panic!("{p:?}"),
    };
    keys(&mut e, &["Right"]);
    // Alt+. goes to the start of the next syllable, through the lines of
    // the verse, and at its end, stays there.
    let mut seen = vec![];
    for _ in 0..6 {
        keys(&mut e, &["Alt+Period"]);
        seen.push(at(&e));
    }
    assert_eq!(seen, [7, 15, 19, 24, 31, 31]);
    // Alt+, to the start of the syllable, then of the one before.
    keys(&mut e, &["Left"]);
    let mut seen = vec![];
    for _ in 0..4 {
        keys(&mut e, &["Alt+Comma"]);
        seen.push(at(&e));
    }
    assert_eq!(seen, [24, 19, 15, 7]);
    // With Shift, they select.
    keys(&mut e, &["Alt+Shift+Period", "Alt+Shift+Period"]);
    assert_eq!(e.selected_text(), "ˈ ar‧mas\n");
    // Alt+Backspace joins the syllable with the one before (stressed when
    // either was), the cursor where the separator was.
    keys(&mut e, &["Alt+Period", "Right", "Alt+Backspace"]);
    assert_eq!(source(&e), "<verse>\nˈAs‧ˈ ar‧mas\nˈbarões\n</verse>\nafter");
    assert_eq!(at(&e), 24);
    // Not past the start of its line.
    keys(&mut e, &["Alt+Backspace"]);
    assert_eq!(source(&e), "<verse>\nˈAs‧ˈ ar‧mas\nˈbarões\n</verse>\nafter");
    // By its name too.
    keys(&mut e, &["Up", "End", "Alt+X"]);
    typing(&mut e, "join-syllables\n");
    assert_eq!(source(&e), "<verse>\nˈAs‧ˈ armas\nˈbarões\n</verse>\nafter");
    // Out of a verse, they do nothing.
    keys(&mut e, &["Ctrl+End", "Left", "Alt+Comma"]);
    assert_eq!(at(&e), 30);
    keys(&mut e, &["Alt+Period", "Alt+Backspace"]);
    assert_eq!((source(&e).ends_with("after"), at(&e)), (true, 30));
}

#[test]
fn verses_break_their_lines_as_typed() {
    let mut e = manual("");
    typing(&mut e, "Poem:\n\\verse");
    keys(&mut e, &["Tab"]);
    // Enter goes on in the verse, empty lines too.
    typing(&mut e, "one\ntwo\n\nthree");
    keys(&mut e, &["Down"]);
    typing(&mut e, "End.");
    assert_eq!(source(&e), "Poem:\n<verse>\none\ntwo\n\nthree\n</verse>\nEnd.");
    // One block of its lines, with a gap before and after it.
    let blocks: Vec<(BlockKind, String)> = e.view().blocks.iter().map(|b| (b.kind, b.text())).collect();
    let gap = (BlockKind::Gap, String::new());
    assert_eq!(blocks[1..4], [gap.clone(), (BlockKind::Verse { quote: false }, "one\ntwo\n\nthree".into()), gap]);
    // Its text is text: spans start in it.
    keys(&mut e, &["Ctrl+Home", "Down", "Down", "Down", "End"]);
    typing(&mut e, " \\bold");
    keys(&mut e, &["Tab"]);
    typing(&mut e, "too");
    assert!(source(&e).contains("<verse>\none\ntwo <b>too</b>\n"), "{}", source(&e));
    // Backspace at the start of a line joins it with the one before; at
    // the start of the verse, the line is text again.
    keys(&mut e, &["Home", "Backspace"]);
    assert!(source(&e).contains("<verse>\nonetwo <b>too</b>\n\nthree\n</verse>"), "{}", source(&e));
    keys(&mut e, &["Home", "Backspace"]);
    assert_eq!(source(&e), "Poem:\nonetwo <b>too</b>\n<verse>\n\nthree\n</verse>\nEnd.");
    // Between a title and a verse, Backspace deletes nothing.
    let mut e = manual("<h1>Title</h1>\n<verse>\nv\n</verse>\n");
    keys(&mut e, &["Down"]);
    assert!(matches!(e.cursor(), Some(Pos::Before(6))), "{:?}", e.cursor());
    keys(&mut e, &["Backspace", "Backspace"]);
    assert_eq!(source(&e), "<h1>Title</h1>\n<verse>\nv\n</verse>\n");
    // \verse only alone on its line.
    let mut e = manual("");
    typing(&mut e, "x \\verse");
    assert!(e.suggestions().iter().all(|s| s.name != "verse"));
}

#[test]
fn quotes_hold_paragraphs_and_verses_as_typed() {
    let mut e = manual("");
    typing(&mut e, "He said:\n\\quote");
    keys(&mut e, &["Tab"]);
    // Enter goes on in the quote, each line a paragraph of it; \verse at
    // the start of one makes it a verse in the quote.
    typing(&mut e, "One.\nTwo.\n\\verse");
    keys(&mut e, &["Tab"]);
    typing(&mut e, "one\ntwo");
    keys(&mut e, &["Down"]);
    typing(&mut e, "End.");
    assert_eq!(source(&e), "He said:\n<quote>\nOne.\nTwo.\n<verse>\none\ntwo\n</verse>\n</quote>\nEnd.");
    // Its paragraphs and its verse are blocks of their own, between the
    // two gaps of the quote.
    let blocks: Vec<(BlockKind, String)> = e.view().blocks.iter().map(|b| (b.kind, b.text())).collect();
    let gap = (BlockKind::Gap, String::new());
    assert_eq!(
        blocks[1..6],
        [gap.clone(), (BlockKind::Quote, "One.".into()), (BlockKind::Quote, "Two.".into()), (BlockKind::Verse { quote: true }, "one\ntwo".into()), gap]
    );
    let to = |e: &mut Editor, s: &str| {
        let o = e.doc.text.text.find(s).unwrap();
        e.run(&Action::Move(Motion::To(Pos::Text(At::new(o, 0)))), &NoLayout);
    };
    // Backspace at the start of the verse makes the line a paragraph of the
    // quote, and at the start of that, joins it with the one before.
    to(&mut e, "one");
    keys(&mut e, &["Backspace"]);
    assert_eq!(source(&e), "He said:\n<quote>\nOne.\nTwo.\none\n<verse>\ntwo\n</verse>\n</quote>\nEnd.");
    keys(&mut e, &["Backspace"]);
    assert_eq!(source(&e), "He said:\n<quote>\nOne.\nTwo.one\n<verse>\ntwo\n</verse>\n</quote>\nEnd.");
    // At the start of the quote, the line is text again.
    to(&mut e, "One.");
    keys(&mut e, &["Backspace"]);
    assert_eq!(source(&e), "He said:\nOne.\n<quote>\nTwo.one\n<verse>\ntwo\n</verse>\n</quote>\nEnd.");
    // Ctrl+U takes a verse out of the quote's verse, then out of the quote.
    to(&mut e, "two");
    keys(&mut e, &["Ctrl+U"]);
    assert_eq!(source(&e), "He said:\nOne.\n<quote>\nTwo.one\ntwo\n</quote>\nEnd.");
    keys(&mut e, &["Ctrl+U"]);
    assert_eq!(source(&e), "He said:\nOne.\n<quote>\nTwo.one\n</quote>\ntwo\nEnd.");
    // A verse in a quote is scanned as any, as typed.
    let mut e = manual("<quote>\n<verse>\nab\n</verse>\n</quote>\n");
    to(&mut e, "b");
    typing(&mut e, ".");
    keys(&mut e, &["Home"]);
    typing(&mut e, "'");
    assert_eq!(source(&e), "<quote>\n<verse>\nˈa‧b\n</verse>\n</quote>\n");
    let verse = e.view().blocks.iter().find(|b| b.kind == BlockKind::Verse { quote: true }).unwrap().clone();
    assert_eq!(verse.counts, [(verse.len, 1)]);
    // \quote only alone on its line, \verse in a quote only at the start
    // of its paragraph.
    let mut e = manual("");
    typing(&mut e, "x \\quote");
    assert!(e.suggestions().iter().all(|s| s.name != "quote"));
    let mut e = editor("<quote>\nx\n</quote>\n");
    keys(&mut e, &["End"]);
    typing(&mut e, " \\verse");
    assert!(e.suggestions().iter().all(|s| s.name != "verse"));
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

#[test]
fn page_keys_go_by_paragraphs() {
    let mut e = editor("One\n\nTwo two\n<h1>Title</h1>\n<pre>\na\nb\n\nc\n</pre>\nEnd");
    let at = |e: &Editor| match e.cursor() {
        Some(Pos::Text(a)) => a.offset,
        other => panic!("not in the text: {other:?}"),
    };
    assert_eq!(e.doc.text.text, "One\n\nTwo two\nTitle\na\nb\n\nc\nEnd");
    // The start of each paragraph with text, of the title's text (not the
    // place before it), of each run of code after an empty line; then the
    // end of the document.
    let mut seen = vec![];
    for _ in 0..6 {
        keys(&mut e, &["PageDown"]);
        seen.push(at(&e));
    }
    assert_eq!(seen, [5, 13, 19, 24, 26, 29]);
    keys(&mut e, &["PageDown"]);
    assert_eq!(at(&e), 29);
    // Back: to the start of the paragraph, then of the one before.
    keys(&mut e, &["PageUp"]);
    assert_eq!(at(&e), 26);
    keys(&mut e, &["PageUp"]);
    assert_eq!(at(&e), 24);
    keys(&mut e, &["Ctrl+Home", "PageUp"]);
    assert_eq!(at(&e), 0);
    // With Shift, they select.
    keys(&mut e, &["Right", "Shift+PageDown", "Shift+PageDown"]);
    let s = e.selections()[0];
    assert_eq!((s.anchor, s.head), (Pos::Text(At::new(1, 0)), Pos::Text(At::new(13, 0))), "{s:?}");
    // In a question asked, they do nothing.
    keys(&mut e, &["Alt+X", "PageDown", "PageUp"]);
    assert!(e.prompt.is_some() && e.selections()[0] == s);
}

#[test]
fn images_are_tagged_in_them_or_right_after_them() {
    let mut e = editor("me <img src=\"me.png\" alt=\"Me\"/> x");
    let offered = |e: &Editor| -> Vec<String> { e.prompt.as_ref().unwrap().matches.iter().map(|m| m.text.clone()).collect() };
    // In it, the command tags it.
    keys(&mut e, &["Right", "Right", "Right", "Right", "Alt+X"]);
    typing(&mut e, "tag");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(offered(&e), ["favicon", "hidden"]);
    typing(&mut e, "fav");
    keys(&mut e, &["Enter"]);
    assert_eq!(e.status, "the image is tagged favicon");
    assert_eq!(source(&e), "me <img src=\"me.png\" alt=\"Me\" tags=\"favicon\"/> x");
    assert_eq!(e.view().blocks[0].images, [(Name::new("me.png"), Name::new("favicon"))]);
    // \tag right after it, too.
    keys(&mut e, &["End", "Left", "Left"]);
    typing(&mut e, "\\tag");
    keys(&mut e, &["Tab"]);
    assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Tag: "));
    typing(&mut e, "hidden");
    keys(&mut e, &["Enter"]);
    assert_eq!(e.status, "the image is tagged hidden");
    assert_eq!(source(&e), "me <img src=\"me.png\" alt=\"Me\" tags=\"favicon hidden\"/> x");
    // Away from it, the document.
    keys(&mut e, &["Home"]);
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "tag");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(offered(&e), ["no_date", "hidden", "read_only", "manual_scansion"]);
}

#[test]
fn tags_are_given_to_the_title_the_block_of_code_or_the_document() {
    let mut e = editor("<h2>Nav</h2>\nx\n<pre lang=\"html\">\n<hr>\n</pre>\n");
    let offered = |e: &Editor| -> Vec<String> { e.prompt.as_ref().unwrap().matches.iter().map(|m| m.text.clone()).collect() };
    let tag = |e: &mut Editor| {
        keys(e, &["Alt+X"]);
        typing(e, "tag");
        keys(e, &["Ctrl+Enter"]);
        assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Tag: "));
    };
    // In a title, \tag offers the tags meaning something on a title.
    keys(&mut e, &["End"]);
    typing(&mut e, "\\tag");
    keys(&mut e, &["Tab"]);
    assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Tag: "));
    assert_eq!(offered(&e), ["sidebar", "footer", "hidden"]);
    typing(&mut e, "side");
    keys(&mut e, &["Enter"]);
    assert_eq!(e.status, "the title is tagged sidebar");
    assert!(source(&e).starts_with("<h2 tags=\"sidebar\">Nav</h2>\nx\n"), "{}", source(&e));
    // A tag it has, answered again, is taken away.
    tag(&mut e);
    let p = e.prompt.as_ref().unwrap();
    assert!(p.matches[0].detail.as_deref().is_some_and(|d| d.ends_with("(tagged: untag)")), "{:?}", p.matches);
    typing(&mut e, "sidebar");
    keys(&mut e, &["Enter"]);
    assert_eq!(e.status, "the title is no longer tagged sidebar");
    assert!(source(&e).starts_with("<h2>Nav</h2>"));
    // In (or right after) a block of code, the block: all its lines.
    keys(&mut e, &["Ctrl+End"]);
    tag(&mut e);
    assert_eq!(offered(&e), ["raw", "hidden"]);
    keys(&mut e, &["Enter"]);
    assert_eq!(e.status, "the block of code is tagged raw");
    assert!(source(&e).ends_with("<pre lang=\"html\" tags=\"raw\">\n&lt;hr&gt;\n</pre>\n"), "{}", source(&e));
    // Elsewhere, the document; any word, typed as it is.
    keys(&mut e, &["Ctrl+End", "PageUp", "PageUp"]);
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(4, 0))));
    tag(&mut e);
    assert_eq!(offered(&e), ["no_date", "hidden", "read_only", "manual_scansion"]);
    keys(&mut e, &["Enter"]);
    assert_eq!(e.status, "the document is tagged no_date");
    tag(&mut e);
    typing(&mut e, "mine");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(e.doc.meta("tags"), Some("no_date mine"));
    tag(&mut e);
    typing(&mut e, "two words");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(e.status, "a tag is one word");
    assert_eq!(e.doc.meta("tags"), Some("no_date mine"));
}

/// The labels of the menu of the last right click, by group.
fn menu(e: &Editor) -> Vec<Vec<&'static str>> {
    e.menu.as_ref().expect("a menu").iter().map(|g| g.iter().map(|i| i.label).collect()).collect()
}

/// Runs the item of the menu of the last right click that says `label`.
fn choose(e: &mut Editor, label: &str) {
    let menu = e.menu.take().expect("a menu");
    let item = menu.into_iter().flatten().find(|i| i.label == label).unwrap_or_else(|| panic!("no item {label}"));
    e.run(&item.action, &NoLayout);
}

/// Where `text` starts in block `block` of the view (a character index).
fn at(e: &Editor, block: usize, text: &str) -> usize {
    let t = e.view().blocks[block].text();
    t[..t.find(text).unwrap_or_else(|| panic!("no {text} in {t}"))].chars().count()
}

#[test]
fn right_clicks_offer_what_can_be_done_with_what_is_clicked() {
    let src = "Some <b>bold</b> and a <a href=\"notes#x\">link</a>.\n<h2>A title</h2>\n<ul>\n<li><input type=\"checkbox\"/> a task</li>\n</ul>\n";
    // On bold text: the cursor goes in it, and it can be made plain (by its key too).
    let mut e = editor(src);
    assert!(e.pointer("Right", 1, 0, at(&e, 0, "bold") + 1, &NoLayout));
    assert_eq!(menu(&e), [vec!["Paste", "Select All"], vec!["Remove Bold", "Add Anchor…"], vec!["Copy Link Here"]]);
    let remove = e.menu.as_ref().unwrap()[1][0].clone();
    assert_eq!((remove.action, remove.key), (Action::Unwrap, Some("Ctrl+U")));
    choose(&mut e, "Remove Bold");
    assert!(source(&e).starts_with("Some bold and"), "{}", source(&e));
    // On a link, even on its first character: where it goes.
    let mut e = editor(src);
    assert!(e.pointer("Right", 1, 0, at(&e, 0, "link"), &NoLayout));
    assert_eq!(menu(&e)[0], ["Follow Link", "Follow Link in New Window", "Copy Link Target"]);
    assert_eq!(menu(&e)[2], ["Remove Link", "Add Anchor…"]);
    choose(&mut e, "Copy Link Target");
    assert_eq!((e.clipboard.as_str(), e.copied), ("notes#x", true));
    // On a title: a link to it, its tags.
    let mut e = editor(src);
    assert!(e.pointer("Right", 1, 1, 2, &NoLayout));
    assert_eq!(menu(&e)[0], ["Copy Link to Title", "Tag Title…", "Fold Section"]);
    assert_eq!(menu(&e)[2], ["Make Plain Paragraph", "Add Anchor…"]);
    choose(&mut e, "Copy Link to Title");
    assert_eq!(e.clipboard, "#a-title");
    // On a checklist item: checking it.
    let mut e = editor(src);
    assert!(e.pointer("Right", 1, 2, at(&e, 2, "task"), &NoLayout));
    assert_eq!(menu(&e)[0], ["Check", "Fold Section"]);
    choose(&mut e, "Check");
    assert!(source(&e).contains("<input type=\"checkbox\" checked/> a task"), "{}", source(&e));
    // Beside the text, between two blocks: as on the nearest, a place.
    let mut e = editor(src);
    assert!(e.pointer_near("Right", 1, 0, 0, &NoLayout));
    assert_eq!(menu(&e)[0], ["Paste", "Select All"]);
}

#[test]
fn right_clicks_on_blocks_of_code_and_images() {
    let mut e = editor("x\n<pre lang=\"sh\">\nls\n</pre>\n");
    let pre = e.view().blocks.iter().position(|b| matches!(b.kind, BlockKind::Pre { .. })).unwrap();
    assert!(e.pointer("Right", 1, pre, 1, &NoLayout));
    // Code has no anchors; a block of shell runs.
    assert_eq!(
        menu(&e),
        [
            vec!["Run Block", "Tangle Block To…", "Tag Block…", "Tangle", "Select Node"],
            vec!["Paste", "Select All"],
            vec!["Make Plain Paragraph"],
            vec!["Copy Link Here"]
        ]
    );
    assert_eq!(e.menu.as_ref().unwrap()[0][0].key, Some("Ctrl+Shift+Enter"));
    choose(&mut e, "Tag Block…");
    assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Tag: "));
    // While a line is asked for, no menu.
    assert!(!e.pointer("Right", 1, pre, 1, &NoLayout));
    assert!(e.menu.is_none());
    // Code of another language does not; one with templates wraps in them.
    let mut e = editor("x\n<pre lang=\"rust\">\nfn main() {}\n</pre>\n");
    let pre = e.view().blocks.iter().position(|b| matches!(b.kind, BlockKind::Pre { .. })).unwrap();
    assert!(e.pointer("Right", 1, pre, 1, &NoLayout));
    assert_eq!(menu(&e)[0], ["Tangle Block To…", "Tag Block…", "Tangle", "Select Node", "Wrap In…"]);
    // In a node that can be raised: raising it.
    let mut e = editor("x\n<pre lang=\"rust\">\nfn main() { f(x) }\n</pre>\n");
    let pre = e.view().blocks.iter().position(|b| matches!(b.kind, BlockKind::Pre { .. })).unwrap();
    assert!(e.pointer("Right", 1, pre, 15, &NoLayout));
    assert_eq!(menu(&e)[0], ["Tangle Block To…", "Tag Block…", "Tangle", "Select Node", "Raise", "Wrap In…"]);
    choose(&mut e, "Raise");
    assert_eq!(e.view().blocks[pre].text(), "fn main() { x }");
    // An image's picture, clicked: the image.
    let mut e = editor("A cat: <img src=\"pics/cat.png\" alt=\"Tom\"/>, and <img src=\"dog.png\"/>.");
    assert!(e.pointer_image("Right", 0, 1, &NoLayout));
    assert_eq!(menu(&e)[0], ["Copy Image Path", "Tag Image…"]);
    assert_eq!(menu(&e)[2], ["Remove Image"]);
    choose(&mut e, "Copy Image Path");
    assert_eq!(e.clipboard, "dog.png");
    assert!(!e.pointer_image("Left", 0, 0, &NoLayout));
    assert!(e.pointer_image("Right", 0, 0, &NoLayout));
    choose(&mut e, "Remove Image");
    assert_eq!(source(&e), "A cat: Tom, and <img src=\"dog.png\"/>.");
}

#[test]
fn right_clicks_on_the_selection_format_it() {
    let mut e = editor("hello big world");
    assert!(e.drag("Left", (0, 0), (0, 5), &NoLayout));
    // In the selection, it stays selected.
    assert!(e.pointer("Right", 1, 0, 2, &NoLayout));
    assert_eq!(e.selected_text(), "hello");
    assert_eq!(menu(&e), [vec!["Cut", "Copy", "Paste", "Select All"], vec!["Bold", "Italic", "Code", "Make Link…", "Make Image…"]]);
    choose(&mut e, "Bold");
    assert_eq!(source(&e), "<b>hello</b> big world");
    // Across the end of the bold: nothing would nest with it.
    let select = |e: &mut Editor, a: usize, b: usize| {
        let to = |o: usize| Motion::To(Pos::Text(At::new(o, 0)));
        e.run(&Action::Seq(vec![Action::Move(to(a)), Action::Extend(to(b))]), &NoLayout);
    };
    select(&mut e, 3, 15);
    assert_eq!(e.selected_text(), "lo big world");
    assert!(e.pointer("Right", 1, 0, at(&e, 0, "big"), &NoLayout));
    assert_eq!(menu(&e), [vec!["Cut", "Copy", "Paste", "Select All"]]);
    // In the bold, it is bold already.
    select(&mut e, 2, 3);
    e.run(&Action::MakeSpan(Markup::Bold), &NoLayout);
    assert_eq!(e.status, "only text of one line, not in code nor bold already, is made bold");
    // Code holds no bold: around it, the bold goes.
    keys(&mut e, &["Ctrl+A"]);
    e.run(&Action::MakeSpan(Markup::Code), &NoLayout);
    assert_eq!(source(&e), "<code>hello big world</code>");
    // Nothing selected: nothing made, and why.
    keys(&mut e, &["End"]);
    assert!(natasha_editor::keys::command("make-italic").is_some_and(|a| a == Action::MakeSpan(Markup::Italic)));
    e.run(&Action::MakeSpan(Markup::Italic), &NoLayout);
    assert_eq!(e.status, "select the text to make italic");
    // Elsewhere, the selection goes and the cursor is there.
    let mut e = editor("one two");
    assert!(e.drag("Left", (0, 0), (0, 3), &NoLayout));
    assert!(e.pointer("Right", 1, 0, 5, &NoLayout));
    assert_eq!(e.selected_text(), "");
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(5, 0))));
}

#[test]
fn right_clicks_outside_the_text_or_in_its_markup() {
    let mut e = editor("text\n<pre>\nx\n</pre>\n");
    assert!(e.pointer_outside("Right", 1, &NoLayout));
    assert!(e.selections().is_empty());
    assert_eq!(
        menu(&e),
        [
            vec!["New Document", "Open…", "Open Directory", "Rename…", "Save"],
            vec!["Tag Document…", "Tangle", "Export HTML…"],
            vec!["Show Outline and Backlinks", "Edit Markup"],
        ]
    );
    choose(&mut e, "Edit Markup");
    assert!(e.source.is_some());
    assert!(e.pointer("Right", 1, 0, 2, &NoLayout));
    assert_eq!(menu(&e), [vec!["Paste", "Select All"], vec!["Close Markup"]]);
    choose(&mut e, "Close Markup");
    assert!(e.source.is_none());
}

#[test]
fn suggestions_are_taken_by_a_click() {
    let mut e = Editor::from_source("").unwrap();
    typing(&mut e, "\\h");
    let names: Vec<&str> = e.suggestions().iter().map(|s| s.name).collect();
    assert_eq!(names[..2], ["h1", "h2"]);
    assert!(!e.pointer_suggestion("Left", names.len(), &NoLayout));
    assert!(e.pointer_suggestion("Left", 1, &NoLayout));
    assert!(matches!(e.view().blocks[0].kind, BlockKind::Line(Markup::Heading(2, _), _)), "{:?}", e.view().blocks[0].kind);
    assert!(e.suggestions().is_empty());
}

#[test]
fn titles_list_items_and_blocks_of_code_fold() {
    let src = "<h1>Notes</h1>\nintro\n<h2>Plan</h2>\nfirst\n<ul>\n<li>a\n  <ul>\n  <li>b</li>\n  </ul>\n</li>\n</ul>\n<pre lang=\"sh\">\nls\npwd\n</pre>\n<h2>Done</h2>\nend";
    let mut e = editor(src);
    let plain = |e: &Editor| e.view().plain();
    // A line holding others has a button; one holding nothing, none.
    let fold = |e: &Editor, text: &str| e.view().blocks.iter().find(|b| b.text().contains(text)).and_then(|b| b.fold.clone());
    assert!(fold(&e, "Plan").is_some_and(|f| !f.folded));
    assert!(fold(&e, "\u{2022} b").is_none() && fold(&e, "first").is_none());
    // Folding a section from inside it: its title shows, an ellipsis after it.
    e.run(&Action::Move(Motion::To(Pos::Text(At::new(src_offset(&e, "first") + 2, 0)))), &NoLayout);
    e.run(&Action::ToggleFold(None), &NoLayout);
    // (The cursor on it, its marker shows.)
    assert_eq!(plain(&e), "Notes\nintro\n#2 Plan \u{2026}\nDone\nend");
    assert!(source(&e).contains("<h2 folded>Plan</h2>"), "{}", source(&e));
    // The cursor went to the end of the title; Down passes what is hidden.
    let plan_end = src_offset(&e, "Plan") + 4;
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(plan_end, 0))));
    keys(&mut e, &["Down"]);
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(src_offset(&e, "Done") + 4, 0))));
    // It is undone as an edit, and done again.
    keys(&mut e, &["Ctrl+Z"]);
    assert!(plain(&e).contains("first"));
    keys(&mut e, &["Ctrl+Y"]);
    assert!(!plain(&e).contains("first"));
    // Clicking the ellipsis unfolds it.
    let block = e.view().blocks.iter().position(|b| b.text().starts_with("#2 Plan")).unwrap();
    assert!(e.pointer("Left", 1, block, "#2 Plan ".chars().count(), &NoLayout));
    assert!(plain(&e).contains("first"));
    // A list item folds its nested items; a block of code, its lines but the first.
    let a = src_offset(&e, "a\nb");
    e.run(&Action::ToggleFold(Some(a)), &NoLayout);
    let ls = src_offset(&e, "ls");
    e.run(&Action::ToggleFold(Some(ls)), &NoLayout);
    assert!(plain(&e).contains("\u{2022} a \u{2026}\nls \u{2026}\nDone"), "{}", plain(&e));
    // Read again, the document is as it was left, and unfolds whole.
    let mut e = editor(&source(&e));
    assert!(plain(&e).contains("\u{2022} a \u{2026}\nls \u{2026}\nDone"), "{}", plain(&e));
    assert!(source(&e).contains("<li folded>a") && source(&e).contains("<pre lang=\"sh\" folded>"), "{}", source(&e));
    assert!(e.run_command("unfold-all"));
    assert_eq!(source(&e), src);
    assert!(!e.run_command("unfold-all"));
    assert_eq!(e.status, "nothing folded");
}

#[test]
fn what_is_folded_opens_when_reached() {
    let src = "<h2>Plan</h2>\nfirst <a id=\"spot\"></a>step\n<h2>Done</h2>\nend";
    let folded = || {
        let mut e = editor(src);
        e.run(&Action::ToggleFold(Some(0)), &NoLayout);
        assert_eq!(e.view().plain(), "#2 Plan \u{2026}\nDone\nend");
        e
    };
    // A link to a place in it.
    let mut e = folded();
    e.run(&Action::Goto("#spot".into()), &NoLayout);
    assert_eq!(e.view().plain(), "Plan\nfirst \u{2693}spot step\nDone\nend");
    assert!(!source(&e).contains("folded"));
    // A line broken on the title: the new line is not hidden.
    let mut e = folded();
    keys(&mut e, &["End", "Enter"]);
    assert_eq!(source(&e), "<h2>Plan</h2>\n\nfirst <a id=\"spot\"></a>step\n<h2>Done</h2>\nend");
    // Deleting the line break after the title, or the one before the next
    // title, only unfolds it: what it would join shows first.
    let mut e = folded();
    keys(&mut e, &["End", "Delete"]);
    assert_eq!(source(&e), src);
    keys(&mut e, &["Delete"]);
    assert!(source(&e).starts_with("<h2>Planfirst"), "{}", source(&e));
    let mut e = editor("Plan\n<ul>\n<li folded>a\n  <ul>\n  <li>b</li>\n  </ul>\n</li>\n</ul>\nnext");
    e.run(&Action::Move(Motion::DocEnd), &NoLayout);
    keys(&mut e, &["Home", "Backspace"]);
    assert!(e.view().plain().contains("b\nnext"), "{}", e.view().plain());
    assert!(source(&e).ends_with("</ul>\nnext"));
    // Typing on the title is only typing.
    let mut e = folded();
    keys(&mut e, &["End"]);
    typing(&mut e, "s");
    assert_eq!(e.view().plain(), "#2 Plans \u{2026}\nDone\nend");
}

#[test]
fn right_clicks_fold_and_unfold() {
    let mut e = editor("<h2>Plan</h2>\nfirst\n<h2>Done</h2>\nend");
    assert!(e.pointer("Right", 1, 1, 2, &NoLayout));
    assert!(menu(&e)[0].contains(&"Fold Section"), "{:?}", menu(&e));
    choose(&mut e, "Fold Section");
    assert_eq!(e.view().plain(), "#2 Plan \u{2026}\nDone\nend");
    assert!(e.pointer("Right", 1, 0, 1, &NoLayout));
    assert!(menu(&e)[0].contains(&"Unfold Section"));
    assert!(e.pointer_outside("Right", 1, &NoLayout));
    assert!(menu(&e)[2].contains(&"Unfold All"));
    choose(&mut e, "Unfold All");
    assert_eq!(e.view().plain(), "Plan\nfirst\nDone\nend");
}

/// The byte offset of `text` in the document's text.
fn src_offset(e: &Editor, text: &str) -> usize {
    e.doc.text.text.find(text).unwrap_or_else(|| panic!("no {text}"))
}

trait RunCommand {
    fn run_command(&mut self, name: &str) -> bool;
}

impl RunCommand for Editor {
    /// Runs a command by its name, as `Alt+X` does: whether it did anything.
    fn run_command(&mut self, name: &str) -> bool {
        let before = (self.doc.body(), self.status.clone());
        self.status.clear();
        self.run(&natasha_editor::keys::command(name).expect("a command"), &NoLayout);
        self.doc.body() != before.0 || (self.status.is_empty() && before.1.is_empty())
    }
}

#[test]
fn read_only_documents_are_only_untagged() {
    let src = "<meta tags=\"no_date read_only\"/>\n<h2>Title</h2>\nsome text\n<ul>\n<li><input type=\"checkbox\"/> a task</li>\n</ul>\n";
    let mut e = editor(src);
    let body = source(&e);
    let refused = "the document is read-only (untag it read_only to edit it)";
    // Neither typed into, deleted from, pasted into nor formatted.
    keys(&mut e, &["Down", "End"]);
    typing(&mut e, "x");
    assert_eq!(e.status, refused);
    keys(&mut e, &["Backspace", "Ctrl+Shift+K", "Ctrl+U", "Ctrl+Space", "Tab"]);
    e.clipboard = "pasted".into();
    keys(&mut e, &["Ctrl+V", "Ctrl+X", "Ctrl+Z"]);
    e.run(&Action::ToggleFold(None), &NoLayout);
    e.run(&Action::ToggleCheck(Some(source(&e).len())), &NoLayout);
    e.run(&Action::SetDefaultLanguage("rust".into()), &NoLayout);
    assert_eq!(source(&e), body);
    assert_eq!(e.status, refused);
    assert_eq!(e.doc.meta("lang"), None);
    // But moved in, selected and copied from.
    keys(&mut e, &["Ctrl+L", "Ctrl+C"]);
    assert_eq!(e.clipboard, "some text");
    // Its markup shows, but is not edited either.
    keys(&mut e, &["Ctrl+E"]);
    assert!(e.source.is_some());
    typing(&mut e, "y");
    keys(&mut e, &["Ctrl+E"]);
    assert_eq!(source(&e), body);
    // Only read_only is offered to tag it with, wherever the cursor is
    // (on the title), and its only edit is untagging it.
    keys(&mut e, &["Ctrl+Home"]);
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "tag");
    keys(&mut e, &["Enter"]);
    let p = e.prompt.as_ref().expect("a tag asked for");
    assert_eq!(p.matches.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["read_only"]);
    typing(&mut e, "other");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(e.status, refused);
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "tag");
    keys(&mut e, &["Enter", "Enter"]);
    assert_eq!(e.status, "the document is no longer tagged read_only");
    assert_eq!(e.doc.meta("tags"), Some("no_date"));
    assert_eq!(source(&e), body);
    // Then it is edited as any other.
    keys(&mut e, &["Down", "End"]);
    typing(&mut e, "!");
    assert!(source(&e).contains("some text!"), "{}", source(&e));
    // Tagged again, it is read-only again.
    e.run(&Action::Tag("read_only".into()), &NoLayout);
    assert!(e.doc.read_only());
    typing(&mut e, "?");
    assert!(!source(&e).contains('?'));
}
