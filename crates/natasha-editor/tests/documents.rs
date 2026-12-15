//! The user's documents, in `~/nat`: `first`, anonymous and named documents,
//! their metadata, links between places of them, and what they say about
//! each other. `$NATASHA_HOME` stands for the home directory, a fresh one for
//! this test binary.

use std::path::PathBuf;
use std::sync::Once;
use std::sync::atomic::{AtomicUsize, Ordering};

use natasha_doc::docs::{self, Location};
use natasha_doc::index::{Broken, Index};
use natasha_doc::text::At;
use natasha_editor::{Action, BlockKind, Editor, Markup, Motion, NoLayout, Pos, PromptKind};

fn home() -> PathBuf {
    static INIT: Once = Once::new();
    let dir = std::env::temp_dir().join(format!("natasha-home-{}", std::process::id()));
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

/// Writes a document of `~/nat` (by name), with its metadata.
fn write_doc(name: &str, body: &str) -> PathBuf {
    home();
    let path = docs::doc_path(name, None);
    natasha_doc::files::write(&path, format!("<meta creation=\"2026-01-02T03:04:05+00:00\"/>\n{body}").as_bytes()).unwrap();
    path
}

/// A document outside `~/nat`, a file of its own for each test (they run
/// at once).
fn first(body: &str) -> Editor {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let path = home().join(format!("first-{}.nat", COUNT.fetch_add(1, Ordering::Relaxed)));
    std::fs::write(&path, body).unwrap();
    Editor::open_or_new(&path).unwrap()
}

#[test]
fn the_first_document_is_new_until_saved() {
    let h = home();
    assert_eq!(docs::first(), h.join("nat/first.nat"));
    let mut e = Editor::open_or_new(&docs::first()).unwrap();
    assert_eq!(e.short_name(), "first");
    // A new document has its creation time, but no file yet.
    assert!(e.doc.meta("creation").is_some());
    assert!(!h.join("nat/first.nat").exists());
    typing(&mut e, "hello");
    assert!(e.modified());
    keys(&mut e, &["Ctrl+S"]);
    assert!(!e.modified());
    let saved = std::fs::read_to_string(h.join("nat/first.nat")).unwrap();
    assert!(saved.starts_with("<meta creation=\"") && saved.contains(" modification=\"") && saved.ends_with("/>\nhello"), "{saved}");
    // Metadata is not text: not shown in it.
    assert!(!e.view().plain().contains("creation"));
    // Saved again unchanged: the modification time stays.
    let modified = e.doc.meta("modification").unwrap().to_string();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    keys(&mut e, &["Ctrl+S"]);
    assert_eq!(e.doc.meta("modification"), Some(&*modified));
    // The first document keeps its name.
    e.run(&Action::Rename("other".into()), &NoLayout);
    assert_eq!(e.short_name(), "first");
    keys(&mut e, &["Ctrl+Q"]);
    assert!(e.quit);
}

#[test]
fn anonymous_documents_are_named_by_prompt() {
    let h = home();
    let mut e = first("start\n");
    keys(&mut e, &["Ctrl+T"]);
    assert_eq!(e.depth(), 1);
    let anon = e.name.clone().unwrap();
    assert!(anon.starts_with(h.join("nat")), "{}", anon.display());
    let stamp = docs::short_name(&anon);
    assert!(stamp.len() >= 15 && stamp.chars().take(8).all(|c| c.is_ascii_digit()), "{stamp}");
    typing(&mut e, "anonymous");
    keys(&mut e, &["Ctrl+S"]);
    assert!(anon.exists());
    // Ctrl+R asks for a name: typing goes there.
    keys(&mut e, &["Ctrl+R"]);
    assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Name: "));
    typing(&mut e, "ideax");
    keys(&mut e, &["Backspace", "Left"]);
    typing(&mut e, "s");
    assert_eq!(e.prompt.as_ref().unwrap().text, "idesa");
    keys(&mut e, &["End", "Backspace", "Backspace", "a", "s", "Enter"]);
    assert!(e.prompt.is_none());
    assert_eq!(e.short_name(), "ideas");
    let named = h.join("nat/ideas.nat");
    assert!(named.exists() && !anon.exists(), "{}", e.status);
    assert!(std::fs::read_to_string(&named).unwrap().ends_with("anonymous"));
    // Escape cancels a prompt.
    keys(&mut e, &["Ctrl+R", "x", "Escape"]);
    assert!(e.prompt.is_none());
    assert_eq!(e.short_name(), "ideas");
    // Renaming onto an existing document is refused.
    write_doc("taken", "x\n");
    e.run(&Action::Prompt(PromptKind::Rename), &NoLayout);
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
fn links_go_to_anchors_titles_and_lines() {
    write_doc("target", "<h1>Target</h1>\nSome text here.\n<pre>\nlet x = 1;\n</pre>\nMore <a id=\"spot\"></a>text.\n<h2>Next steps</h2>\n");
    let mut e = first("Go <a href=\"target#spot\">there</a>, <a href=\"target#next-steps\">on</a> or <a href=\"target@2.6\">to a word</a>.\n");
    // A link shows as its text, and clicking it follows it, in a window of
    // its own; this document stays in this one.
    assert!(e.view().plain().starts_with("Go there, on or to a word."), "{}", e.view().plain());
    assert!(e.pointer("Left", 1, 0, 4, &NoLayout));
    assert_eq!((e.depth(), e.status.as_str()), (0, "opened target in a new window"));
    let w = e.windows.pop().expect("a new window");
    assert_eq!((w.short_name(), w.depth()), ("target".to_string(), 0));
    let spot = w.doc.text.text.find("text.").unwrap();
    assert_eq!(w.cursor(), Some(Pos::Text(At::new(spot, 0))));
    // A title is a place by its slug.
    assert!(e.pointer("Left", 1, 0, 11, &NoLayout));
    let w = e.windows.pop().expect("a new window");
    let next = w.doc.text.text.find("Next steps").unwrap();
    assert_eq!(w.cursor(), Some(Pos::Text(At::new(next, 0))));
    // Followed from the menu, here.
    e.run(&Action::Goto("target#spot".into()), &NoLayout);
    assert_eq!((e.depth(), e.cursor()), (1, Some(Pos::Text(At::new(spot, 0)))));
    keys(&mut e, &["Alt+Left"]);
    // A link to a place of this document is gone to here, clicked or not.
    e.run(&Action::GotoInWindow("@1.4".into()), &NoLayout);
    assert_eq!((e.depth(), e.windows.len(), e.cursor()), (0, 0, Some(Pos::Text(At::new(3, 0)))));
    // A line and a character of it.
    e.run(&Action::Goto("target@2.6".into()), &NoLayout);
    let word = e.doc.text.text.find("text here").unwrap();
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(word, 0))));
    // A place that is not there: the status says so.
    e.run(&Action::Goto("#nowhere".into()), &NoLayout);
    assert!(e.status.contains("no place #nowhere"), "{}", e.status);
}

