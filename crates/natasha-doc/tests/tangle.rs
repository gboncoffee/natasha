//! Tangling: blocks of code written to the files they name, joined across
//! documents. `$NATASHA_HOME` stands for the home directory, a fresh one for
//! this test binary.

use std::path::{Path, PathBuf};
use std::sync::Once;

use natasha_doc::editorconfig::{self, Indent};
use natasha_doc::tangle::{self, Outcome};
use natasha_doc::{Document, files};

fn home() -> PathBuf {
    static INIT: Once = Once::new();
    let dir = std::env::temp_dir().join(format!("natasha-tangle-{}", std::process::id()));
    INIT.call_once(|| {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: set once, before any test reads the environment.
        unsafe { std::env::set_var("NATASHA_HOME", &dir) };
    });
    dir
}

/// Writes a document and reads it back.
fn doc(path: &Path, src: &str) -> (Option<PathBuf>, Document) {
    files::write(path, src.as_bytes()).unwrap();
    (Some(path.to_path_buf()), Document::open(path).unwrap())
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn files_join_the_blocks_of_every_document_going_to_them() {
    let h = home();
    let out = h.join("calc");
    let meta = format!("<meta tangle-dir=\"{}\" tangle=\"src/main.rs\" lang=\"rust\"/>\n", out.display());
    let intro = doc(
        &h.join("nat/calc/01-intro.nat"),
        &format!(
            "{meta}<h1>Calc</h1>\nThe program starts here:\n<pre>\nfn main() {{\n    run();\n}}\n</pre>\nBuilt with:\n<pre lang=\"sh\">\ncargo build\n</pre>\n<pre lang=\"toml\" tangle=\"Cargo.toml\">\n[package]\nname = \"calc\"\n</pre>\n<pre tangle=\"no\">\nfn not_this() {{}}\n</pre>\n"
        ),
    );
    // Another document of the project, after it by name.
    doc(&h.join("nat/calc/02-run.nat"), &format!("{meta}<pre lang=\"rust\">\nfn run() {{}}\n</pre>\n"));
    let done = tangle::tangle(&[intro.clone()]).unwrap();
    let paths: Vec<&Path> = done.iter().map(|(f, _)| f.path.as_path()).collect();
    assert_eq!(paths, [out.join("Cargo.toml").as_path(), out.join("src/main.rs").as_path()]);
    assert!(done.iter().all(|(_, r)| *r == Ok(Outcome::Written)));
    // The blocks of both documents, a blank line between them; not the shell nor the excluded one.
    assert_eq!(read(&out.join("src/main.rs")), "fn main() {\n    run();\n}\n\nfn run() {}\n");
    assert_eq!(read(&out.join("Cargo.toml")), "[package]\nname = \"calc\"\n");
    assert_eq!(done[1].0.from.len(), 2);
    // Tangled again, nothing changed: not written again.
    let modified = std::fs::metadata(out.join("src/main.rs")).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    let done = tangle::tangle(&[intro]).unwrap();
    assert!(done.iter().all(|(_, r)| *r == Ok(Outcome::Unchanged)));
    assert_eq!(std::fs::metadata(out.join("src/main.rs")).unwrap().modified().unwrap(), modified);
}

#[test]
fn files_are_relative_to_the_document_and_shared_with_those_next_to_it() {
    let h = home();
    let dir = h.join("elsewhere/proj");
    // No language given: every block goes to the default file.
    let a = doc(&dir.join("a.nat"), "<meta tangle=\"out/all.txt\"/>\n<pre lang=\"sh\">\necho a\n</pre>\n<pre lang=\"py\">\nprint(1)\n</pre>\n");
    doc(&dir.join("b.nat"), "<pre tangle=\"./out/../out/all.txt\">\necho b\n</pre>\n");
    // The version being edited, not the one of its file.
    let mut edited = a.1.clone();
    edited.text.text = edited.text.text.replace("echo a", "echo A");
    tangle::tangle(&[(a.0.clone(), edited)]).unwrap();
    assert_eq!(read(&dir.join("out/all.txt")), "echo A\n\nprint(1)\n\necho b\n");
    // `~/` is in the home directory.
    let c = doc(&dir.join("c.nat"), "<pre tangle=\"~/home.txt\">\nhome\n</pre>\n");
    tangle::tangle(&[c]).unwrap();
    assert_eq!(read(&h.join("home.txt")), "home\n");
}

#[test]
fn files_are_shared_with_the_documents_linked_to() {
    let h = home();
    let dir = h.join("linked");
    let meta = "<meta tangle-dir=\"~/linked/out\" tangle=\"all.txt\"/>\n";
    let index = doc(&dir.join("index.nat"), &format!("{meta}See <a href=\"./parts/part\">the part</a>.\n<pre>\nfrom index\n</pre>\n"));
    let part = doc(&dir.join("parts/part.nat"), &format!("{meta}Up to <a href=\"../index.nat\">the index</a>.\n<pre>\nfrom part\n</pre>\n"));
    // Not next to each other, but one links to the other: either is the whole file.
    for d in [index, part] {
        let _ = std::fs::remove_file(dir.join("out/all.txt"));
        tangle::tangle(&[d]).unwrap();
        assert_eq!(read(&dir.join("out/all.txt")), "from index\n\nfrom part\n");
    }
}

#[test]
fn documents_are_not_tangled_to() {
    let h = home();
    let dir = h.join("refuse");
    let a = doc(&dir.join("a.nat"), "<pre tangle=\"b.nat\">\nx\n</pre>\n");
    doc(&dir.join("b.nat"), "b\n");
    let e = tangle::tangle(&[a]).unwrap_err();
    assert!(e.contains("is a document"), "{e}");
    assert_eq!(read(&dir.join("b.nat")), "b\n");
    // Only documents are tangled: not a file showing their markup.
    let readme = doc(&dir.join("README.md"), "<pre tangle=\"out.txt\">\nx\n</pre>\n");
    let e = tangle::tangle(&[readme]).unwrap_err();
    assert!(e.contains("not a document"), "{e}");
    assert!(!dir.join("out.txt").exists());
    // A relative file needs the document to have one.
    let new = Document::parse("<pre tangle=\"x.rs\">\nx\n</pre>\n").unwrap();
    let e = tangle::tangle(&[(None, new)]).unwrap_err();
    assert!(e.contains("no file"), "{e}");
    // Nothing to tangle: no file.
    let plain = Document::parse("<pre lang=\"rust\">\nx\n</pre>\n").unwrap();
    assert!(tangle::tangle(&[(None, plain)]).unwrap().is_empty());
}

#[test]
fn editorconfig_files_say_how_files_are_indented() {
    let h = home();
    let dir = h.join("ec");
    // Not read: above the one saying it is the root.
    files::write(&h.join(".editorconfig"), b"[*]\nindent_style = tab\n").unwrap();
    files::write(
        &dir.join(".editorconfig"),
        b"root = true\n\n[{*.{c,py},SConstruct}]\nindent_style = space\nindent_size = 4\n\n[*.go]\nindent_style = tab\n\n[{Makefile,*.mk}]\nindent_style = tab\nindent_size = 8\n\n[*.rs]\nmax_line_length = 100\nindent_size = tab\ntab_width = 3\n",
    )
    .unwrap();
    files::write(&dir.join("sub/.editorconfig"), b"[*.py]\nindent_size = 2\n").unwrap();
    let c = editorconfig::of(&dir.join("src/main.c"));
    assert_eq!((c.indent, c.indent_size, c.tab_width), (Indent::Spaces, 4, 4));
    assert_eq!(editorconfig::of(&dir.join("SConstruct")).indent_size, 4);
    let go = editorconfig::of(&dir.join("main.go"));
    assert_eq!((go.indent, go.indent_size, go.tab_width), (Indent::Tab, 4, 4));
    let mk = editorconfig::of(&dir.join("Makefile"));
    assert_eq!((mk.indent, mk.indent_size, mk.tab_width), (Indent::Tab, 8, 8));
    let rs = editorconfig::of(&dir.join("x.rs"));
    assert_eq!((rs.indent, rs.indent_size, rs.tab_width, rs.max_line_length), (Indent::Spaces, 3, 3, Some(100)));
    // The nearest file says last.
    assert_eq!(editorconfig::of(&dir.join("sub/a.py")).indent_size, 2);
    // Nothing said: as without them.
    assert_eq!(editorconfig::of(&dir.join("notes.txt")), editorconfig::Config::default());
}

#[test]
fn files_are_tangled_as_their_editorconfig_says() {
    let h = home();
    let dir = h.join("ec-tangle");
    files::write(
        &dir.join("out/.editorconfig"),
        b"root = true\n[*.bat]\nend_of_line = crlf\ntrim_trailing_whitespace = true\n[*.txt]\ninsert_final_newline = false\ncharset = utf-8-bom\n",
    )
    .unwrap();
    let d = doc(
        &dir.join("a.nat"),
        "<meta tangle-dir=\"out\"/>\n<pre tangle=\"run.bat\">\necho a   \necho b\n</pre>\n<pre tangle=\"note.txt\">\nnote\n</pre>\n",
    );
    let done = tangle::tangle(&[d.clone()]).unwrap();
    assert!(done.iter().all(|(_, r)| *r == Ok(Outcome::Written)));
    assert_eq!(std::fs::read(dir.join("out/run.bat")).unwrap(), b"echo a\r\necho b\r\n");
    assert_eq!(std::fs::read(dir.join("out/note.txt")).unwrap(), "\u{feff}note".as_bytes());
    // What is written is compared: tangled again, nothing changed.
    let done = tangle::tangle(&[d]).unwrap();
    assert!(done.iter().all(|(_, r)| *r == Ok(Outcome::Unchanged)), "{done:?}");
    // A block's file, as the document says.
    let (_, doc) = doc(&dir.join("b.nat"), "<meta tangle-dir=\"out\" tangle=\"main.c\" lang=\"c\"/>\n<pre>\nx\n</pre>\n");
    let meta = &doc.meta;
    assert_eq!(tangle::target(Some(&dir.join("b.nat")), meta, "", ""), Some(dir.join("out/main.c")));
    assert_eq!(tangle::target(Some(&dir.join("b.nat")), meta, "sh", ""), None);
    assert_eq!(tangle::target(None, meta, "", ""), None);
}
