//! Documents outside `~/nat`, known by being linked to: from `first`, and,
//! while one of them is edited, from it, recursively. A test binary of its
//! own, with a fresh `$NATASHA_HOME`: it writes `~/nat/first.nat`.

use std::path::{Path, PathBuf};
use std::sync::Once;

use natasha_doc::docs;
use natasha_doc::index::Index;
use natasha_editor::{Editor, NoLayout};

fn home() -> PathBuf {
    static INIT: Once = Once::new();
    let dir = std::env::temp_dir().join(format!("natasha-linked-{}", std::process::id()));
    INIT.call_once(|| {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: set once, before any test reads the environment.
        unsafe { std::env::set_var("NATASHA_HOME", &dir) };
    });
    dir
}

fn write(path: &Path, body: &str) {
    natasha_doc::files::write(path, body.as_bytes()).unwrap();
}

/// What the `Open: ` prompt offers in the document at `path`.
fn offered(path: &Path) -> Vec<String> {
    let mut e = Editor::open_or_new(path).unwrap();
    assert!(e.key("Ctrl+O", &NoLayout));
    e.prompt.as_ref().unwrap().matches.iter().map(|m| m.text.clone()).collect()
}

#[test]
fn documents_linked_to_from_first_are_known() {
    let h = home();
    let task = |t: &str| format!("<ul>\n<li><input type=\"checkbox\"/> {t}</li>\n</ul>\n");
    write(&h.join("nat/first.nat"), "To <a href=\"~/proj/index.nat\">the project</a> and <a href=\"../other/root\">another</a>.\n");
    write(&h.join("nat/notes.nat"), "notes\n");
    let index = h.join("proj/index.nat");
    write(&index, &format!("<a href=\"./a\">a</a>, <a href=\"./README.md\">readme</a>, <a href=\"./missing.nat\">missing</a>\n{}", task("ship it")));
    write(&h.join("proj/README.md"), "not a document\n");
    write(&h.join("proj/a.nat"), "<a href=\"./sub/b.nat\">b</a> and <a href=\"notes\">notes</a>\n");
    let b = h.join("proj/sub/b.nat");
    write(&b, &format!("Back to <a href=\"../index.nat\">the index</a>.\n{}", task("deep task")));
    write(&h.join("proj/stray.nat"), "linked by nobody\n");
    write(&h.join("other/root.nat"), "<a href=\"./leaf.nat\">leaf</a>\n");
    write(&h.join("other/leaf.nat"), "leaf\n");

    // From ~/nat: its documents, and those first links to, by their paths.
    let names = offered(&h.join("nat/notes.nat"));
    for n in ["first", "~/proj/index.nat", "~/other/root.nat"] {
        assert!(names.contains(&n.to_string()), "{n} in {names:?}");
    }
    for n in ["notes", "~/proj/a.nat", "~/proj/sub/b.nat", "~/proj/stray.nat", "~/other/leaf.nat", "~/proj/README.md", "~/proj/missing.nat"] {
        assert!(!names.contains(&n.to_string()), "{n} in {names:?}");
    }
    assert_eq!(docs::names(None, None), docs::names(Some(&h.join("nat/notes.nat")), None));

    // From a document outside ~/nat: those it links to, recursively, too.
    let names = offered(&index);
    for n in ["first", "notes", "~/proj/a.nat", "~/proj/sub/b.nat", "~/other/root.nat", "~/proj/missing.nat"] {
        assert!(names.contains(&n.to_string()), "{n} in {names:?}");
    }
    for n in ["~/proj/index.nat", "~/proj/stray.nat", "~/other/leaf.nat", "~/proj/README.md"] {
        assert!(!names.contains(&n.to_string()), "{n} in {names:?}");
    }
    // From the last one of them, back through the first.
    let names = offered(&b);
    assert!(names.contains(&"~/proj/index.nat".to_string()) && names.contains(&"~/proj/a.nat".to_string()), "{names:?}");
    // From one linked to by none of them: those it links to, written or not
    // yet, and as it is edited, saved or not.
    let test = h.join("desk/test.nat");
    write(&test, "<a href=\"~/desk/other.nat\">other</a>\n");
    let mut e = Editor::open_or_new(&test).unwrap();
    for k in ["Ctrl+End", "Ctrl+K", ".", "/", "t", "h", "i", "r", "d", "Ctrl+Enter", "Ctrl+O"] {
        assert!(e.key(k, &NoLayout), "{k}");
    }
    let names: Vec<String> = e.prompt.as_ref().unwrap().matches.iter().map(|m| m.text.clone()).collect();
    for n in ["~/desk/other.nat", "~/desk/third.nat", "~/proj/index.nat"] {
        assert!(names.contains(&n.to_string()), "{n} in {names:?}");
    }
    assert!(!h.join("desk/other.nat").exists() && !std::fs::read_to_string(&test).unwrap().contains("third"));
    // Chosen, it is a new document there.
    for k in ["d", "e", "s", "k", "/", "o", "t", "h", "Enter"] {
        e.key(k, &NoLayout);
    }
    assert_eq!(e.name.as_deref(), Some(&*h.join("desk/other.nat")));
    // Opened by the name offered, from anywhere: a path typed, completed
    // to it.
    let mut e = Editor::open_or_new(&h.join("nat/notes.nat")).unwrap();
    for k in ["Ctrl+O", "~", "/", "p", "r", "o", "j", "/", "i", "n", "d", "Tab", "Enter"] {
        e.key(k, &NoLayout);
    }
    assert_eq!(e.short_name(), "~/proj/index.nat");
    assert!(e.doc.body().starts_with("<a href=\"./a\">a</a>, "), "{}", e.doc.body());

    // What they say about each other.
    let mut idx = Index::docs(Some(&index));
    let back: Vec<String> = idx.backlinks(&b).iter().map(|(e, _)| e.name.clone()).collect();
    assert_eq!(back, ["~/proj/a.nat"]);
    let mut back: Vec<String> = idx.backlinks(&index).iter().map(|(e, _)| e.name.clone()).collect();
    back.sort();
    assert_eq!(back, ["first", "~/proj/sub/b.nat"]);
    let tasks = |idx: &Index| -> Vec<String> { idx.open_tasks().iter().map(|(_, t)| t.text.clone()).collect() };
    assert_eq!(tasks(&idx), ["ship it", "deep task"]);
    // Back in ~/nat: only those first links to.
    assert!(idx.set_current(Some(&h.join("nat/notes.nat"))));
    assert!(!idx.set_current(Some(&h.join("nat/notes.nat"))));
    idx.refresh();
    assert!(idx.backlinks(&b).is_empty());
    assert_eq!(tasks(&idx), ["ship it"]);
    assert!(idx.entry(&b).is_none() && idx.entry(&index).is_some());
    // Read from the start, as well.
    let idx = Index::docs(None);
    assert_eq!(tasks(&idx), ["ship it"]);
    assert_eq!(idx.entry(&index).map(|e| e.name.as_str()), Some("~/proj/index.nat"));
}