#[test]
fn a_window_showing_a_file_asked_for_goes_there_in_place_of_a_new_one() {
    let shown = write_doc("shown", "<h1>Shown</h1>\nSome text.\nMore <a id=\"spot\"></a>words.\n");
    write_doc("elsewhere", "x\n");
    let mut e = first("To <a href=\"shown#spot\">a spot</a>, <a href=\"shown\">it</a>, <a href=\"elsewhere\">another</a>.\n");
    // A window showing it already.
    let mut w = Editor::open_or_new(&shown).unwrap();
    w.run(&Action::Move(Motion::DocStart), &NoLayout);
    let start = w.cursor();
    // Asked for at a place: that window goes there, as a link followed in
    // it would (back returns), and no other opens.
    e.run(&Action::GotoInWindow("shown#spot".into()), &NoLayout);
    let asked = e.windows.pop().expect("asked for in a window");
    assert!(w.stand_for(&asked, &NoLayout));
    let spot = w.doc.text.text.find("words.").unwrap();
    assert_eq!((w.cursor(), w.depth(), w.status.as_str()), (Some(Pos::Text(At::new(spot, 0))), 0, "raised in place of a new window"));
    keys(&mut w, &["Alt+Left"]);
    assert_eq!(w.cursor(), start);
    // At no place: it stays where it is.
    e.run(&Action::GotoInWindow("shown".into()), &NoLayout);
    assert!(w.stand_for(&e.windows.pop().unwrap(), &NoLayout));
    assert_eq!(w.cursor(), start);
    // Another document is not its own.
    e.run(&Action::GotoInWindow("elsewhere".into()), &NoLayout);
    assert!(!w.stand_for(&e.windows.pop().unwrap(), &NoLayout));
    // Nor a document not asked for in a window.
    assert!(!w.stand_for(&Editor::open_or_new(&shown).unwrap(), &NoLayout));
}

#[test]
fn jumps_inside_a_document_come_back() {
    let mut e = first("Top text.\n<pre>\nlet y = 2;\n</pre>\nBottom <a id=\"end\"></a>text.\n");
    e.run(&Action::Move(Motion::DocStart), &NoLayout);
    let start = e.cursor();
    e.run(&Action::Goto("#end".into()), &NoLayout);
    assert_ne!(e.cursor(), start);
    keys(&mut e, &["Alt+Left"]);
    assert_eq!(e.cursor(), start);
    assert_eq!(e.depth(), 0);
    assert!(!e.quit);
    // Returning from the first document quits.
    keys(&mut e, &["Alt+Left"]);
    assert!(e.quit);
}

#[test]
fn links_are_made_from_the_cursor() {
    let mut e = first("Alpha beta gamma.\n");
    e.run(&Action::Move(Motion::DocStart), &NoLayout);
    keys(&mut e, &["Right", "Right", "Right", "Right", "Right", "Right"]);
    keys(&mut e, &["Ctrl+Shift+L"]);
    let name = e.short_name();
    assert_eq!(e.clipboard, format!("{name}@1.7"));
    // Select "gamma" and make it a link to what was copied (pasted in the prompt).
    keys(&mut e, &["End", "Left"]);
    for _ in 0..5 {
        keys(&mut e, &["Shift+Left"]);
    }
    keys(&mut e, &["Ctrl+K", "Ctrl+V", "Enter"]);
    assert!(e.doc.body().starts_with(&format!("Alpha beta <a href=\"{name}@1.7\">gamma</a>.")), "{}", e.doc.body());
    // Following it goes back to "beta", in the same document.
    let link = e.view().plain().find("gamma").unwrap();
    assert!(e.pointer("Left", 1, 0, link + 1, &NoLayout));
    assert_eq!(e.depth(), 0);
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(6, 0))));
}

fn e_name(e: &Editor) -> PathBuf {
    let n = e.name.clone().unwrap();
    std::fs::canonicalize(&n).unwrap_or(n)
}

#[test]
fn documents_are_opened_by_name_from_nat() {
    let h = home();
    write_doc("opened", "an opened document\n");
    let mut e = first("opening\n");
    let open = |e: &mut Editor, name: &str| {
        keys(e, &["Ctrl+O"]);
        assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Open: "));
        typing(e, name);
        keys(e, &["Ctrl+Enter"]);
        assert!(e.prompt.is_none());
    };
    open(&mut e, "opened");
    assert_eq!(e.depth(), 1);
    assert_eq!(e.name.as_deref(), Some(&*h.join("nat/opened.nat")));
    assert!(e.view().plain().starts_with("an opened document"));
    keys(&mut e, &["Alt+Left"]);
    assert_eq!(e.depth(), 0);
    // A name is one of ~/nat only, not one next to the document opening it.
    let other = h.join("elsewhere");
    std::fs::create_dir_all(other.join("sub")).unwrap();
    std::fs::write(other.join("from.nat"), "from elsewhere\n").unwrap();
    std::fs::write(other.join("beside.nat"), "next to it\n").unwrap();
    std::fs::write(other.join("sub/deep.nat"), "deep\n").unwrap();
    let mut b = Editor::open_or_new(&other.join("from.nat")).unwrap();
    open(&mut b, "beside");
    assert_eq!(b.name.as_deref(), Some(&*h.join("nat/beside.nat")));
    assert!(!h.join("nat/beside.nat").exists());
    keys(&mut b, &["Alt+Left"]);
    // A relative path is next to the document, as in its links.
    for name in ["./beside", "./sub/deep", "./sub/deep.nat", "~/elsewhere/sub/deep"] {
        open(&mut b, name);
        let want = if name.ends_with("beside") { other.join("beside.nat") } else { other.join("sub/deep.nat") };
        assert_eq!(e_name(&b), std::fs::canonicalize(want).unwrap(), "{name}");
        keys(&mut b, &["Alt+Left"]);
    }
    // And so is a new name given as one.
    keys(&mut b, &["Ctrl+R"]);
    typing(&mut b, "./sub/moved");
    keys(&mut b, &["Enter"]);
    assert_eq!(b.short_name(), "~/elsewhere/sub/moved.nat");
    assert!(other.join("sub/moved.nat").exists(), "{}", b.status);
    // In none: a new document of ~/nat.
    open(&mut e, "brand_new");
    assert_eq!(e.name.as_deref(), Some(&*h.join("nat/brand_new.nat")));
    assert!(!h.join("nat/brand_new.nat").exists());
}

#[test]
fn old_documents_open_with_their_code_as_text() {
    let path = write_doc("old", "text\n<pre closed>\nlet x = 1 + 2;\n</pre>\n<pre>\nshow_inline(x);\n</pre>\nmore <code>show_inline(x)</code>\n");
    let mut e = Editor::open_or_new(&path).unwrap();
    assert_eq!(e.view().plain(), "text\nlet x = 1 + 2;\nshow_inline(x);\nmore show_inline(x)\n");
    keys(&mut e, &["Ctrl+S"]);
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.ends_with("text\n<pre>\nlet x = 1 + 2;\nshow_inline(x);\n</pre>\nmore <code>show_inline(x)</code>\n"), "{saved}");
}

