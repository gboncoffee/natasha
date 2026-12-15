//! Directories listed, as a file manager lists them: their entries, the
//! directories in them opened inline, the keys and clicks going through
//! them, and what is done with them (copied or cut and pasted elsewhere,
//! renamed, made, moved to the trash, deleted for good). `$NATASHA_HOME` stands
//! for the home directory and `$XDG_DATA_HOME` holds the trash, fresh ones
//! for this test binary.

use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::{Duration, Instant};

use natasha_editor::{Action, Editor, NoLayout, PromptKind};

fn home() -> PathBuf {
    static INIT: Once = Once::new();
    let dir = std::env::temp_dir().join(format!("natasha-dirs-{}", std::process::id()));
    INIT.call_once(|| {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("data")).unwrap();
        // SAFETY: set once, before any test reads the environment.
        unsafe {
            std::env::set_var("NATASHA_HOME", &dir);
            std::env::set_var("XDG_DATA_HOME", dir.join("data"));
        }
    });
    dir
}

/// A directory of its own for a test, with files (a name ending in `/`
/// is a directory).
fn tree(name: &str, entries: &[&str]) -> PathBuf {
    let d = home().join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    for e in entries {
        match e.strip_suffix('/') {
            Some(dir) => std::fs::create_dir_all(d.join(dir)).unwrap(),
            None => natasha_doc::files::write(&d.join(e), e.as_bytes()).unwrap(),
        }
    }
    d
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

/// The lines of the listing: each entry's name, set in by its depth.
fn rows(e: &Editor) -> Vec<String> {
    e.listing().expect("a directory listed").rows.iter().map(|r| format!("{}{}", "  ".repeat(r.depth), r.entry.name)).collect()
}

/// The name of the entry of the cursor.
fn cursor(e: &Editor) -> Option<String> {
    let l = e.listing()?;
    l.cursor_row().map(|i| l.rows[i].entry.name.clone())
}

/// The names of the entries selected.
fn selected(e: &Editor) -> Vec<String> {
    e.listing().unwrap().rows.iter().filter(|r| r.selected).map(|r| r.entry.name.clone()).collect()
}

/// The line of an entry.
fn row(e: &Editor, name: &str) -> usize {
    e.listing().unwrap().rows.iter().position(|r| r.entry.name == name).unwrap_or_else(|| panic!("no entry {name}"))
}

/// Polls the editor until what it does with entries is done.
fn wait(e: &mut Editor) {
    let start = Instant::now();
    while e.running() {
        assert!(start.elapsed() < Duration::from_secs(10), "never done");
        e.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn open(path: &Path) -> Editor {
    let mut e = Editor::open_or_new(&home().join("first.nat")).unwrap();
    e.run(&Action::OpenDocument(path.display().to_string()), &NoLayout);
    assert!(e.listing().is_some(), "{} not listed: {}", path.display(), e.status);
    e
}

#[test]
fn directories_list_their_entries_directories_first() {
    let d = tree("list", &["src/main.rs", "src/lib.rs", "Docs/", "b.txt", "A.md", ".env", ".git/"]);
    let mut e = Editor::open_or_new(&home().join("first.nat")).unwrap();
    // Opened by Ctrl+O, as a path.
    keys(&mut e, &["Ctrl+O"]);
    typing(&mut e, "./list/");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(e.depth(), 1);
    assert_eq!(e.short_name(), "~/list/");
    assert_eq!(rows(&e), ["..", "Docs", "src", "A.md", "b.txt"]);
    assert_eq!(e.listing().unwrap().dir, d);
    // Ctrl+O there is from there.
    assert_eq!(e.base_dir(), d);
    // Hidden entries, once asked for; then for the directories listed next too.
    keys(&mut e, &["Ctrl+H"]);
    assert_eq!(rows(&e), ["..", ".git", "Docs", "src", ".env", "A.md", "b.txt"]);
    keys(&mut e, &["Ctrl+H"]);
    assert_eq!(rows(&e).len(), 5);
    // A link to a directory lists it.
    let mut doc = Editor::open_or_new(&home().join("first.nat")).unwrap();
    doc.run(&Action::Goto("./list/src".into()), &NoLayout);
    assert_eq!(rows(&doc), ["..", "lib.rs", "main.rs"]);
    // It is not edited.
    keys(&mut doc, &["Ctrl+S"]);
    assert_eq!(doc.status, "a directory is not edited, its entries are");
    keys(&mut doc, &["Ctrl+Z"]);
    assert!(!doc.modified());
    // What only a directory does, a document does not: there, Ctrl+H
    // finds and replaces.
    keys(&mut e, &["Alt+Left"]);
    e.run(&Action::ToggleHidden, &NoLayout);
    assert_eq!(e.status, "only in a directory listed");
    keys(&mut e, &["Ctrl+H"]);
    assert_eq!(e.find.as_ref().map(|f| f.mode), Some(natasha_editor::FindMode::Replace));
}

#[test]
fn keys_go_through_entries_and_open_directories_inline() {
    tree("keys", &["a/x.rs", "a/y/z.txt", "b/", "c.txt", "d.rs"]);
    let mut e = open(Path::new("./keys"));
    assert_eq!(cursor(&e), None);
    // Down starts at the first line, `..`, which is not selected.
    keys(&mut e, &["Down"]);
    assert_eq!((cursor(&e), selected(&e)), (Some("..".into()), vec![]));
    keys(&mut e, &["Down"]);
    assert_eq!((cursor(&e), selected(&e)), (Some("a".into()), vec!["a".to_string()]));
    // Right shows its entries under it, then goes to the first.
    keys(&mut e, &["Right"]);
    assert_eq!(rows(&e), ["..", "a", "  y", "  x.rs", "b", "c.txt", "d.rs"]);
    keys(&mut e, &["Right"]);
    assert_eq!(cursor(&e).as_deref(), Some("y"));
    keys(&mut e, &["Tab"]);
    assert_eq!(rows(&e)[3], "    z.txt");
    // Left goes to the directory holding it, then hides its entries.
    keys(&mut e, &["Left"]);
    assert_eq!(cursor(&e).as_deref(), Some("y"));
    keys(&mut e, &["Left", "Left"]);
    assert_eq!(cursor(&e).as_deref(), Some("a"));
    keys(&mut e, &["Left"]);
    assert_eq!(rows(&e), ["..", "a", "b", "c.txt", "d.rs"]);
    // Shift selects lines; Escape keeps the cursor's.
    keys(&mut e, &["Down", "Shift+Down", "Shift+Down"]);
    assert_eq!(selected(&e), ["b", "c.txt", "d.rs"]);
    keys(&mut e, &["Escape"]);
    assert_eq!(selected(&e), ["d.rs"]);
    // Ctrl+A selects every entry; a letter goes to the next starting with it.
    keys(&mut e, &["Ctrl+A"]);
    assert_eq!(selected(&e).len(), 4);
    typing(&mut e, "c");
    assert_eq!((cursor(&e), selected(&e)), (Some("c.txt".into()), vec!["c.txt".to_string()]));
    keys(&mut e, &["Home"]);
    assert_eq!(cursor(&e).as_deref(), Some(".."));
    keys(&mut e, &["End"]);
    assert_eq!(cursor(&e).as_deref(), Some("d.rs"));
}

#[test]
fn entries_open_as_ctrl_o_opens_them() {
    let d = tree("opening", &["sub/inner.txt", "main.rs", "doc.pdf"]);
    std::fs::write(d.join("doc.pdf"), b"%PDF-1.4\n\x00\x01").unwrap();
    let mut e = open(Path::new("./opening"));
    e.run(&Action::ToggleEntry(Some(row(&e, "sub"))), &NoLayout);
    // A file of text, clicked: one block of code, in a window of its own;
    // the listing stays in this one.
    assert!(e.pointer_row("Left", 1, row(&e, "main.rs"), &NoLayout));
    assert_eq!(e.status, "opened ~/opening/main.rs in a new window");
    let window = e.windows.pop().expect("a new window");
    assert!(window.is_text_file() && window.depth() == 0);
    assert_eq!(window.doc.text.text, "main.rs");
    assert_eq!((e.depth(), cursor(&e)), (1, Some("main.rs".into())));
    // With Enter, here; back, the listing is as it was.
    keys(&mut e, &["Enter"]);
    assert!(e.is_text_file() && e.windows.is_empty());
    keys(&mut e, &["Alt+Left"]);
    assert_eq!(rows(&e), ["..", "sub", "  inner.txt", "doc.pdf", "main.rs"]);
    assert_eq!(cursor(&e).as_deref(), Some("main.rs"));
    // A directory, clicked: its listing in a new window, hidden entries
    // shown there as here; with Ctrl+Enter, the same.
    keys(&mut e, &["Ctrl+H"]);
    e.pointer_row("Left", 1, row(&e, "sub"), &NoLayout);
    let window = e.windows.pop().expect("a new window");
    assert_eq!((window.listing().map(|l| l.hidden), rows(&window)), (Some(true), vec!["..".to_string(), "inner.txt".into()]));
    keys(&mut e, &["Ctrl+H", "Ctrl+Enter"]);
    assert_eq!(rows(&e.windows.pop().expect("a new window"))[1], "inner.txt");
    // Anything else, by the system.
    e.pointer_row("Left", 1, row(&e, "doc.pdf"), &NoLayout);
    assert_eq!(e.open_file.take(), Some(d.join("doc.pdf")));
    assert!(e.windows.is_empty() && e.listing().is_some());
    // A directory, with Enter: its listing; Backspace goes back to the
    // one holding it, as it was, the directory left selected.
    keys(&mut e, &["Home", "Down", "Enter"]);
    assert_eq!(rows(&e), ["..", "inner.txt"]);
    assert_eq!(e.depth(), 2);
    keys(&mut e, &["Backspace"]);
    assert_eq!((e.depth(), cursor(&e)), (1, Some("sub".into())));
    // Up once more: a new listing, the one left selected.
    keys(&mut e, &["Backspace"]);
    assert_eq!(e.depth(), 2);
    assert_eq!(e.listing().unwrap().dir, home());
    assert_eq!(cursor(&e).as_deref(), Some("opening"));
    // From a document, Ctrl+D lists its directory, its file selected.
    let mut doc = Editor::open_or_new(&d.join("sub/inner.txt")).unwrap();
    keys(&mut doc, &["Ctrl+D"]);
    assert_eq!((rows(&doc), cursor(&doc)), (vec!["..".to_string(), "inner.txt".into()], Some("inner.txt".into())));
    // Open with System, Copy Path.
    e.run(&Action::OpenWithSystem, &NoLayout);
    assert_eq!(e.open_file.take(), Some(d.clone()));
    e.run(&Action::CopyPath, &NoLayout);
    assert_eq!((e.clipboard.as_str(), e.copied), (d.to_str().unwrap(), true));
}

#[test]
fn entries_are_copied_or_cut_then_pasted_elsewhere() {
    let d = tree("paste", &["from/a.txt", "from/b.txt", "from/deep/c.txt", "to/"]);
    let mut e = open(Path::new("./paste"));
    e.run(&Action::ToggleEntry(Some(row(&e, "from"))), &NoLayout);
    // Copied, then pasted in a directory: the cursor on it, into it.
    e.pointer_row("Ctrl+Left", 1, row(&e, "a.txt"), &NoLayout);
    e.pointer_row("Ctrl+Left", 1, row(&e, "deep"), &NoLayout);
    keys(&mut e, &["Ctrl+C"]);
    assert_eq!(e.clipboard, format!("{}\n{}", d.join("from/deep").display(), d.join("from/a.txt").display()));
    assert_eq!(e.status, "copied 2 entries");
    e.pointer_row("Ctrl+Left", 1, row(&e, "to"), &NoLayout);
    keys(&mut e, &["Escape", "Ctrl+V"]);
    wait(&mut e);
    assert_eq!(e.status, "copied 2 entries to ~/paste/to");
    assert_eq!(std::fs::read_to_string(d.join("to/deep/c.txt")).unwrap(), "from/deep/c.txt");
    assert!(d.join("from/a.txt").exists());
    // Shown and selected where they went.
    assert_eq!(selected(&e), ["deep", "a.txt"]);
    assert!(rows(&e).contains(&"  a.txt".to_string()));
    // Again, beside a file: copies of them.
    keys(&mut e, &["Down", "Ctrl+V"]);
    wait(&mut e);
    assert!(d.join("to/a copy.txt").exists() && d.join("to/deep copy/c.txt").exists());
    // Cut, then pasted: moved, once.
    e.pointer_row("Ctrl+Left", 1, row(&e, "b.txt"), &NoLayout);
    keys(&mut e, &["Escape", "Ctrl+X"]);
    e.pointer_row("Shift+Left", 1, row(&e, "to"), &NoLayout);
    keys(&mut e, &["Escape", "Ctrl+V"]);
    wait(&mut e);
    assert_eq!(e.status, "moved b.txt to ~/paste/to");
    assert!(!d.join("from/b.txt").exists() && d.join("to/b.txt").exists());
    keys(&mut e, &["Ctrl+V"]);
    assert_eq!(e.status, "nothing to paste: copy or cut entries first");
    // Copied in a window, pasted in another (the clipboard is the desktop's).
    e.pointer_row("Shift+Left", 1, row(&e, "from"), &NoLayout);
    keys(&mut e, &["Escape", "Ctrl+C"]);
    let mut other = open(&d.join("to"));
    other.clipboard = e.clipboard.clone();
    keys(&mut other, &["Ctrl+V"]);
    wait(&mut other);
    assert_eq!(other.status, "copied from to ~/paste/to");
    assert!(d.join("to/from/deep/c.txt").exists());
    // Copied text since: the entries are no longer pasted.
    keys(&mut e, &["Down", "Ctrl+C"]);
    e.clipboard = "something else".into();
    keys(&mut e, &["Ctrl+V"]);
    assert_eq!(e.status, "nothing to paste: copy or cut entries first");
}

#[test]
fn entries_are_renamed_and_made() {
    let d = tree("names", &["notes.txt", "dir/inner.txt", "other.txt"]);
    let mut e = open(Path::new("./names"));
    e.run(&Action::ToggleEntry(Some(row(&e, "dir"))), &NoLayout);
    // Renaming starts from its name, its cursor before its extension.
    e.pointer_row("Ctrl+Left", 1, row(&e, "notes.txt"), &NoLayout);
    keys(&mut e, &["F2"]);
    let p = e.prompt.clone().unwrap();
    assert_eq!((p.question(), p.text.as_str(), p.cursor), ("Name: ", "notes.txt", 5));
    typing(&mut e, "-old");
    keys(&mut e, &["Enter"]);
    assert_eq!(e.status, "renamed notes.txt to ~/names/notes-old.txt");
    assert!(d.join("notes-old.txt").exists() && !d.join("notes.txt").exists());
    assert_eq!(cursor(&e).as_deref(), Some("notes-old.txt"));
    // Not over another.
    keys(&mut e, &["Ctrl+R", "End"]);
    keys(&mut e, &["Ctrl+Backspace"]);
    for _ in 0.."notes-old.txt".len() {
        keys(&mut e, &["Backspace"]);
    }
    typing(&mut e, "other.txt");
    keys(&mut e, &["Enter"]);
    assert_eq!(e.status, "cannot rename: ~/names/other.txt already exists");
    // A directory renamed shows what it showed.
    e.pointer_row("Ctrl+Left", 1, row(&e, "dir"), &NoLayout);
    keys(&mut e, &["Escape"]);
    e.run(&Action::Rename("folder".into()), &NoLayout);
    assert!(rows(&e).contains(&"  inner.txt".to_string()));
    // Made where pasting would put them: in the directory of the cursor.
    keys(&mut e, &["Ctrl+Shift+N"]);
    assert_eq!(e.prompt.as_ref().unwrap().question(), "New directory: ");
    typing(&mut e, "made");
    keys(&mut e, &["Enter"]);
    assert!(d.join("folder/made").is_dir());
    assert_eq!((cursor(&e), e.status.as_str()), (Some("made".into()), "made ~/names/folder/made"));
    // A file made is opened.
    keys(&mut e, &["Escape"]);
    e.run(&Action::NoCursor, &NoLayout);
    e.run(&Action::Prompt(PromptKind::NewFile), &NoLayout);
    typing(&mut e, "new.rs");
    keys(&mut e, &["Enter"]);
    assert!(e.is_text_file() && d.join("new.rs").exists());
    assert_eq!(e.status, "made ~/names/new.rs");
    keys(&mut e, &["Alt+Left"]);
    assert_eq!(cursor(&e).as_deref(), Some("new.rs"));
}

#[test]
fn entries_go_to_the_trash_or_are_deleted_for_good() {
    let d = tree("bin", &["a.txt", "b.txt", "c/d.txt", "e.txt"]);
    let mut e = open(Path::new("./bin"));
    // To the trash, the cursor past them; and what was there is said there.
    e.pointer_row("Ctrl+Left", 1, row(&e, "a.txt"), &NoLayout);
    keys(&mut e, &["Delete"]);
    wait(&mut e);
    assert_eq!(e.status, "moved a.txt to the trash");
    assert!(!d.join("a.txt").exists());
    let trash = home().join("data/Trash");
    assert_eq!(std::fs::read_to_string(trash.join("files/a.txt")).unwrap(), "a.txt");
    let info = std::fs::read_to_string(trash.join("info/a.txt.trashinfo")).unwrap();
    assert!(info.contains(&format!("Path={}\n", d.join("a.txt").display())), "{info}");
    assert_eq!(cursor(&e).as_deref(), Some("b.txt"));
    // For good, once confirmed.
    e.pointer_row("Shift+Left", 1, row(&e, "c"), &NoLayout);
    assert_eq!(selected(&e), ["c", "b.txt"]);
    keys(&mut e, &["Shift+Delete"]);
    assert_eq!(e.prompt.as_ref().unwrap().question(), "Delete for good? (y/n) ");
    typing(&mut e, "n");
    assert_eq!(e.status, "not deleted");
    assert!(d.join("c/d.txt").exists());
    keys(&mut e, &["Shift+Delete"]);
    typing(&mut e, "y");
    wait(&mut e);
    assert_eq!(e.status, "deleted 2 entries for good");
    assert!(!d.join("c").exists() && !d.join("b.txt").exists());
    assert_eq!(rows(&e), ["..", "e.txt"]);
    assert_eq!(cursor(&e).as_deref(), Some("e.txt"));
}

#[test]
fn menus_of_entries_and_of_the_directory() {
    tree("menus", &["dir/", "file.txt"]);
    let mut e = open(Path::new("./menus"));
    let labels = |e: &Editor| e.menu.clone().unwrap().into_iter().map(|g| g.into_iter().map(|i| i.label).collect::<Vec<_>>()).collect::<Vec<_>>();
    e.pointer_row("Right", 1, row(&e, "dir"), &NoLayout);
    assert_eq!(
        labels(&e),
        [
            vec!["Open", "Open in New Window", "Open with System", "Show Contents"],
            vec!["Cut", "Copy", "Copy Path"],
            vec!["Rename…", "Move to Trash", "Delete…"],
            vec!["New Directory…", "New File…"],
        ]
    );
    // Its items run what they say, on what was clicked.
    let show = e.menu.clone().unwrap()[0][3].action.clone();
    e.run(&show, &NoLayout);
    e.run(&Action::Copy, &NoLayout);
    e.pointer_row("Right", 1, row(&e, "file.txt"), &NoLayout);
    assert_eq!(labels(&e)[1], ["Cut", "Copy", "Paste", "Copy Path"]);
    // On no entry: the directory's.
    e.pointer_outside("Right", 1, &NoLayout);
    assert_eq!(
        labels(&e),
        [
            vec!["Paste", "New Directory…", "New File…"],
            vec!["Show Hidden Entries", "Parent Directory", "Select All"],
            vec!["New Document", "Open…"],
            vec!["Back"],
        ]
    );
}

#[test]
fn shell_commands_run_in_the_directory_listed() {
    let d = tree("commands", &["a.txt", "sub/"]);
    let mut e = open(Path::new("./commands"));
    keys(&mut e, &["F6"]);
    assert_eq!(e.prompt.as_ref().map(|p| p.kind), Some(PromptKind::ShellCommand));
    typing(&mut e, "pwd; ls");
    keys(&mut e, &["Ctrl+Enter"]);
    assert!(e.status.starts_with("running pwd; ls ("), "{}", e.status);
    assert_eq!(e.windows.len(), 1, "{}", e.status);
    let mut o = e.windows.pop().unwrap();
    let start = Instant::now();
    while o.running() {
        assert!(start.elapsed() < Duration::from_secs(10), "never done: {}", o.doc.body());
        o.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
    let dir = std::fs::canonicalize(&d).unwrap();
    // As on a terminal, `ls` lists in columns.
    assert!(o.doc.body().contains(&format!("<pre>\n{}\na.txt  sub\n</pre>\nexit status 0", dir.display())), "{}", o.doc.body());
    // Nor are tasks refused there (none links to it).
    keys(&mut e, &["F5"]);
    assert_eq!(e.status, "no tasks here nor in the documents linking here (blocks of shell tagged task)");
}
