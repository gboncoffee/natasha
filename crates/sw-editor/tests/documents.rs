//! The user's documents: `~/first.sw`, anonymous and named documents in
//! `~/sw`, their metadata, and links between places of them. `$SW_HOME`
//! stands for the home directory, a fresh one for this test binary.

use std::path::PathBuf;
use std::sync::Once;

use sw_core::Action;
use sw_core::docs;
use sw_editor::{Editor, NoLayout, Pos};

fn home() -> PathBuf {
    static INIT: Once = Once::new();
    let dir = std::env::temp_dir().join(format!("sw-home-{}", std::process::id()));
    INIT.call_once(|| {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: set once, before any test reads the environment.
        unsafe { std::env::set_var("SW_HOME", &dir) };
    });
    dir
}

fn keys(e: &mut Editor, names: &[&str]) {
    for k in names {
        assert!(e.key(k, &NoLayout), "no binding for {k}");
    }
}

fn typing(e: &mut Editor, text: &str) {
    for c in text.chars() {
        keys(e, &[&c.to_string()]);
    }
}

/// Writes a document of `~/sw` (by name), with its metadata.
fn write_doc(name: &str, body: &str) -> PathBuf {
    home();
    let path = docs::doc_path(name, None);
    sw_core::files::write(&path, format!("<meta creation=\"2026-01-02T03:04:05+00:00\"/>\n{body}").as_bytes()).unwrap();
    path
}

fn first(body: &str) -> Editor {
    let path = home().join(format!("first-{}.sw", body.len()));
    std::fs::write(&path, body).unwrap();
    Editor::open_or_new(&path).unwrap()
}

#[test]
fn the_first_document_is_new_until_saved() {
    let h = home();
    assert_eq!(docs::first(), h.join("first.sw"));
    let mut e = Editor::open_or_new(&docs::first()).unwrap();
    assert_eq!(e.short_name(), "first");
    // A new document has its creation time, but no file yet.
    assert!(e.engine.meta("creation").is_some());
    assert!(!h.join("first.sw").exists());
    typing(&mut e, "hello");
    keys(&mut e, &["Ctrl+S"]);
    let saved = std::fs::read_to_string(h.join("first.sw")).unwrap();
    assert!(saved.starts_with("<meta creation=\"") && saved.contains(" modification=\"") && saved.ends_with("/>\nhello"), "{saved}");
    // Metadata is not text: not shown, not editable.
    assert!(!e.view().plain().contains("creation"));
    // The first document keeps its name.
    e.run(&Action::Rename(docs::doc_path("other", None).into()), &NoLayout);
    assert_eq!(e.short_name(), "first");
}

#[test]
fn anonymous_documents_are_named_by_prompt() {
    let h = home();
    let mut e = first("start\n");
    keys(&mut e, &["Ctrl+T"]);
    assert_eq!(e.depth(), 1);
    let anon = e.name.clone().unwrap();
    assert!(anon.starts_with(h.join("sw")), "{}", anon.display());
    let stamp = docs::short_name(&anon);
    assert!(stamp.len() >= 15 && stamp.chars().take(8).all(|c| c.is_ascii_digit()), "{stamp}");
    typing(&mut e, "anonymous");
    keys(&mut e, &["Ctrl+S"]);
    assert!(anon.exists());
    // Ctrl+R asks for a name in the status bar: typing goes there.
    keys(&mut e, &["Ctrl+R"]);
    assert_eq!(e.prompt.as_ref().map(|p| &*p.question), Some("Name: "));
    typing(&mut e, "ideax");
    keys(&mut e, &["Backspace", "Left"]);
    typing(&mut e, "s");
    assert_eq!(e.prompt.as_ref().unwrap().text, "idesa");
    keys(&mut e, &["End", "Backspace", "Backspace", "a", "s", "Enter"]);
    assert!(e.prompt.is_none());
    assert_eq!(e.short_name(), "ideas");
    let named = h.join("sw/ideas.sw");
    assert!(named.exists() && !anon.exists(), "{}", e.status);
    assert!(std::fs::read_to_string(&named).unwrap().ends_with("anonymous"));
    // Escape cancels a prompt; the document was not touched by it.
    keys(&mut e, &["Ctrl+R", "x", "Escape"]);
    assert!(e.prompt.is_none());
    assert_eq!(e.short_name(), "ideas");
    // Renaming onto an existing document is refused.
    write_doc("taken", "x\n");
    e.run(&Action::Prompt("Name: ".into(), std::rc::Rc::new(sw_core::value::Callback(sw_core::Value::Builtin(sw_core::builtins::Builtin::Rename)))), &NoLayout);
    typing(&mut e, "taken");
    keys(&mut e, &["Enter"]);
    assert_eq!(e.short_name(), "ideas");
    assert!(e.status.contains("already exists"), "{}", e.status);
    // Back to the first document.
    keys(&mut e, &["Alt+Left"]);
    assert_eq!(e.depth(), 0);
    assert!(e.view().plain().starts_with("start"));
}