#[test]
fn documents_know_what_links_to_them() {
    let dir = home().join("index");
    let at = |n: &str| dir.join(format!("{n}.nat"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(at("a"), "<h1>A</h1>\nTo <a href=\"./b#plan\">b</a>, <a href=\"./b#nope\">nowhere</a>, <a href=\"./c\">c</a>.\n<ul>\n<li><input type=\"checkbox\"/> call</li>\n</ul>\n").unwrap();
    std::fs::write(at("b"), "<h2>Plan</h2>\nBack to <a href=\"./a@1\">a</a>.\n<ul>\n<li><input type=\"checkbox\" checked/> done</li>\n</ul>\n").unwrap();
    let mut index = Index::new(&dir);
    let back: Vec<(String, String)> = index.backlinks(&at("b")).iter().map(|(e, l)| (docs::short_name(&e.path), l.text.clone())).collect();
    assert_eq!(back.len(), 2);
    assert!(back.iter().all(|(_, t)| t == "b" || t == "nowhere"));
    let broken: Vec<(String, Broken)> = index.broken_links().into_iter().map(|(_, l, b)| (l.text.clone(), b)).collect();
    assert_eq!(broken.len(), 2, "{broken:?}");
    assert!(broken.iter().any(|(t, b)| t == "nowhere" && *b == Broken::NoPlace(Location::Anchor("nope".into()))));
    assert!(broken.iter().any(|(t, b)| t == "c" && matches!(b, Broken::NoDocument(_))));
    let open: Vec<&str> = index.open_tasks().iter().map(|(_, t)| t.text.as_str()).collect();
    assert_eq!(open, ["call"]);
    // A new document is read when the index is refreshed.
    std::fs::write(at("c"), "Hi <a href=\"./b\">b</a>\n").unwrap();
    index.refresh();
    assert_eq!(index.backlinks(&at("b")).len(), 3);
    assert_eq!(index.broken_links().len(), 1);
}

#[test]
fn prompts_complete_fuzzily() {
    write_doc("projects/today", "<h1>Plan</h1>\n<a id=\"ideas\"></a>ideas\n");
    write_doc("protocol", "p\n");
    let mut e = first("x\n");
    keys(&mut e, &["Ctrl+O"]);
    typing(&mut e, "prtd");
    let p = e.prompt.as_ref().unwrap();
    assert_eq!(p.choice(), Some("projects/today"));
    assert!(p.matches.iter().all(|m| m.text != "first"), "not the document itself");
    // Tab completes; Enter opens what is chosen.
    keys(&mut e, &["Tab"]);
    assert_eq!(e.prompt.as_ref().unwrap().text, "projects/today");
    keys(&mut e, &["Enter"]);
    assert_eq!(e.short_name(), "projects/today");
    keys(&mut e, &["Alt+Left"]);
    // Up and Down choose among the matches.
    keys(&mut e, &["Ctrl+O"]);
    typing(&mut e, "pro");
    let second = e.prompt.as_ref().unwrap().matches[1].text.clone();
    keys(&mut e, &["Down"]);
    assert_eq!(e.prompt.as_ref().unwrap().choice(), Some(second.as_str()));
    keys(&mut e, &["Up", "Escape"]);
    // Ctrl+Enter answers as typed: a new document, though it matches others.
    keys(&mut e, &["Ctrl+O"]);
    typing(&mut e, "pro");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(e.short_name(), "pro");
    keys(&mut e, &["Alt+Left"]);
    // A document shows its first title, and is found by it.
    keys(&mut e, &["Ctrl+O"]);
    let m = e.prompt.as_ref().unwrap().matches.iter().find(|m| m.text == "projects/today").cloned().unwrap();
    assert_eq!(m.detail.as_deref(), Some("Plan"));
    typing(&mut e, "Plan");
    let m = &e.prompt.as_ref().unwrap().matches[0];
    assert_eq!((m.text.as_str(), m.detail_positions.as_slice()), ("projects/today", &[0, 1, 2, 3][..]));
    keys(&mut e, &["Enter"]);
    assert_eq!(e.short_name(), "projects/today");
    keys(&mut e, &["Alt+Left"]);
    // Links: after `#`, the places of the document named before it.
    keys(&mut e, &["Ctrl+K"]);
    typing(&mut e, "projects/today#id");
    assert_eq!(e.prompt.as_ref().unwrap().choice(), Some("projects/today#ideas"));
    keys(&mut e, &["Escape"]);
    keys(&mut e, &["Ctrl+K"]);
    typing(&mut e, "#pl");
    assert!(e.prompt.as_ref().unwrap().matches.is_empty(), "first has no places");
}

#[test]
fn images_are_offered_from_beside_the_document() {
    let dir = home().join("pictured");
    for f in ["a.png", "sub/b.JPG", ".hidden/c.png", "notes.txt", "deep/1/2/3/d.png"] {
        natasha_doc::files::write(&dir.join(f), b"x").unwrap();
    }
    let mut e = Editor::open_or_new(&dir.join("doc.nat")).unwrap();
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "make-image");
    keys(&mut e, &["Ctrl+Enter"]);
    let names = |e: &Editor| e.prompt.as_ref().unwrap().matches.iter().map(|m| m.text.clone()).collect::<Vec<_>>();
    // The pictures and the directories beside it, not what is in them, nor
    // what is hidden or no picture.
    assert_eq!(names(&e), ["a.png", "deep/", "sub/"]);
    // A path: what is typed answers until a match is chosen (Tab, Down).
    typing(&mut e, "s");
    assert_eq!(e.prompt.as_ref().unwrap().choice(), None);
    // Tab goes into a directory: what is in it is offered then.
    keys(&mut e, &["Tab"]);
    assert_eq!(e.prompt.as_ref().unwrap().text, "sub/");
    assert_eq!(names(&e), ["sub/b.JPG"]);
    keys(&mut e, &["Tab", "Enter"]);
    assert_eq!(e.doc.body(), "<img src=\"sub/b.JPG\"/>");
    // Its file is next to the document.
    assert_eq!(docs::image_path("sub/b.JPG", &e.base_dir()), e.base_dir().join("sub/b.JPG"));
    assert_eq!(docs::image_path("~/x.png", &e.base_dir()), home().join("x.png"));
}

#[test]
fn paths_complete_one_directory_at_a_time() {
    let h = home();
    for f in ["Pictures/cat.png", "Pictures/deep/dog.png", "Public/x.txt", ".secret/y.txt"] {
        natasha_doc::files::write(&h.join(f), b"x").unwrap();
    }
    let mut e = first("paths\n");
    let prompt = |e: &Editor| e.prompt.clone().unwrap();
    let names = |e: &Editor| prompt(e).matches.iter().map(|m| m.text.clone()).collect::<Vec<_>>();
    keys(&mut e, &["Ctrl+O"]);
    typing(&mut e, "~/Pic");
    // A path typed answers until a match is chosen; the best first, the
    // name typed matched in it.
    assert_eq!(prompt(&e).choice(), None);
    assert_eq!(prompt(&e).matches[0].text, "~/Pictures/");
    assert_eq!(prompt(&e).matches[0].positions, [2, 3, 4]);
    assert!(!names(&e).iter().any(|n| n.contains(".secret")), "hidden: {:?}", names(&e));
    // Tab completes it, and what is in it is offered then, not what is
    // under that.
    keys(&mut e, &["Tab"]);
    assert_eq!(prompt(&e).text, "~/Pictures/");
    assert_eq!(names(&e), ["~/Pictures/cat.png", "~/Pictures/deep/"]);
    // Enter then lists the directory typed.
    assert_eq!(prompt(&e).choice(), None);
    keys(&mut e, &["Enter"]);
    assert_eq!(e.listing().map(|l| l.dir.clone()), Some(h.join("Pictures")));
    keys(&mut e, &["Alt+Left", "Ctrl+O"]);
    typing(&mut e, "~/Pictures/ca");
    keys(&mut e, &["Tab", "Enter"]);
    assert!(e.prompt.is_none());
    assert_eq!(e.image(), Some(&*h.join("Pictures/cat.png")));
    keys(&mut e, &["Alt+Left"]);
    // Hidden ones once a dot is typed; a document's name is no path.
    keys(&mut e, &["Ctrl+O"]);
    typing(&mut e, "~/.s");
    assert_eq!(names(&e)[0], "~/.secret/");
    keys(&mut e, &["Escape", "Ctrl+O"]);
    typing(&mut e, "Pic");
    assert!(!names(&e).iter().any(|n| n.contains("Pictures")), "{:?}", names(&e));
    keys(&mut e, &["Escape"]);
    // The directory to tangle in, by its directories.
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "tangle-dir");
    keys(&mut e, &["Enter"]);
    typing(&mut e, "~/P");
    // A directory: what is typed answers until a match is chosen.
    assert_eq!(prompt(&e).choice(), None);
    let mut dirs = names(&e);
    dirs.sort();
    assert_eq!(dirs, ["~/Pictures/", "~/Public/"]);
    keys(&mut e, &["Escape"]);
}

