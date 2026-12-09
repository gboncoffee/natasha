//! The user's documents, in `~/sw`: `first`, anonymous and named documents,
//! their metadata, links between places of them, and what they say about
//! each other. `$SW_HOME` stands for the home directory, a fresh one for
//! this test binary.

use std::path::PathBuf;
use std::sync::Once;

use sw_doc::docs::{self, Location};
use sw_doc::index::{Broken, Index};
use sw_doc::text::At;
use sw_editor::{Action, Editor, Motion, NoLayout, Pos, PromptKind};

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
    sw_doc::files::write(&path, format!("<meta creation=\"2026-01-02T03:04:05+00:00\"/>\n{body}").as_bytes()).unwrap();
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
    assert_eq!(docs::first(), h.join("sw/first.sw"));
    let mut e = Editor::open_or_new(&docs::first()).unwrap();
    assert_eq!(e.short_name(), "first");
    // A new document has its creation time, but no file yet.
    assert!(e.doc.meta("creation").is_some());
    assert!(!h.join("sw/first.sw").exists());
    typing(&mut e, "hello");
    assert!(e.modified());
    keys(&mut e, &["Ctrl+S"]);
    assert!(!e.modified());
    let saved = std::fs::read_to_string(h.join("sw/first.sw")).unwrap();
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
    assert!(anon.starts_with(h.join("sw")), "{}", anon.display());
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
    let named = h.join("sw/ideas.sw");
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
    // A link shows as its text, and clicking it follows it.
    assert!(e.view().plain().starts_with("Go there, on or to a word."), "{}", e.view().plain());
    assert!(e.pointer("Left", 1, 0, 4, &NoLayout));
    assert_eq!(e.short_name(), "target");
    let spot = e.doc.text.text.find("text.").unwrap();
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(spot, 0))));
    keys(&mut e, &["Alt+Left"]);
    assert_eq!(e.depth(), 0);
    // A title is a place by its slug.
    assert!(e.pointer("Left", 1, 0, 11, &NoLayout));
    let next = e.doc.text.text.find("Next steps").unwrap();
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(next, 0))));
    keys(&mut e, &["Alt+Left"]);
    // A line and a character of it.
    e.run(&Action::Goto("target@2.6".into()), &NoLayout);
    let word = e.doc.text.text.find("text here").unwrap();
    assert_eq!(e.cursor(), Some(Pos::Text(At::new(word, 0))));
    // A place that is not there: the status says so.
    e.run(&Action::Goto("#nowhere".into()), &NoLayout);
    assert!(e.status.contains("no place #nowhere"), "{}", e.status);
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
fn documents_are_opened_by_name_from_sw() {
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
    assert_eq!(e.name.as_deref(), Some(&*h.join("sw/opened.sw")));
    assert!(e.view().plain().starts_with("an opened document"));
    keys(&mut e, &["Alt+Left"]);
    assert_eq!(e.depth(), 0);
    // A name is one of ~/sw only, not one next to the document opening it.
    let other = h.join("elsewhere");
    std::fs::create_dir_all(other.join("sub")).unwrap();
    std::fs::write(other.join("from.sw"), "from elsewhere\n").unwrap();
    std::fs::write(other.join("beside.sw"), "next to it\n").unwrap();
    std::fs::write(other.join("sub/deep.sw"), "deep\n").unwrap();
    let mut b = Editor::open_or_new(&other.join("from.sw")).unwrap();
    open(&mut b, "beside");
    assert_eq!(b.name.as_deref(), Some(&*h.join("sw/beside.sw")));
    assert!(!h.join("sw/beside.sw").exists());
    keys(&mut b, &["Alt+Left"]);
    // A relative path is next to the document, as in its links.
    for name in ["./beside", "./sub/deep", "./sub/deep.sw", "~/elsewhere/sub/deep"] {
        open(&mut b, name);
        let want = if name.ends_with("beside") { other.join("beside.sw") } else { other.join("sub/deep.sw") };
        assert_eq!(e_name(&b), std::fs::canonicalize(want).unwrap(), "{name}");
        keys(&mut b, &["Alt+Left"]);
    }
    // And so is a new name given as one.
    keys(&mut b, &["Ctrl+R"]);
    typing(&mut b, "./sub/moved");
    keys(&mut b, &["Enter"]);
    assert_eq!(b.short_name(), "~/elsewhere/sub/moved.sw");
    assert!(other.join("sub/moved.sw").exists(), "{}", b.status);
    // In none: a new document of ~/sw.
    open(&mut e, "brand_new");
    assert_eq!(e.name.as_deref(), Some(&*h.join("sw/brand_new.sw")));
    assert!(!h.join("sw/brand_new.sw").exists());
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
    let at = |n: &str| dir.join(format!("{n}.sw"));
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
        sw_doc::files::write(&dir.join(f), b"x").unwrap();
    }
    let mut e = Editor::open_or_new(&dir.join("doc.sw")).unwrap();
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "make-image");
    keys(&mut e, &["Ctrl+Enter"]);
    let names: Vec<String> = e.prompt.as_ref().unwrap().matches.iter().map(|m| m.text.clone()).collect();
    for n in ["a.png", "sub/b.JPG"] {
        assert!(names.contains(&n.to_string()), "{n} in {names:?}");
    }
    assert_eq!(names.len(), 2, "{names:?}");
    typing(&mut e, "b");
    keys(&mut e, &["Enter"]);
    assert_eq!(e.doc.body(), "<img src=\"sub/b.JPG\"/>");
    // Its file is next to the document.
    assert_eq!(docs::image_path("sub/b.JPG", &e.base_dir()), e.base_dir().join("sub/b.JPG"));
    assert_eq!(docs::image_path("~/x.png", &e.base_dir()), home().join("x.png"));
}

