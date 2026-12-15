//! Searching many files: the documents known, or a directory's files.
//! `$NATASHA_HOME` stands for the home directory, a fresh one for this test
//! binary.

use std::path::PathBuf;
use std::sync::Once;

use natasha_doc::files;
use natasha_doc::search::{self, Query, Scope};

fn home() -> PathBuf {
    static INIT: Once = Once::new();
    let dir = std::env::temp_dir().join(format!("natasha-search-{}", std::process::id()));
    INIT.call_once(|| {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: set once, before any test reads the environment.
        unsafe { std::env::set_var("NATASHA_HOME", &dir) };
    });
    dir
}

fn write(path: &PathBuf, src: &str) {
    files::write(path, src.as_bytes()).unwrap();
}

#[test]
fn documents_are_searched_in_their_text_with_those_linked_to() {
    let h = home();
    write(&h.join("nat/first.nat"), "<h1>First</h1>\nSee <a href=\"~/out/far.nat\">far</a>.\n");
    write(&h.join("nat/notes.nat"), "<h1>Notes</h1>\nA <b>bold</b> ferret.\n<ul>\n<li>ferret food</li>\n</ul>\n");
    write(&h.join("nat/shell/20261209-143005.nat"), "<meta tags=\"read_only\"/>\n<pre>\nferret.log\n</pre>\n");
    write(&h.join("out/far.nat"), "ferret far away\n");
    write(&h.join("out/unknown.nat"), "ferret unknown\n");
    let m = Query::new("ferret").matcher().unwrap();
    let found = search::search(&Scope::Documents, &m, search::LIMIT);
    let names: Vec<String> = found.files.iter().map(|f| f.path.strip_prefix(&h).unwrap().display().to_string()).collect();
    assert_eq!(names, ["nat/notes.nat", "nat/shell/20261209-143005.nat", "out/far.nat"]);
    let notes = &found.files[0];
    assert!(notes.document);
    // Lines of the text, not of the markup: the item is line 3.
    assert_eq!(notes.lines.iter().map(|l| (l.line, l.text.as_str())).collect::<Vec<_>>(), [(2, "A bold ferret."), (3, "ferret food")]);
    // Markup is not text: `<b>` is not found.
    assert!(search::search(&Scope::Documents, &Query::new("<b>").matcher().unwrap(), 10).files.is_empty());
    // Limited.
    let few = search::search(&Scope::Documents, &m, 2);
    assert!(few.truncated);
    assert_eq!(few.lines(), 2);
}

#[test]
fn directories_are_searched_but_for_what_is_hidden_ignored_or_no_text() {
    let h = home();
    let dir = h.join("src/calc");
    write(&dir.join(".gitignore"), "target/\n");
    write(&dir.join("src/main.rs"), "fn main() {\r\n    let ferret = 1;\r\n}\r\n");
    write(&dir.join("notes.nat"), "<pre lang=\"rust\">\nferret\n</pre>\n");
    write(&dir.join("target/debug/out.txt"), "ferret\n");
    write(&dir.join(".git/config"), "ferret\n");
    files::write(&dir.join("data.bin"), b"ferret\0\0").unwrap();
    let scope = Scope::of(Some(&dir.join("src/main.rs")), false);
    assert_eq!(scope, Scope::Directory(dir.join("src")));
    let scope = Scope::of(Some(&dir), true);
    assert_eq!(scope.describe(), "~/src/calc");
    let found = search::search(&scope, &Query::new("ferret").matcher().unwrap(), search::LIMIT);
    let names: Vec<String> = found.files.iter().map(|f| f.path.strip_prefix(&dir).unwrap().display().to_string()).collect();
    assert_eq!(names, ["notes.nat", "src/main.rs"]);
    // Lines of the file, ended by `\n`.
    assert_eq!(found.files[1].lines[0].line, 2);
    assert_eq!(found.files[1].lines[0].text, "    let ferret = 1;");
    assert!(!found.files[1].document);
}

#[test]
fn files_in_the_documents_directory_search_the_documents() {
    let h = home();
    assert_eq!(Scope::of(Some(&h.join("nat/notes.nat")), false), Scope::Documents);
    assert_eq!(Scope::of(Some(&h.join("nat/sub/a.txt")), false), Scope::Documents);
    assert_eq!(Scope::of(Some(&h.join("nat")), true), Scope::Documents);
    assert_eq!(Scope::of(None, false), Scope::Documents);
    assert_eq!(Scope::Documents.describe(), "~/nat");
}