#[test]
fn text_files_are_one_block_of_code() {
    let h = home();
    let dir = h.join("project");
    natasha_doc::files::write(&dir.join(".editorconfig"), b"root = true\n[*.rs]\nindent_style = space\nindent_size = 4\n").unwrap();
    let path = dir.join("main.rs");
    natasha_doc::files::write(&path, b"fn main() {\r\n}\r\n").unwrap();
    let mut e = first("[main](./project/main.rs)\n");
    keys(&mut e, &["Ctrl+O"]);
    typing(&mut e, "./project/main.rs");
    keys(&mut e, &["Enter"]);
    assert!(e.is_text_file(), "{}", e.status);
    assert_eq!((e.depth(), e.short_name().as_str()), (1, "~/project/main.rs"));
    // One block of code, highlighted, and no place out of it.
    let one_block = |e: &Editor| {
        let blocks = &e.view().blocks;
        blocks.len() == 1
            && matches!(blocks[0].kind, BlockKind::Pre { .. })
            && !e.view().stops.iter().any(|s| matches!(s.pos, Pos::Before(_) | Pos::After(_)))
            && e.doc.text.marks.iter().all(|m| matches!(m.kind, Markup::Pre { .. }))
            && e.doc.text.anchors.is_empty()
    };
    assert!(one_block(&e));
    assert_eq!(e.view().plain(), "fn main() {\n}");
    assert!(e.view().blocks[0].runs.iter().any(|r| r.style.syntax.is_some()));
    assert!(!e.modified());
    // Nothing takes a line out of it, nor formats it.
    keys(&mut e, &["Ctrl+Home", "Backspace", "Ctrl+U", "Up", "Left"]);
    assert!(one_block(&e));
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(0, 0))));
    keys(&mut e, &["Ctrl+E"]);
    assert!(e.source.is_none());
    assert_eq!(e.status, "a file of text is only its code, with no markup");
    for a in [Action::AddAnchor("x".into()), Action::MakeBlock("c".into()), Action::Tag("raw".into()), Action::ToggleFold(None)] {
        e.run(&a, &NoLayout);
        assert!(one_block(&e) && !e.modified(), "{a:?}");
    }
    // Edited as code: indented as its .editorconfig says.
    keys(&mut e, &["End", "Enter", "Tab"]);
    typing(&mut e, "let x = 1;");
    assert_eq!(e.doc.text.text, "fn main() {\n    let x = 1;\n}");
    assert!(one_block(&e) && e.modified());
    // Emptied, it is still its block.
    keys(&mut e, &["Ctrl+A", "Backspace"]);
    assert!(one_block(&e));
    keys(&mut e, &["Ctrl+Z"]);
    assert_eq!(e.doc.text.text, "fn main() {\n    let x = 1;\n}");
    // Written as it was: its line ends, a line break after its last line.
    keys(&mut e, &["Ctrl+S"]);
    assert_eq!(e.status, "saved ~/project/main.rs");
    assert_eq!(std::fs::read(&path).unwrap(), b"fn main() {\r\n    let x = 1;\r\n}\r\n");
    assert!(!e.modified());
    keys(&mut e, &["Alt+Left"]);
    assert_eq!(e.depth(), 0);
    // A link to it goes to its line.
    e.run(&Action::Goto("./project/main.rs@2.5".into()), &NoLayout);
    assert_eq!((e.is_text_file(), e.cursor()), (true, Some(Pos::Text(At::new(16, 0)))));
}

#[test]
fn pictures_are_shown_not_edited() {
    let h = home();
    let path = h.join("shown/cat.png");
    natasha_doc::files::write(&path, b"x").unwrap();
    let mut e = first("pictures\n");
    e.run(&Action::OpenDocument("./shown/cat.png".into()), &NoLayout);
    assert_eq!(e.image(), Some(&*path));
    assert!(e.selections().is_empty());
    typing(&mut e, "x");
    keys(&mut e, &["Ctrl+V", "Ctrl+S", "Ctrl+E"]);
    assert_eq!(e.status, "a picture is only shown, not edited");
    assert!(e.doc.text.text.is_empty() && e.source.is_none() && !e.modified());
    assert_eq!(std::fs::read(&path).unwrap(), b"x");
    // Its menu has what can be done with it: going elsewhere.
    e.pointer_outside("Right", 1, &NoLayout);
    let labels: Vec<&str> = e.menu.take().unwrap().into_iter().flatten().map(|i| i.label).collect();
    assert!(labels.contains(&"Open…") && !labels.contains(&"Save") && !labels.contains(&"Rename…"), "{labels:?}");
    keys(&mut e, &["Alt+Left"]);
    assert_eq!(e.depth(), 0);
    // One that is not there is not opened.
    e.run(&Action::OpenDocument("./shown/dog.png".into()), &NoLayout);
    assert_eq!(e.depth(), 0);
    assert!(e.status.ends_with("no such picture"), "{}", e.status);
}

#[test]
fn other_files_are_opened_by_the_system() {
    let h = home();
    let dir = h.join("others");
    let pdf = dir.join("doc.pdf");
    natasha_doc::files::write(&pdf, b"%PDF-1.4\n\x00\x01").unwrap();
    let mut e = first("<a href=\"./others/doc.pdf\">pdf</a>\n");
    let canon = |p: PathBuf| std::fs::canonicalize(&p).unwrap_or(p);
    // Followed to, it is left to xdg-open, the document stays.
    e.run(&Action::Goto("./others/doc.pdf".into()), &NoLayout);
    assert_eq!(e.depth(), 0);
    assert_eq!(e.open_file.take().map(canon), Some(canon(pdf.clone())));
    assert_eq!(e.status, "opened ~/others/doc.pdf with xdg-open");
    // A directory is listed (see `directories.rs`).
    e.run(&Action::OpenDocument("./others".into()), &NoLayout);
    assert_eq!((e.depth(), e.open_file.is_none()), (1, true));
    assert_eq!(e.listing().unwrap().rows.iter().map(|r| r.entry.name.as_str()).collect::<Vec<_>>(), ["..", "doc.pdf"]);
    keys(&mut e, &["Alt+Left"]);
    // A file of text not written yet is a new one, written when saved.
    e.run(&Action::OpenDocument("./others/new.txt".into()), &NoLayout);
    assert!(e.is_text_file() && e.doc.text.text.is_empty());
    typing(&mut e, "hi");
    keys(&mut e, &["Ctrl+S"]);
    assert_eq!(std::fs::read_to_string(dir.join("new.txt")).unwrap(), "hi\n");
}

#[test]
fn commands_are_run_by_name() {
    let mut e = first("x\n");
    let body = e.doc.body();
    keys(&mut e, &["Alt+X"]);
    assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Command: "));
    typing(&mut e, "tgpnl");
    assert_eq!(e.prompt.as_ref().unwrap().choice(), Some("toggle-panel"));
    keys(&mut e, &["Enter"]);
    assert!(e.panel && e.prompt.is_none());
    // A command that asks for more asks it next.
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "open-doc");
    keys(&mut e, &["Enter"]);
    assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Open: "));
    keys(&mut e, &["Escape"]);
    // An unknown one, as typed, runs nothing.
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "zzz");
    keys(&mut e, &["Enter"]);
    assert_eq!(e.status, "no command zzz");
    // Answered, Enter does nothing else (no line break).
    assert_eq!(e.doc.body(), body);
}

