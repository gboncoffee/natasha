//! Searching: the find bar (finding and replacing in the document), going
//! to a section, and searching the files, whose lines found are edited in a
//! window of their own and written back. `$NATASHA_HOME` stands for the home
//! directory, a fresh one for this test binary.

use std::path::PathBuf;
use std::sync::Once;
use std::time::{Duration, Instant};

use natasha_doc::files;
use natasha_doc::text::At;
use natasha_editor::{Action, Editor, FindField, FindMode, FindOption, Motion, NoLayout, Pos};

fn home() -> PathBuf {
    static INIT: Once = Once::new();
    let dir = std::env::temp_dir().join(format!("natasha-search-ed-{}", std::process::id()));
    INIT.call_once(|| {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: set once, before any test reads the environment.
        unsafe { std::env::set_var("NATASHA_HOME", &dir) };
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

/// A document from its markup, the cursor at its start.
fn editor(src: &str) -> Editor {
    let mut e = Editor::from_source(src).unwrap();
    e.run(&Action::Move(Motion::DocStart), &NoLayout);
    e
}

/// Types a query in the find bar (shown for `mode`), its options as given
/// (other tests' bars change those a new one starts with).
fn find(e: &mut Editor, mode: FindMode, query: &str, case: bool) {
    e.run(&Action::Find(mode), &NoLayout);
    e.run(&Action::FocusFind(FindField::Query), &NoLayout);
    let f = e.find.as_ref().unwrap();
    for (on, want, o) in [(f.case, case, FindOption::Case), (f.word, false, FindOption::Word), (f.regex, false, FindOption::Regex)] {
        if on != want {
            e.run(&Action::ToggleFindOption(o), &NoLayout);
        }
    }
    typing(e, query);
}

/// Types the replacement in the find bar.
fn replacement(e: &mut Editor, with: &str) {
    e.run(&Action::FocusFind(FindField::Replace), &NoLayout);
    typing(e, with);
}

/// Polls until `done` (at most ten seconds).
fn poll_until(e: &mut Editor, done: impl Fn(&Editor) -> bool) {
    let start = Instant::now();
    while !done(e) {
        assert!(start.elapsed() < Duration::from_secs(10), "it never came: {}", e.status);
        e.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The window of what a search in files found.
fn searched(e: &mut Editor) -> Editor {
    poll_until(e, |e| !e.running());
    assert_eq!(e.windows.len(), 1, "{}", e.status);
    e.windows.pop().unwrap()
}

#[test]
fn matches_are_found_as_typed_and_gone_through() {
    let mut e = editor("<h1>Ferrets</h1>\nA ferret, a <b>ferret</b> and a FERRET.");
    find(&mut e, FindMode::Find, "ferret", false);
    // The first one from the cursor is selected as it is typed.
    assert_eq!(e.find_count(), Some((Some(0), 4)));
    assert_eq!(e.selected_text(), "Ferret");
    assert_eq!(e.found_ranges().len(), 4);
    keys(&mut e, &["Enter"]);
    assert_eq!(e.find_count(), Some((Some(1), 4)));
    keys(&mut e, &["Shift+Enter"]);
    assert_eq!(e.find_count(), Some((Some(0), 4)));
    // Past the last, the first.
    keys(&mut e, &["F3", "F3", "F3"]);
    assert_eq!(e.find_count(), Some((Some(3), 4)));
    keys(&mut e, &["F3"]);
    assert_eq!(e.find_count(), Some((Some(0), 4)));
    // Capitals told apart.
    keys(&mut e, &["Alt+C"]);
    assert_eq!(e.find_count().unwrap().1, 2);
    // Hidden, nothing is highlighted, and the document has the keys.
    keys(&mut e, &["Escape"]);
    assert!(e.found_ranges().is_empty());
    assert!(!e.find_focused());
    // A bad regular expression says why.
    find(&mut e, FindMode::Find, "(", true);
    keys(&mut e, &["Alt+R"]);
    assert!(e.find.as_ref().unwrap().error.is_some());
    assert_eq!(e.find_count().unwrap().1, 0);
}

#[test]
fn the_text_is_searched_not_the_markup_unless_open() {
    let mut e = editor("A <b>wild</b> ferret");
    find(&mut e, FindMode::Find, "wild ferret", false);
    assert_eq!(e.find_count(), Some((Some(0), 1)));
    find(&mut e, FindMode::Find, "<b>", false);
    assert_eq!(e.find_count().unwrap().1, 0);
    keys(&mut e, &["Escape", "Ctrl+E"]);
    find(&mut e, FindMode::Find, "<b>", false);
    assert_eq!(e.find_count(), Some((Some(0), 1)));
    assert_eq!(e.selected_text(), "<b>");
}

#[test]
fn replacing_keeps_the_formatting_and_undoes_as_one() {
    let mut e = editor("A ferret, a <b>ferret</b>, a ferret.");
    find(&mut e, FindMode::Replace, "ferret", false);
    replacement(&mut e, "cat");
    // One: the match selected, then the next one is.
    keys(&mut e, &["Enter"]);
    assert_eq!(e.doc.text.text, "A cat, a ferret, a ferret.");
    assert_eq!(e.find_count(), Some((Some(0), 2)));
    // All of them, at once.
    keys(&mut e, &["Ctrl+Alt+Enter"]);
    assert_eq!(e.doc.body(), "A cat, a <b>cat</b>, a cat.");
    assert_eq!(e.status, "replaced 2 matches");
    keys(&mut e, &["Escape", "Ctrl+Z"]);
    assert_eq!(e.doc.text.text, "A cat, a ferret, a ferret.");
    // A regular expression fills the replacement with its groups.
    find(&mut e, FindMode::Replace, "(a) (\\w+)", false);
    e.run(&Action::ToggleFindOption(FindOption::Regex), &NoLayout);
    replacement(&mut e, "$2 $1");
    e.run(&Action::ReplaceAll, &NoLayout);
    assert_eq!(e.doc.text.text, "cat A, ferret a, ferret a.");
}

#[test]
fn a_read_only_document_is_found_in_but_not_replaced() {
    let mut e = editor("<meta tags=\"read_only\"/>\na ferret");
    find(&mut e, FindMode::Replace, "ferret", false);
    replacement(&mut e, "cat");
    keys(&mut e, &["Ctrl+Alt+Enter"]);
    assert_eq!(e.doc.text.text, "a ferret");
    assert!(e.status.contains("read-only"), "{}", e.status);
}

#[test]
fn every_match_can_be_selected_and_typed_over() {
    let mut e = editor("one ferret, two ferret");
    find(&mut e, FindMode::Find, "ferret", false);
    keys(&mut e, &["Alt+Enter"]);
    assert_eq!(e.selections().len(), 2);
    assert!(!e.find_focused());
    typing(&mut e, "cats");
    assert_eq!(e.doc.text.text, "one cats, two cats");
}

#[test]
fn a_match_in_what_is_folded_unfolds_it() {
    let mut e = editor("<h2 folded>Section</h2>\nhidden ferret\n<h2>Other</h2>");
    assert!(e.doc.text.marks.iter().any(|m| m.folded));
    find(&mut e, FindMode::Find, "ferret", false);
    assert_eq!(e.selected_text(), "ferret");
    assert!(!e.doc.text.marks.iter().any(|m| m.folded));
}

#[test]
fn sections_are_gone_to_by_their_titles_or_lines() {
    let src = "<h1>Intro</h1>\ntext\n<h2>Code</h2>\nmore\n<h1>Later</h1>\n<h2>Code</h2>\nend";
    let mut e = editor(src);
    keys(&mut e, &["Ctrl+G"]);
    let p = e.prompt.as_ref().unwrap();
    assert_eq!(p.question(), "Go to: ");
    let offered: Vec<(&str, Option<&str>)> = p.matches.iter().map(|m| (m.text.as_str(), m.detail.as_deref())).collect();
    assert_eq!(offered, [("Intro", None), ("Code (@3)", Some("Intro")), ("Later", None), ("Code (@6)", Some("Later"))]);
    // The section of the cursor first.
    assert_eq!(p.selected, Some(0));
    typing(&mut e, "lat");
    keys(&mut e, &["Enter"]);
    let later = e.doc.text.text.find("Later").unwrap();
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(later, 0))));
    keys(&mut e, &["Ctrl+G"]);
    assert_eq!(e.prompt.as_ref().unwrap().selected, Some(2));
    typing(&mut e, "6");
    assert!(e.prompt.as_ref().unwrap().matches.is_empty());
    keys(&mut e, &["Enter"]);
    let code = e.doc.text.text.rfind("Code").unwrap();
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(code, 0))));
    // Alt+Left comes back.
    keys(&mut e, &["Alt+Left"]);
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(later, 0))));
}