#[test]
fn links_go_to_anchors_cells_and_characters() {
    write_doc("target", "<h1>Target</h1>\nSome text here.\n<pre>\nlet x = 1;\n</pre>\nMore <code>anchor(\"spot\")</code>text.\n");
    let mut e = first("Go <a href=\"target#spot\">there</a>, <a href=\"target@1\">to code</a> or <a href=\"target@0.12\">to a word</a>.\n");
    // A link shows as its text, and clicking it follows it.
    assert!(e.view().plain().starts_with("Go there, to code or to a word."), "{}", e.view().plain());
    let block = 0;
    assert!(e.pointer("Left", 1, block, 4, &NoLayout));
    assert_eq!(e.short_name(), "target");
    let items = e.engine.items().to_vec();
    // The anchor is in the text after the code: the cursor is where it is.
    assert!(matches!(e.cursor(), Some(Pos::Text { node, at }) if node == items[2] && at.offset == 5), "{:?}", e.cursor());
    keys(&mut e, &["Alt+Left"]);
    assert!(e.short_name().starts_with("/"), "{}", e.short_name());
    e.run(&Action::Goto(Some(docs::doc_path("target", None).into()), docs::Location::Cell(1, None)), &NoLayout);
    let items = e.engine.items().to_vec();
    assert!(e.structure.as_ref().is_some_and(|s| s.cell == items[1]), "code opens");
    keys(&mut e, &["Alt+Left"]);
    e.run(&Action::Goto(Some(docs::doc_path("target", None).into()), docs::Location::Cell(0, Some(12))), &NoLayout);
    let items = e.engine.items().to_vec();
    // The title is the line `Target\n`: character 12 is in "Some text".
    assert_eq!(e.cursor(), Some(Pos::Text { node: items[0], at: sw_graph::text::At::new(12, 0) }));
    // A place that is not there: the status says so.
    e.run(&Action::Goto(None, docs::Location::Anchor("nowhere".into())), &NoLayout);
    assert!(e.status.contains("no place #nowhere"), "{}", e.status);
}

#[test]
fn jumps_inside_a_document_come_back() {
    let mut e = first("Top text.\n<pre>\nlet y = 2;\n</pre>\nBottom <code>anchor(\"end\")</code> text.\n");
    e.run(&Action::Move(sw_core::value::Motion::DocStart), &NoLayout);
    let start = e.cursor();
    e.run(&Action::Goto(None, docs::Location::Anchor("end".into())), &NoLayout);
    assert_ne!(e.cursor(), start);
    keys(&mut e, &["Alt+Left"]);
    assert_eq!(e.cursor(), start);
    assert_eq!(e.depth(), 0);
    assert!(!e.quit);
}

#[test]
fn links_are_made_from_the_cursor() {
    let mut e = first("Alpha beta gamma.\n");
    e.run(&Action::Move(sw_core::value::Motion::DocStart), &NoLayout);
    keys(&mut e, &["Right", "Right", "Right", "Right", "Right", "Right"]);
    keys(&mut e, &["Ctrl+Shift+L"]);
    let name = e.short_name();
    assert_eq!(e.clipboard, format!("{name}@0.6"));
    // Select "gamma" and make it a link to what was copied (pasted in the prompt).
    keys(&mut e, &["End", "Left"]);
    for _ in 0..5 {
        keys(&mut e, &["Shift+Left"]);
    }
    keys(&mut e, &["Ctrl+K", "Ctrl+V", "Enter"]);
    assert!(e.engine.body().starts_with(&format!("Alpha beta <a href=\"{name}@0.6\">gamma</a>.")), "{}", e.engine.body());
    // Following it goes back to "beta", in the same document.
    let link = e.view().plain().find("gamma").unwrap();
    assert!(e.pointer("Left", 1, 0, link + 1, &NoLayout));
    assert_eq!(e.depth(), 0);
    assert_eq!(e.cursor(), Some(Pos::Text { node: e.engine.items()[0], at: sw_graph::text::At::new(6, 0) }));
}