#[test]
fn documents_are_tangled_by_command_and_on_save() {
    let h = home();
    let path = h.join("lit/notes.nat");
    natasha_doc::files::write(&path, b"<meta tangle=\"out/main.rs\" lang=\"rust\"/>\n<pre>\nfn main() {}\n</pre>\n<pre lang=\"sh\">\nls\n</pre>\n").unwrap();
    let mut e = Editor::open_or_new(&path).unwrap();
    // The document as it is, saved or not.
    keys(&mut e, &["Ctrl+Home", "Right", "End"]);
    typing(&mut e, " // 1");
    keys(&mut e, &["Ctrl+Shift+T"]);
    assert_eq!(e.status, "tangled 1 file");
    let out = h.join("lit/out/main.rs");
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "fn main() {} // 1\n");
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "tangle");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(e.status, "tangled 1 file (1 unchanged)");
    // Saving tangles only when the document says so.
    typing(&mut e, "2");
    keys(&mut e, &["Ctrl+S"]);
    assert!(e.status.starts_with("saved") && !e.status.contains("tangled"), "{}", e.status);
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "fn main() {} // 1\n");
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "toggle-tangle-on-save");
    keys(&mut e, &["Enter"]);
    assert_eq!(e.status, "saving tangles too");
    // A change of the document, to be saved.
    assert!(e.modified());
    keys(&mut e, &["Ctrl+S"]);
    assert_eq!(e.status, "saved ~/lit/notes.nat; tangled 1 file");
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "fn main() {} // 12\n");
    assert!(std::fs::read_to_string(&path).unwrap().contains(" tangle-on-save=\"yes\""));
    // Without blocks to tangle, nothing is.
    let mut e = first("no code\n");
    keys(&mut e, &["Ctrl+Shift+T"]);
    assert_eq!(e.status, "nothing to tangle");
}

/// The editor of the window the block of shell just run opened: the
/// document of its output.
fn output(e: &mut Editor) -> Editor {
    assert_eq!(e.windows.len(), 1, "{}", e.status);
    e.windows.pop().unwrap()
}