#[test]
fn documents_are_searched_and_their_lines_edited_and_written_back() {
    let h = home();
    let notes = h.join("nat/notes.nat");
    files::write(&notes, b"<meta creation=\"2026-01-02T03:04:05+00:00\"/>\n<h1>Notes</h1>\nA <b>bold wombat</b> sleeps.\n").unwrap();
    files::write(&h.join("nat/sub/other.nat"), b"nothing here\nwombat again\n").unwrap();
    files::write(&h.join("nat/shell/20261209-143005.nat"), b"<meta tags=\"read_only\"/>\n<pre>\nwombat.log\n</pre>\n").unwrap();
    let mut e = Editor::open_or_new(&notes).unwrap();
    let mut open = Editor::open_or_new(&h.join("nat/sub/other.nat")).unwrap();
    find(&mut e, FindMode::Files, "wombat", false);
    assert_eq!(e.find_scope().describe(), "~/nat");
    keys(&mut e, &["Enter"]);
    assert!(e.status.starts_with("searching \u{201C}wombat\u{201D} in ~/nat"), "{}", e.status);
    let mut r = searched(&mut e);
    assert_eq!(e.status, "found 3 lines in 3 files");
    assert_eq!(r.short_name(), "search \u{201C}wombat\u{201D}");
    assert_eq!(r.results_count(), Some((3, 3)));
    assert_eq!(
        r.doc.text.text,
        "\u{201C}wombat\u{201D} in ~/nat: 3 lines in 3 documents\nnotes\n2: A bold wombat sleeps.\nshell/20261209-143005\n1: wombat.log\nsub/other\n2: wombat again"
    );
    // The query is highlighted in the lines found only.
    assert_eq!(r.find_count().unwrap().1, 3);
    // Only the text of the lines found is edited.
    keys(&mut r, &["Ctrl+Home"]);
    typing(&mut r, "x");
    assert_eq!(r.status, "what a search found is edited only in the text of its lines");
    assert!(!r.modified());
    // Replaced there, then written.
    keys(&mut r, &["Ctrl+H"]);
    assert_eq!(r.find.as_ref().unwrap().query.text, "wombat");
    replacement(&mut r, "koala");
    keys(&mut r, &["Ctrl+Alt+Enter"]);
    assert!(r.modified());
    keys(&mut r, &["Ctrl+S"]);
    assert_eq!(r.status, "wrote 2 lines in 2 files; not written: shell/20261209-143005 is read-only");
    let written = std::fs::read_to_string(&notes).unwrap();
    assert!(written.contains("A <b>bold koala</b> sleeps."), "{written}");
    assert!(written.contains(" modification=\""), "{written}");
    assert!(std::fs::read_to_string(h.join("nat/sub/other.nat")).unwrap().ends_with("\nnothing here\nkoala again\n"));
    // A window open on a file written reads it again.
    poll_until(&mut open, |o| o.doc.text.text.contains("koala"));
    assert!(open.status.starts_with("read sub/other again"), "{}", open.status);
    // A line clicked opens its file there, in a window of its own.
    r.run(&Action::GotoInWindow("sub/other@2.1".into()), &NoLayout);
    assert_eq!(r.windows.len(), 1);
}

