//! Blocks of code edited as code: highlighted in their language, and
//! indented as the `.editorconfig` files over their file say (the file they
//! are tangled to, or one of their language in the tangle directory).
//! `$NATASHA_HOME` stands for the home directory, a fresh one for this test
//! binary.

use std::path::PathBuf;
use std::sync::Once;

use natasha_doc::text::At;
use natasha_editor::{Action, BlockKind, CodeLook, Editor, Highlight, Motion, NoLayout, Pos};

fn home() -> PathBuf {
    static INIT: Once = Once::new();
    let dir = std::env::temp_dir().join(format!("natasha-code-{}", std::process::id()));
    INIT.call_once(|| {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: set once, before any test reads the environment.
        unsafe { std::env::set_var("NATASHA_HOME", &dir) };
    });
    dir
}

const EDITORCONFIG: &str = "root = true

[*.c]
indent_style = space
indent_size = 4

[*.go]
indent_style = tab

[*.rs]
max_line_length = 100
tab_width = 8
";

/// A document of a project (its directory `name`, holding the
/// `.editorconfig` above), its blocks tangled in `out`.
fn project(name: &str, body: &str) -> Editor {
    let dir = home().join(name);
    natasha_doc::files::write(&dir.join(".editorconfig"), EDITORCONFIG.as_bytes()).unwrap();
    let path = dir.join("doc.nat");
    natasha_doc::files::write(&path, format!("<meta tangle-dir=\"out\"/>\n{body}").as_bytes()).unwrap();
    Editor::open_or_new(&path).unwrap()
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

#[test]
fn tab_indents_as_the_editorconfig_of_the_file_says() {
    let mut e = project("tab", "<pre lang=\"c\" tangle=\"main.c\">\nint x;\n</pre>\n<pre lang=\"go\">\nx\n</pre>\n<pre lang=\"python\">\ny\n</pre>\ntext\n");
    // Tangled to `out/main.c`: four spaces a level.
    at(&mut e, "int", 0);
    keys(&mut e, &["Tab"]);
    assert_eq!(text(&e), "    int x;\nx\ny\ntext\n");
    // To the next level, from where the cursor is.
    at(&mut e, "x;", 0);
    keys(&mut e, &["Tab"]);
    assert_eq!(text(&e), "    int     x;\nx\ny\ntext\n");
    keys(&mut e, &["Ctrl+Z", "Ctrl+Z"]);
    assert_eq!(text(&e), "int x;\nx\ny\ntext\n");
    // Not tangled, of a language: as a file of it in the tangle directory (`out/block.go`).
    at(&mut e, "\nx\n", 1);
    keys(&mut e, &["Tab"]);
    assert_eq!(text(&e), "int x;\n\tx\ny\ntext\n");
    // Nothing said of Python: two spaces.
    at(&mut e, "y\n", 0);
    keys(&mut e, &["Tab"]);
    assert_eq!(text(&e), "int x;\n\tx\n  y\ntext\n");
    // Outside code, two spaces, as ever.
    at(&mut e, "text", 1);
    keys(&mut e, &["Tab"]);
    assert_eq!(text(&e), "int x;\n\tx\n  y\nt  ext\n");
}

#[test]
fn lines_selected_are_indented_and_dedented_together() {
    let mut e = project("lines", "<pre lang=\"c\" tangle=\"main.c\">\nint f() {\nreturn 1;\n\n}\n</pre>\nafter\n");
    select(&mut e, "int", "}");
    keys(&mut e, &["Tab"]);
    // Empty lines are left so.
    assert_eq!(text(&e), "    int f() {\n    return 1;\n\n    }\nafter\n");
    keys(&mut e, &["Tab"]);
    assert_eq!(text(&e), "        int f() {\n        return 1;\n\n        }\nafter\n");
    keys(&mut e, &["Shift+Tab"]);
    assert_eq!(text(&e), "    int f() {\n    return 1;\n\n    }\nafter\n");
    // Without a selection, the line of the cursor (what is left of a level, too).
    at(&mut e, "return", 0);
    keys(&mut e, &["Shift+Tab"]);
    assert_eq!(text(&e), "    int f() {\nreturn 1;\n\n    }\nafter\n");
    keys(&mut e, &["Shift+Tab"]);
    assert_eq!(text(&e), "    int f() {\nreturn 1;\n\n    }\nafter\n");
    // A selection ending at the start of a line leaves that line.
    let start = text(&e).find("    }").unwrap();
    at(&mut e, "    int", 0);
    e.run(&Action::Extend(Motion::To(Pos::Text(At::new(start, 0)))), &NoLayout);
    keys(&mut e, &["Shift+Tab"]);
    assert_eq!(text(&e), "int f() {\nreturn 1;\n\n    }\nafter\n");
    // Outside code, nothing.
    at(&mut e, "after", 0);
    keys(&mut e, &["Shift+Tab"]);
    assert_eq!(e.status, "not in a block of code");
    assert_eq!(text(&e), "int f() {\nreturn 1;\n\n    }\nafter\n");
    // A tab is a level.
    let mut e = project("lines-go", "<pre lang=\"go\">\n\t\tx\n</pre>\n");
    at(&mut e, "x", 0);
    keys(&mut e, &["Shift+Tab"]);
    assert_eq!(text(&e), "\tx");
}

#[test]
fn enter_keeps_the_indentation_of_the_line() {
    let mut e = project("enter", "<pre lang=\"c\" tangle=\"main.c\">\nint f() {\n    a();\n}\n</pre>\n  prose\n");
    at(&mut e, "a();", 4);
    typing(&mut e, "\nb();");
    assert_eq!(text(&e), "int f() {\n    a();\n    b();\n}\n  prose\n");
    // As far as the cursor: in the indentation, only what is before it.
    at(&mut e, "    b", 2);
    keys(&mut e, &["Enter"]);
    assert_eq!(text(&e), "int f() {\n    a();\n  \n    b();\n}\n  prose\n");
    // Undone as one.
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(text(&e), "int f() {\n    a();\n    b();\n}\n  prose\n");
    // In prose, a line is a paragraph: no indentation.
    at(&mut e, "prose", 5);
    typing(&mut e, "\nmore");
    assert_eq!(text(&e), "int f() {\n    a();\n    b();\n}\n  prose\nmore\n");
}

#[test]
fn backspace_deletes_a_level_of_spaces() {
    let mut e = project("backspace", "<pre lang=\"c\" tangle=\"main.c\">\n        x\n      y\nz  w\n</pre>\n<pre lang=\"go\">\n    v\n</pre>\n");
    at(&mut e, "x", 0);
    keys(&mut e, &["Backspace"]);
    assert_eq!(text(&e), "    x\n      y\nz  w\n    v");
    keys(&mut e, &["Backspace"]);
    assert_eq!(text(&e), "x\n      y\nz  w\n    v");
    // Back to the level before.
    at(&mut e, "y", 0);
    keys(&mut e, &["Backspace"]);
    assert_eq!(text(&e), "x\n    y\nz  w\n    v");
    // After text, a space at a time.
    at(&mut e, "w", 0);
    keys(&mut e, &["Backspace"]);
    assert_eq!(text(&e), "x\n    y\nz w\n    v");
    // Indented with tabs: a space at a time.
    at(&mut e, "v", 0);
    keys(&mut e, &["Backspace"]);
    assert_eq!(text(&e), "x\n    y\nz w\n   v");
}

#[test]
fn blocks_are_highlighted_in_their_language() {
    let mut e = project(
        "highlight",
        "<pre lang=\"rust\" tangle=\"src/main.rs\">\nfn main() { let s = \"hi\"; }\n</pre>\n<pre tangle=\"Cargo.toml\">\nname = \"x\"\n</pre>\n<pre lang=\"text\">\nfn\n</pre>\n",
    );
    let pre: Vec<_> = e.view().blocks.iter().filter(|b| matches!(b.kind, BlockKind::Pre { .. })).cloned().collect();
    assert_eq!(pre.len(), 3);
    let class = |i: usize, piece: &str| pre[i].runs.iter().find(|r| r.text == piece).map(|r| r.style.syntax);
    assert_eq!(class(0, "fn"), Some(Some(Highlight::Keyword)));
    assert_eq!(class(0, "\"hi\""), Some(Some(Highlight::String)));
    // No language, but its file's: TOML.
    assert_eq!(class(1, "\"x\""), Some(Some(Highlight::String)));
    // A language without a grammar: as it is.
    assert!(pre[2].runs.iter().all(|r| r.style.syntax.is_none()));
    // Shown as its `.editorconfig` says: tabs 8 columns wide, a ruler at 100.
    assert_eq!(pre[0].code, Some(CodeLook { tab_width: 8, ruler: Some(100) }));
    assert_eq!(pre[1].code, Some(CodeLook { tab_width: 4, ruler: None }));
    // The text is still the text: places, typing.
    assert_eq!(e.view().plain(), "fn main() { let s = \"hi\"; }\nname = \"x\"\nfn");
    at(&mut e, "main", 0);
    typing(&mut e, "pub ");
    let block = e.view().blocks.iter().find(|b| matches!(b.kind, BlockKind::Pre { .. })).unwrap();
    assert_eq!(block.text(), "fn pub main() { let s = \"hi\"; }");
    assert!(block.runs.iter().any(|r| r.text == "fn" && r.style.syntax == Some(Highlight::Keyword)));
    // In the markup, nothing is highlighted.
    keys(&mut e, &["Ctrl+E"]);
    assert!(e.view().blocks.iter().all(|b| b.runs.iter().all(|r| r.style.syntax.is_none())));
}