/// Writes what the block of shell writing to `o` prints, until `done` says
/// so of its document (or it ends, when `done` is `None`).
fn poll_until(o: &mut Editor, done: Option<&dyn Fn(&Editor) -> bool>) {
    let start = std::time::Instant::now();
    loop {
        o.poll();
        match done {
            Some(f) if f(o) => return,
            None if !o.running() => return,
            _ => {}
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(10), "it never came: {}", o.doc.body());
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn blocks_of_shell_run_in_the_tangle_directory() {
    let h = home();
    let path = h.join("lit/run.nat");
    let body = "<meta tangle-dir=\"out\"/>\nIntro\n<pre lang=\"sh\">\npwd\necho \"<b>\"\n</pre>\n<pre lang=\"bash\">\necho $BASH_VERSINFO\nexit 2\n</pre>\n<pre lang=\"rust\">\nfn main() {}\n</pre>\n";
    natasha_doc::files::write(&path, body.as_bytes()).unwrap();
    std::fs::create_dir_all(h.join("lit/out")).unwrap();
    let mut e = Editor::open_or_new(&path).unwrap();
    // The block of the cursor: its output, in a window of its own.
    keys(&mut e, &["Ctrl+Home", "Down", "Down"]);
    keys(&mut e, &["Ctrl+Shift+Enter"]);
    assert_eq!(e.status, "running ~/lit/run.nat@2 (sh)");
    assert!(!e.running());
    let mut o = output(&mut e);
    assert!(o.short_name().starts_with("shell/"), "{}", o.short_name());
    assert!(o.running());
    // Not saved yet.
    assert!(o.modified() && !o.name.as_ref().unwrap().exists());
    poll_until(&mut o, None);
    assert_eq!(o.status, "ran ~/lit/run.nat@2: exit status 0");
    let out = std::fs::canonicalize(h.join("lit/out")).unwrap();
    // How it ended, in a paragraph after its output.
    assert_eq!(o.doc.body(), format!("<a href=\"~/lit/run.nat@2\">~/lit/run.nat@2</a>\n<pre>\n{}\n&lt;b&gt;\n</pre>\nexit status 0", out.display()));
    // Its link goes to the block.
    assert_eq!(docs::resolve_target("~/lit/run.nat@2", None), Ok((Some(path.clone()), Location::Line(2, None))));
    // Another shell, by name; how it ended, when not well.
    let bash = e.doc.text.text.find("echo $BASH").unwrap();
    e.run(&Action::Move(Motion::To(Pos::Text(At::new(bash, 0)))), &NoLayout);
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "run-block");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(e.status, "running ~/lit/run.nat@4 (bash)");
    let mut o = output(&mut e);
    poll_until(&mut o, None);
    assert_eq!(o.status, "ran ~/lit/run.nat@4: exit status 2");
    assert!(o.doc.body().starts_with("<a href=\"~/lit/run.nat@4\">~/lit/run.nat@4</a>\n<pre>\n"), "{}", o.doc.body());
    assert!(o.doc.body().ends_with("\n</pre>\nexit status 2"), "{}", o.doc.body());
    // Neither code of another language nor text are run.
    let rust = e.doc.text.text.find("fn main").unwrap();
    e.run(&Action::Move(Motion::To(Pos::Text(At::new(rust, 0)))), &NoLayout);
    keys(&mut e, &["Ctrl+Shift+Enter"]);
    assert_eq!(e.status, "not a block of shell (sh, bash, zsh…)");
    keys(&mut e, &["Ctrl+Home"]);
    keys(&mut e, &["Ctrl+Shift+Enter"]);
    assert_eq!(e.status, "not in a block of code");
    // A directory that is not there.
    std::fs::remove_dir_all(h.join("lit/out")).unwrap();
    keys(&mut e, &["Down"]);
    keys(&mut e, &["Ctrl+Shift+Enter"]);
    assert!(e.status.starts_with("cannot run ~/lit/run.nat@2: cannot run sh in "), "{}", e.status);
    assert!(e.windows.is_empty());
}

#[test]
fn blocks_of_shell_print_as_they_run() {
    let h = home();
    let path = h.join("lit/live.nat");
    natasha_doc::files::write(&path, b"<pre lang=\"sh\">\npwd; echo one; sleep 0.5; echo two\n</pre>\n").unwrap();
    let mut e = Editor::open_or_new(&path).unwrap();
    keys(&mut e, &["Ctrl+Home"]);
    // Without a tangle directory, one is asked for, the home directory first.
    keys(&mut e, &["Ctrl+Shift+Enter"]);
    let p = e.prompt.as_ref().expect("a tangle directory asked for");
    assert_eq!((p.question(), p.choice()), ("Tangle directory: ", Some("~")));
    keys(&mut e, &["Enter"]);
    assert_eq!(e.doc.meta("tangle-dir"), Some("~"));
    assert_eq!(e.status, "running ~/lit/live.nat@1 (sh)");
    let mut o = output(&mut e);
    // What it prints shows as it prints it.
    poll_until(&mut o, Some(&|o: &Editor| o.doc.body().contains("one")));
    let home = std::fs::canonicalize(&h).unwrap();
    // The line printed last ends: what it reads would be typed on the next.
    assert_eq!(o.doc.body(), format!("<a href=\"~/lit/live.nat@1\">~/lit/live.nat@1</a>\n<pre>\n{}\none\n\n</pre>\n", home.display()));
    assert!(o.running());
    // It is read-only: what it prints is all it holds, but for what it
    // reads, typed at its end.
    assert_eq!(o.doc.meta("tags"), Some("read_only"));
    keys(&mut o, &["Ctrl+Home"]);
    typing(&mut o, "typed");
    assert_eq!(o.status, "the output is read-only: what it reads is typed at its end");
    o.run(&Action::Tag("read_only".into()), &NoLayout);
    assert_eq!(o.doc.meta("tags"), Some("read_only"));
    assert!(!o.doc.body().contains("typed"));
    // Away from it (its link followed), it goes on to it.
    o.run(&Action::Goto("~/lit/live.nat@1".into()), &NoLayout);
    assert_eq!(o.short_name(), "~/lit/live.nat");
    poll_until(&mut o, None);
    keys(&mut o, &["Alt+Left"]);
    assert!(o.short_name().starts_with("shell/"));
    assert!(o.doc.body().ends_with("\none\ntwo\n</pre>\nexit status 0"), "{}", o.doc.body());
    // A read-only document runs it in the directory answered, but keeps none.
    let path = h.join("lit/ro.nat");
    natasha_doc::files::write(&path, b"<meta tags=\"read_only\"/>\n<pre lang=\"sh\">\npwd\n</pre>\n").unwrap();
    let mut e = Editor::open_or_new(&path).unwrap();
    keys(&mut e, &["Ctrl+Home", "Ctrl+Shift+Enter", "Enter"]);
    assert_eq!(e.status, "running ~/lit/ro.nat@1 (sh)");
    assert_eq!(e.doc.meta("tangle-dir"), None);
    let mut o = output(&mut e);
    poll_until(&mut o, None);
    assert!(o.doc.body().contains(&format!("<pre>\n{}\n</pre>", home.display())), "{}", o.doc.body());
    // Answered with nothing, nothing runs.
    let path = h.join("lit/none.nat");
    natasha_doc::files::write(&path, b"<pre lang=\"sh\">\ntrue\n</pre>\n").unwrap();
    let mut e = Editor::open_or_new(&path).unwrap();
    keys(&mut e, &["Ctrl+Home", "Ctrl+Shift+Enter", "Ctrl+Enter"]);
    assert_eq!(e.status, "not run: no tangle directory");
    assert_eq!(e.doc.meta("tangle-dir"), None);
    assert!(e.windows.is_empty());
}

/// Runs a command by its name (`Alt+X`).
fn command(e: &mut Editor, name: &str) {
    keys(e, &["Alt+X"]);
    typing(e, name);
    keys(e, &["Ctrl+Enter"]);
}

/// Runs the first block of shell of a document of its own, in the home
/// directory: the editor of its output.
fn run_first(name: &str, script: &str) -> Editor {
    let path = home().join(format!("lit/{name}.nat"));
    let body = format!("<meta tangle-dir=\"~\"/>\n<pre lang=\"sh\">\n{script}\n</pre>\n");
    natasha_doc::files::write(&path, body.as_bytes()).unwrap();
    let mut e = Editor::open_or_new(&path).unwrap();
    keys(&mut e, &["Ctrl+Home", "Ctrl+Shift+Enter"]);
    assert_eq!(e.status, format!("running ~/lit/{name}.nat@1 (sh)"));
    output(&mut e)
}

#[test]
fn what_blocks_of_shell_read_is_typed_in_their_output() {
    let mut o = run_first("ask", "printf 'name? '; read name; echo \"hello $name\"; cat; echo bye");
    poll_until(&mut o, Some(&|o: &Editor| o.doc.body().contains("name? ")));
    // Typed where the cursor is, at the end of the output; Enter sends the
    // line, which stays, and what it prints next goes after it.
    typing(&mut o, "Bobx");
    keys(&mut o, &["Backspace", "Enter"]);
    poll_until(&mut o, Some(&|o: &Editor| o.doc.body().contains("hello")));
    let link = "<a href=\"~/lit/ask.nat@1\">~/lit/ask.nat@1</a>\n";
    assert_eq!(o.doc.body(), format!("{link}<pre>\nname? Bob\nhello Bob\n\n</pre>\n"));
    // Nothing printed is deleted.
    keys(&mut o, &["Backspace"]);
    assert_eq!(o.doc.body(), format!("{link}<pre>\nname? Bob\nhello Bob\n\n</pre>\n"));
    // Pasted, each line is sent: what it prints goes before what is typed.
    o.clipboard = "one\ntwo".into();
    keys(&mut o, &["Ctrl+V"]);
    poll_until(&mut o, Some(&|o: &Editor| o.doc.body().matches("one").count() == 2));
    assert_eq!(o.doc.body(), format!("{link}<pre>\nname? Bob\nhello Bob\none\none\ntwo\n</pre>\n"));
    // Its input ended, what was typed is sent first, and it ends.
    command(&mut o, "send-eof");
    assert_eq!(o.status, "ended the input of ~/lit/ask.nat@1");
    poll_until(&mut o, None);
    assert_eq!(o.status, "ran ~/lit/ask.nat@1: exit status 0");
    assert_eq!(o.doc.body(), format!("{link}<pre>\nname? Bob\nhello Bob\none\none\ntwotwobye\n</pre>\nexit status 0"));
    // Ended, nothing runs there.
    command(&mut o, "interrupt");
    assert_eq!(o.status, "nothing runs here");
}

#[test]
fn blocks_of_shell_are_interrupted() {
    let mut o = run_first("sleepy", "echo ready; sleep 30");
    poll_until(&mut o, Some(&|o: &Editor| o.doc.body().contains("ready")));
    command(&mut o, "interrupt");
    assert_eq!(o.status, "interrupted ~/lit/sleepy.nat@1");
    poll_until(&mut o, None);
    assert_eq!(o.status, "ran ~/lit/sleepy.nat@1: killed by a signal");
    assert!(o.doc.body().ends_with("<pre>\nready\n</pre>\nkilled by a signal"), "{}", o.doc.body());
}

#[test]
fn lines_printed_again_replace_themselves() {
    let mut o = run_first("progress", "printf 'at 10%%'; sleep 0.3; printf '\\rat 100%%\\n'; printf '\\033[1mdone\\033[0m\\n'");
    poll_until(&mut o, None);
    assert!(o.doc.body().ends_with("<pre>\nat 100%\ndone\n</pre>\nexit status 0"), "{}", o.doc.body());
}

#[test]
fn tasks_are_run_by_name_from_the_documents_linking_to_them() {
    let h = home();
    // A project with tasks, and a note of ~/nat linking to it, with a task
    // of its own named as one of the project's.
    let project = h.join("lit/proj/project.nat");
    let body = "<meta tangle-dir=\".\"/>\n<h2>Where</h2>\n<pre lang=\"sh\" tags=\"task\">\npwd\n</pre>\nThen\n<pre lang=\"sh\" tags=\"task\">\necho same\n</pre>\n<pre lang=\"sh\">\necho not a task\n</pre>\n";
    natasha_doc::files::write(&project, body.as_bytes()).unwrap();
    write_doc("tasknote", "See <a href=\"~/lit/proj/project.nat\">the project</a>\n<h2>Where</h2>\n\n<pre lang=\"sh\" tags=\"task\">\npwd\n</pre>\n");
    let mut e = Editor::open_or_new(&project).unwrap();
    // A block of shell can be tagged so (another block, not).
    keys(&mut e, &["Ctrl+End"]);
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "tag");
    keys(&mut e, &["Ctrl+Enter"]);
    assert!(e.prompt.as_ref().unwrap().matches.iter().any(|m| m.text == "task"));
    keys(&mut e, &["Escape"]);
    keys(&mut e, &["F5"]);
    let p = e.prompt.as_ref().expect("a task asked for");
    assert_eq!(p.question(), "Task: ");
    let offered: Vec<(&str, Option<&str>)> = p.matches.iter().map(|m| (m.text.as_str(), m.detail.as_deref())).collect();
    assert_eq!(
        offered,
        [
            ("Where (~/lit/proj/project.nat@2)", Some("~/lit/proj/project.nat@2")),
            ("echo same", Some("~/lit/proj/project.nat@4")),
            ("Where (tasknote@4)", Some("tasknote@4")),
        ]
    );
    // One of the document's runs as its block does, in its tangle directory.
    typing(&mut e, "same");
    keys(&mut e, &["Enter"]);
    assert_eq!(e.status, "running ~/lit/proj/project.nat@4 (sh)");
    let mut o = output(&mut e);
    poll_until(&mut o, None);
    assert!(o.doc.body().contains("<pre>\nsame\n</pre>"), "{}", o.doc.body());
    // One of the document linking to it, in that one's directory.
    keys(&mut e, &["F5"]);
    typing(&mut e, "Where (tasknote@4)");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(e.status, "running tasknote@4 (sh)");
    let mut o = output(&mut e);
    poll_until(&mut o, None);
    let nat = std::fs::canonicalize(h.join("nat")).unwrap();
    assert_eq!(o.doc.body(), format!("<a href=\"tasknote@4\">tasknote@4</a>\n<pre>\n{}\n</pre>\nexit status 0", nat.display()));
    // Not listed, no task.
    keys(&mut e, &["F5"]);
    typing(&mut e, "nothing like it");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(e.status, "no task nothing like it");
    // Without tasks, nothing is asked.
    let mut e = first("no tasks\n");
    keys(&mut e, &["F5"]);
    assert!(e.prompt.is_none());
    assert_eq!(e.status, "no tasks here nor in the documents linking here (blocks of shell tagged task)");
}