#[test]
fn directories_are_searched_and_files_of_text_written_as_they_were() {
    let h = home();
    let dir = h.join("src/proj");
    let main = dir.join("main.rs");
    files::write(&dir.join(".gitignore"), b"target/\n").unwrap();
    files::write(&main, b"fn quokka() {}\r\nlet quokka = 1;\r\n").unwrap();
    files::write(&dir.join("target/x.rs"), b"quokka\n").unwrap();
    let mut e = Editor::open_or_new(&main).unwrap();
    assert!(e.is_text_file());
    // Replacing in files: what is found is replaced in the window, to be
    // written.
    find(&mut e, FindMode::Files, "quokka", false);
    assert_eq!(e.find_scope().describe(), "~/src/proj");
    replacement(&mut e, "numbat");
    keys(&mut e, &["Ctrl+Alt+Enter"]);
    let mut r = searched(&mut e);
    assert_eq!(r.results_count(), Some((2, 1)));
    assert!(r.modified());
    assert!(r.status.starts_with("replaced 2 matches: saving"), "{}", r.status);
    // A line changed in its file since is not written.
    std::fs::write(&main, "fn quokka() {}\r\nlet quokka = 2;\r\n").unwrap();
    keys(&mut r, &["Ctrl+S"]);
    assert_eq!(r.status, "wrote 1 line in 1 file; not written: ~/src/proj/main.rs@2.5 changed since the search");
    assert_eq!(std::fs::read_to_string(&main).unwrap(), "fn numbat() {}\r\nlet quokka = 2;\r\n");
    // The window open on it reads it again (it has no changes).
    poll_until(&mut e, |e| e.doc.text.text.contains("numbat"));
    assert_eq!(e.doc.text.text, "fn numbat() {}\nlet quokka = 2;");
}

#[test]
fn a_window_with_changes_is_not_read_again() {
    let h = home();
    let path = h.join("nat/changed.nat");
    files::write(&path, b"before\n").unwrap();
    let mut e = Editor::open_or_new(&path).unwrap();
    keys(&mut e, &["Ctrl+End"]);
    typing(&mut e, "!");
    std::thread::sleep(Duration::from_millis(20));
    files::write(&path, b"after, elsewhere\n").unwrap();
    poll_until(&mut e, |e| e.status.contains("changed on disk"));
    assert_eq!(e.doc.text.text, "before\n!");
}
