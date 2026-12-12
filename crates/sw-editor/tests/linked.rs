//! Documents outside `~/sw`, known by being linked to: from `first`, and,
//! while one of them is edited, from it, recursively. A test binary of its
//! own, with a fresh `$SW_HOME`: it writes `~/sw/first.sw`.

use std::path::{Path, PathBuf};
use std::sync::Once;

use sw_doc::docs;
use sw_doc::index::Index;
use sw_editor::{Editor, NoLayout};

fn home() -> PathBuf {
    static INIT: Once = Once::new();
    let dir = std::env::temp_dir().join(format!("sw-linked-{}", std::process::id()));
    INIT.call_once(|| {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: set once, before any test reads the environment.
        unsafe { std::env::set_var("SW_HOME", &dir) };
    });
    dir
}

fn write(path: &Path, body: &str) {
    sw_doc::files::write(path, body.as_bytes()).unwrap();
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
    write(&h.join("sw/first.sw"), "To <a href=\"~/proj/index.sw\">the project</a> and <a href=\"../other/root\">another</a>.\n");
    write(&h.join("sw/notes.sw"), "notes\n");
    let index = h.join("proj/index.sw");
    write(&index, &format!("<a href=\"./a\">a</a>, <a href=\"./README.md\">readme</a>, <a href=\"./missing.sw\">missing</a>\n{}", task("ship it")));
    write(&h.join("proj/README.md"), "not a document\n");
    write(&h.join("proj/a.sw"), "<a href=\"./sub/b.sw\">b</a> and <a href=\"notes\">notes</a>\n");
    let b = h.join("proj/sub/b.sw");
    write(&b, &format!("Back to <a href=\"../index.sw\">the index</a>.\n{}", task("deep task")));
    write(&h.join("proj/stray.sw"), "linked by nobody\n");
    write(&h.join("other/root.sw"), "<a href=\"./leaf.sw\">leaf</a>\n");
    write(&h.join("other/leaf.sw"), "leaf\n");

    // From ~/sw: its documents, and those first links to, by their paths.
    let names = offered(&h.join("sw/notes.sw"));
    for n in ["first", "~/proj/index.sw", "~/other/root.sw"] {
        assert!(names.contains(&n.to_string()), "{n} in {names:?}");
    }
    for n in ["notes", "~/proj/a.sw", "~/proj/sub/b.sw", "~/proj/stray.sw", "~/other/leaf.sw", "~/proj/README.md", "~/proj/missing.sw"] {
        assert!(!names.contains(&n.to_string()), "{n} in {names:?}");
    }
    assert_eq!(docs::names(None, None), docs::names(Some(&h.join("sw/notes.sw")), None));

    // From a document outside ~/sw: those it links to, recursively, too.
    let names = offered(&index);
    for n in ["first", "notes", "~/proj/a.sw", "~/proj/sub/b.sw", "~/other/root.sw", "~/proj/missing.sw"] {
        assert!(names.contains(&n.to_string()), "{n} in {names:?}");
    }
    for n in ["~/proj/index.sw", "~/proj/stray.sw", "~/other/leaf.sw", "~/proj/README.md"] {
        assert!(!names.contains(&n.to_string()), "{n} in {names:?}");
    }
    // From the last one of them, back through the first.
    let names = offered(&b);
    assert!(names.contains(&"~/proj/index.sw".to_string()) && names.contains(&"~/proj/a.sw".to_string()), "{names:?}");
    // From one linked to by none of them: those it links to, written or not
    // yet, and as it is edited, saved or not.
    let test = h.join("desk/test.sw");
    write(&test, "<a href=\"~/desk/other.sw\">other</a>\n");
    let mut e = Editor::open_or_new(&test).unwrap();
    for k in ["Ctrl+End", "Ctrl+K", ".", "/", "t", "h", "i", "r", "d", "Ctrl+Enter", "Ctrl+O"] {
        assert!(e.key(k, &NoLayout), "{k}");
    }
    let names: Vec<String> = e.prompt.as_ref().unwrap().matches.iter().map(|m| m.text.clone()).collect();
    for n in ["~/desk/other.sw", "~/desk/third.sw", "~/proj/index.sw"] {
        assert!(names.contains(&n.to_string()), "{n} in {names:?}");
    }
    assert!(!h.join("desk/other.sw").exists() && !std::fs::read_to_string(&test).unwrap().contains("third"));
    // Chosen, it is a new document there.
    for k in ["d", "e", "s", "k", "/", "o", "t", "h", "Enter"] {
        e.key(k, &NoLayout);
    }
    assert_eq!(e.name.as_deref(), Some(&*h.join("desk/other.sw")));
    // Opened by the name offered, from anywhere: a path typed, completed
    // to it.
    let mut e = Editor::open_or_new(&h.join("sw/notes.sw")).unwrap();
    for k in ["Ctrl+O", "~", "/", "p", "r", "o", "j", "/", "i", "n", "d", "Tab", "Enter"] {
        e.key(k, &NoLayout);
    }
    assert_eq!(e.short_name(), "~/proj/index.sw");
    assert!(e.doc.body().starts_with("<a href=\"./a\">a</a>, "), "{}", e.doc.body());

    // What they say about each other.
    let mut idx = Index::docs(Some(&index));
    let back: Vec<String> = idx.backlinks(&b).iter().map(|(e, _)| e.name.clone()).collect();
    assert_eq!(back, ["~/proj/a.sw"]);
    let mut back: Vec<String> = idx.backlinks(&index).iter().map(|(e, _)| e.name.clone()).collect();
    back.sort();
    assert_eq!(back, ["first", "~/proj/sub/b.sw"]);
    let tasks = |idx: &Index| -> Vec<String> { idx.open_tasks().iter().map(|(_, t)| t.text.clone()).collect() };
    assert_eq!(tasks(&idx), ["ship it", "deep task"]);
    // Back in ~/sw: only those first links to.
    assert!(idx.set_current(Some(&h.join("sw/notes.sw"))));
    assert!(!idx.set_current(Some(&h.join("sw/notes.sw"))));
    idx.refresh();
    assert!(idx.backlinks(&b).is_empty());
    assert_eq!(tasks(&idx), ["ship it"]);
    assert!(idx.entry(&b).is_none() && idx.entry(&index).is_some());
    // Read from the start, as well.
    let idx = Index::docs(None);
    assert_eq!(tasks(&idx), ["ship it"]);
    assert_eq!(idx.entry(&index).map(|e| e.name.as_str()), Some("~/proj/index.sw"));
}