#[test]
fn shell_commands_run_where_the_document_is() {
    let h = home();
    let path = h.join("lit/cmd/here.nat");
    natasha_doc::files::write(&path, b"text\n").unwrap();
    std::fs::create_dir_all(h.join("lit/cmd/sub")).unwrap();
    let mut e = Editor::open_or_new(&path).unwrap();
    keys(&mut e, &["F6"]);
    assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Shell command: "));
    typing(&mut e, "pwd; echo \"<$TERM>\"");
    keys(&mut e, &["Enter"]);
    assert!(e.status.starts_with("running pwd; echo \"<$TERM>\" ("), "{}", e.status);
    let mut o = output(&mut e);
    poll_until(&mut o, None);
    let dir = std::fs::canonicalize(h.join("lit/cmd")).unwrap();
    assert_eq!(o.doc.body(), format!("<code>pwd; echo \"&lt;$TERM&gt;\"</code>\n<pre>\n{}\n&lt;dumb&gt;\n</pre>\nexit status 0", dir.display()));
    // In its tangle directory, when it has one; the last command offered
    // first, and chosen while nothing is typed.
    e.run(&Action::SetTangleDir("sub".into()), &NoLayout);
    keys(&mut e, &["F6"]);
    assert_eq!(e.prompt.as_ref().and_then(|p| p.choice()), Some("pwd; echo \"<$TERM>\""));
    keys(&mut e, &["Enter"]);
    let mut o = output(&mut e);
    poll_until(&mut o, None);
    assert!(o.doc.body().contains(&format!("<pre>\n{}/sub\n", dir.display())), "{}", o.doc.body());
    // Nothing typed, nothing runs.
    keys(&mut e, &["F6", "Ctrl+Enter"]);
    assert_eq!(e.status, "no command");
    assert!(e.windows.is_empty());
}

#[test]
fn documents_are_deleted_once_confirmed() {
    let path = write_doc("trash/old", "old\n");
    let mut e = first("start\n");
    let delete = |e: &mut Editor| {
        keys(e, &["Alt+X"]);
        typing(e, "delete-document");
        keys(e, &["Ctrl+Enter"]);
    };
    keys(&mut e, &["Ctrl+O"]);
    typing(&mut e, "trash/old");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(e.short_name(), "trash/old");
    // A question of yes or no: no is chosen, and Enter answers it.
    delete(&mut e);
    let p = e.prompt.as_ref().unwrap();
    assert_eq!((p.question(), p.choice()), ("Delete the document? (y/n) ", Some("no")));
    keys(&mut e, &["Enter"]);
    assert_eq!((e.short_name().as_str(), e.status.as_str()), ("trash/old", "not deleted"));
    // Typing answers at once: n, or anything but y, is no.
    for typed in ["n", "x", "N"] {
        delete(&mut e);
        typing(&mut e, typed);
        assert!(e.prompt.is_none(), "{typed}");
        assert_eq!(e.status, "not deleted");
    }
    // The answers are chosen as other matches are; nothing edits the line.
    delete(&mut e);
    keys(&mut e, &["Down"]);
    assert_eq!(e.prompt.as_ref().unwrap().choice(), Some("yes"));
    keys(&mut e, &["Ctrl+P", "Backspace", "Left", "Tab"]);
    let p = e.prompt.as_ref().unwrap();
    assert_eq!((p.choice(), p.text.as_str()), (Some("no"), ""));
    keys(&mut e, &["Ctrl+N", "Escape"]);
    assert!(e.prompt.is_none() && path.exists());
    // y deletes at once: its file goes, and the document it was visited from is back.
    delete(&mut e);
    typing(&mut e, "y");
    assert!(!path.exists());
    assert_eq!(e.status, "deleted trash/old");
    assert_eq!(e.depth(), 0);
    assert!(e.view().plain().starts_with("start"));
    // A document not saved yet has no file: it is only left. Yes, chosen, answers as well.
    keys(&mut e, &["Ctrl+T"]);
    typing(&mut e, "draft");
    delete(&mut e);
    keys(&mut e, &["Down", "Enter"]);
    assert!(e.status.starts_with("deleted ") && e.depth() == 0, "{}", e.status);
    // The first document is not deleted.
    let mut e = Editor::open_or_new(&docs::first()).unwrap();
    delete(&mut e);
    typing(&mut e, "Y");
    assert_eq!((e.short_name().as_str(), e.status.as_str()), ("first", "the first document is not deleted"));
}

#[test]
fn documents_are_exported_with_those_they_link_to() {
    let h = home();
    let path = h.join("site/index.nat");
    natasha_doc::files::write(&h.join("site/posts/a.nat"), b"<h1>A</h1>\n<a href=\"../index\">home</a>\n").unwrap();
    natasha_doc::files::write(&path, b"<h1 tags=\"sidebar\">Nav</h1>\n<a href=\"./index\">Home</a>\n<h1>Hi</h1>\n<a href=\"./posts/a\">a</a>\n").unwrap();
    let mut e = Editor::open_or_new(&path).unwrap();
    // The document as it is, saved or not.
    keys(&mut e, &["Ctrl+End"]);
    typing(&mut e, "!");
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "export-html");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Export to: "));
    // No directory: none chosen (those beside it only offered), nor to
    // export to.
    assert_eq!(e.prompt.as_ref().unwrap().choice(), None);
    assert!(e.prompt.as_ref().unwrap().matches.iter().all(|m| m.text.ends_with('/')));
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(e.status, "no directory to export to");
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "export-html");
    keys(&mut e, &["Ctrl+Enter"]);
    typing(&mut e, "../public");
    keys(&mut e, &["Enter"]);
    assert_eq!(e.status, "exported 2 pages to ../public");
    assert_eq!(e.doc.meta("export-dir"), Some("../public"));
    let page = std::fs::read_to_string(h.join("public/index.html")).unwrap();
    assert!(page.contains("<a href=\"posts/a.html\">a</a></p>\n<p>!</p>") && page.contains("<nav id=\"sidebar\">"), "{page}");
    let page = std::fs::read_to_string(h.join("public/posts/a.html")).unwrap();
    assert!(page.contains("<a href=\"../index.html\">Home</a>"), "{page}");
    // Next time, the directory it was exported to is offered first.
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "export-html");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(e.prompt.as_ref().unwrap().choice(), Some("../public"));
    keys(&mut e, &["Enter"]);
    assert_eq!(e.status, "exported 2 pages (2 unchanged) to ../public");
}