#[test]
fn commands_are_run_by_name() {
    let mut e = first("x\n");
    keys(&mut e, &["Alt+X"]);
    assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Command: "));
    typing(&mut e, "tgpnl");
    assert_eq!(e.prompt.as_ref().unwrap().choice(), Some("toggle-panel"));
    keys(&mut e, &["Enter"]);
    assert!(e.panel && e.prompt.is_none());
    // A command that asks for more asks it next.
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "open");
    keys(&mut e, &["Enter"]);
    assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Open: "));
    keys(&mut e, &["Escape"]);
    // An unknown one, as typed, runs nothing.
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "zzz");
    keys(&mut e, &["Enter"]);
    assert_eq!(e.status, "no command zzz");
}

#[test]
fn documents_are_tangled_by_command_and_on_save() {
    let h = home();
    let path = h.join("lit/notes.sw");
    sw_doc::files::write(&path, b"<meta tangle=\"out/main.rs\" lang=\"rust\"/>\n<pre>\nfn main() {}\n</pre>\n<pre lang=\"sh\">\nls\n</pre>\n").unwrap();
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
    assert_eq!(e.status, "saved ~/lit/notes.sw; tangled 1 file");
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "fn main() {} // 12\n");
    assert!(std::fs::read_to_string(&path).unwrap().contains(" tangle-on-save=\"yes\""));
    // Without blocks to tangle, nothing is.
    let mut e = first("no code\n");
    keys(&mut e, &["Ctrl+Shift+T"]);
    assert_eq!(e.status, "nothing to tangle");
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
    let path = h.join("site/index.sw");
    sw_doc::files::write(&h.join("site/posts/a.sw"), b"<h1>A</h1>\n<a href=\"../index\">home</a>\n").unwrap();
    sw_doc::files::write(&path, b"<h1 tags=\"sidebar\">Nav</h1>\n<a href=\"./index\">Home</a>\n<h1>Hi</h1>\n<a href=\"./posts/a\">a</a>\n").unwrap();
    let mut e = Editor::open_or_new(&path).unwrap();
    // The document as it is, saved or not.
    keys(&mut e, &["Ctrl+End"]);
    typing(&mut e, "!");
    keys(&mut e, &["Alt+X"]);
    typing(&mut e, "export-html");
    keys(&mut e, &["Ctrl+Enter"]);
    assert_eq!(e.prompt.as_ref().map(|p| p.question()), Some("Export to: "));
    // No directory: none to offer, nor to export to.
    assert!(e.prompt.as_ref().unwrap().matches.is_empty());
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
fn urls_are_links_out_of_the_software() {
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
    // A URL opens out of The Software.
    let site = e.view().plain().find("a site").unwrap();
    assert!(e.pointer("Right", 1, 0, site + 2, &NoLayout));
    choose(&mut e, "Open in Browser");
    assert_eq!(e.open_url.as_deref(), Some("https://example.com"));
}

#[test]
fn prompts_answer_the_mouse() {
    let mut e = first("x\n");
    keys(&mut e, &["Alt+X"]);
    let selected = |e: &Editor| e.prompt.as_ref().unwrap().selected;
    let n = e.prompt.as_ref().unwrap().matches.len();
    // The wheel chooses among the matches, stopping at the first and the last.
    assert!(e.scroll_matches(2));
    assert_eq!(selected(&e), 2);
    assert!(e.scroll_matches(-5));
    assert_eq!(selected(&e), 0);
    assert!(!e.scroll_matches(-1));
    assert!(e.scroll_matches(1000));
    assert_eq!(selected(&e), n - 1);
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