#[test]
fn urls_are_links_out_of_natasha() {
    let path = write_doc("urls", "<a href=\"https://example.com/a#b\">out</a> <a href=\"mailto:me@example.com\">me</a>\n");
    let index = Index::docs(Some(&path));
    let entry = index.entry(&path).unwrap();
    assert!(entry.links.iter().all(|l| index.check(&path, l).is_none()), "{:?}", index.broken_links());
    let mut e = Editor::open_or_new(&path).unwrap();
    e.run(&Action::Goto("https://example.com/a#b".into()), &NoLayout);
    assert_eq!(e.open_url.take().as_deref(), Some("https://example.com/a#b"));
    assert_eq!(e.status, "opened https://example.com/a#b");
    assert_eq!(e.short_name(), "urls");
}

#[test]
fn links_are_followed_from_the_menu_of_a_right_click() {
    write_doc("menu-target", "<h1>There</h1>\n");
    let mut e = first("Go <a href=\"menu-target\">there</a> or to <a href=\"https://example.com\">a site</a>.\n");
    let labels = |e: &Editor| -> Vec<&str> { e.menu.as_ref().unwrap().iter().flatten().map(|i| i.label).collect() };
    let choose = |e: &mut Editor, label: &str| {
        let item = e.menu.take().unwrap().into_iter().flatten().find(|i| i.label == label).unwrap();
        e.run(&item.action, &NoLayout);
    };
    // A right click does not follow it: the menu does.
    assert!(e.pointer("Right", 1, 0, 4, &NoLayout));
    assert_eq!(e.depth(), 0);
    assert!(!labels(&e).contains(&"Back"));
    choose(&mut e, "Follow Link");
    assert_eq!(e.short_name(), "menu-target");
    // Outside the text, the way back.
    assert!(e.pointer_outside("Right", 1, &NoLayout));
    assert!(labels(&e).contains(&"Back"));
    choose(&mut e, "Back");
    assert_eq!(e.depth(), 0);
    // A URL opens out of Natasha.
    let site = e.view().plain().find("a site").unwrap();
    assert!(e.pointer("Right", 1, 0, site + 2, &NoLayout));
    choose(&mut e, "Open in Browser");
    assert_eq!(e.open_url.as_deref(), Some("https://example.com"));
}

#[test]
fn prompts_need_no_match_chosen() {
    let mut e = first("x\n");
    let choice = |e: &Editor| e.prompt.as_ref().unwrap().choice().map(str::to_string);
    // A directory: what is offered first is chosen while nothing is typed;
    // what is typed answers as it is, though a match begins with it.
    e.run(&Action::SetTangleDir("~/nat".into()), &NoLayout);
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "tangle-dir");
    keys(&mut e, &["Enter"]);
    assert_eq!(choice(&e).as_deref(), Some("~/nat"));
    typing(&mut e, "~");
    assert_eq!(choice(&e), None);
    assert_eq!(e.prompt.as_ref().unwrap().matches[0].text, "~/nat");
    // Down chooses the first, Up from it none again.
    keys(&mut e, &["Down"]);
    assert_eq!(choice(&e).as_deref(), Some("~/nat"));
    keys(&mut e, &["Up"]);
    assert_eq!(choice(&e), None);
    keys(&mut e, &["Enter"]);
    assert_eq!(e.doc.meta("tangle-dir"), Some("~"));
    // A command: the best match is chosen as it is typed, and Up from it
    // chooses none: what is typed answers.
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "tgpnl");
    assert_eq!(choice(&e).as_deref(), Some("toggle-panel"));
    let n = e.prompt.as_ref().unwrap().matches.len();
    keys(&mut e, &["Up"]);
    assert_eq!(choice(&e), None);
    // Up again, from none, the last; Down, none again, then the first.
    keys(&mut e, &["Up"]);
    assert_eq!(e.prompt.as_ref().unwrap().selected, Some(n - 1));
    keys(&mut e, &["Down", "Down"]);
    assert_eq!(choice(&e).as_deref(), Some("toggle-panel"));
    keys(&mut e, &["Up", "Enter"]);
    assert_eq!(e.status, "no command tgpnl");
    assert!(!e.panel);
    // A question of yes or no always has an answer chosen.
    e.name = Some(home().join("nat/doomed.nat"));
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "delete-document");
    keys(&mut e, &["Enter"]);
    assert_eq!(choice(&e).as_deref(), Some("no"));
    keys(&mut e, &["Up"]);
    assert_eq!(choice(&e).as_deref(), Some("yes"));
    keys(&mut e, &["Up"]);
    assert_eq!(choice(&e).as_deref(), Some("no"));
    keys(&mut e, &["Escape"]);
}

#[test]
fn prompts_answer_the_mouse() {
    let mut e = first("x\n");
    keys(&mut e, &["Alt+X"]);
    let selected = |e: &Editor| e.prompt.as_ref().unwrap().selected;
    let n = e.prompt.as_ref().unwrap().matches.len();
    // The wheel chooses among the matches, stopping at the first and the last.
    assert!(e.scroll_matches(2));
    assert_eq!(selected(&e), Some(2));
    assert!(e.scroll_matches(-5));
    assert_eq!(selected(&e), Some(0));
    assert!(!e.scroll_matches(-1));
    assert!(e.scroll_matches(1000));
    assert_eq!(selected(&e), Some(n - 1));
    // With none chosen, turned down, from the first; turned up, nothing.
    keys(&mut e, &["Down"]);
    assert_eq!(selected(&e), None);
    assert!(!e.scroll_matches(-1));
    assert!(e.scroll_matches(1));
    assert_eq!(selected(&e), Some(0));
    // A click on its text places its cursor (past it, at its end).
    typing(&mut e, "tgpnl");
    assert!(e.pointer_prompt("Left", 2));
    assert_eq!(e.prompt.as_ref().unwrap().cursor, 2);
    assert!(e.pointer_prompt("Left", 99));
    assert_eq!(e.prompt.as_ref().unwrap().cursor, 5);
    assert!(!e.pointer_prompt("Right", 0));
    // A click on a match answers with it, whichever is chosen.
    let p = e.prompt.as_ref().unwrap();
    let panel = p.matches.iter().position(|m| m.text == "toggle-panel").unwrap();
    assert!(!e.pointer_match("Left", p.matches.len(), &NoLayout));
    assert!(e.pointer_match("Left", panel, &NoLayout));
    assert!(e.panel && e.prompt.is_none());
    // Without a question, nothing.
    assert!(!e.pointer_match("Left", 0, &NoLayout));
    assert!(!e.pointer_prompt("Left", 0));
    assert!(!e.scroll_matches(1));
    // Characters, not bytes.
    keys(&mut e, &["Ctrl+R"]);
    typing(&mut e, "ação");
    assert!(e.pointer_prompt("Left", 2));
    assert_eq!(e.prompt.as_ref().unwrap().cursor, "aç".len());
}
