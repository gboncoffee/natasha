//! Exporting a document and those it links to as a website: pages at the
//! paths of their documents, the root's sidebar and icon on every page, the
//! files they link to copied. `$SW_HOME` stands for the home directory, a
//! fresh one for this test binary.

use std::path::{Path, PathBuf};
use std::sync::Once;

use sw_doc::{Document, export, files, site};

fn home() -> PathBuf {
    static INIT: Once = Once::new();
    let dir = std::env::temp_dir().join(format!("sw-site-{}", std::process::id()));
    INIT.call_once(|| {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: set once, before any test reads the environment.
        unsafe { std::env::set_var("SW_HOME", &dir) };
    });
    dir
}

fn write(path: &Path, src: &str) {
    files::write(path, src.as_bytes()).unwrap();
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

/// The part of a page between two tags.
fn between<'a>(html: &'a str, open: &str, close: &str) -> &'a str {
    let s = html.find(open).unwrap_or_else(|| panic!("no {open} in {html}")) + open.len();
    let e = s + html[s..].find(close).unwrap();
    &html[s..e]
}

/// A site: `index` (with a sidebar and an icon, out of its directory),
/// `posts/a` (with neither), `posts/b` (with a sidebar of its own), a
/// picture, a PDF, another picture out of the site's directory, of the same
/// name as the icon, and a document out of it.
fn site(root: &Path) -> PathBuf {
    let index = root.join("index.sw");
    write(
        &index,
        "<h2>@sidebar</h2>\n\
         Gabriel\n\
         \n\
         <ul>\n<li><a href=\"./index\">Home</a></li>\n<li><a href=\"https://git.example.com/\">Git</a></li>\n</ul>\n\
         Posts/\n\
         <ul>\n<li><a href=\"./posts/a\">A</a></li>\n</ul>\n\
         <h2>@favicon</h2>\n\
         <img src=\"../icons/fav.png\"/>\n\
         <h1>Hello</h1>\n\
         See <a href=\"./posts/a#later\">the post</a>, <a href=\"./cv.pdf\">my CV</a> and <a href=\"../outside\">elsewhere</a>.\n\
         <img src=\"pics/me.png\" alt=\"Me\"/>\n\
         <img src=\"../other/fav.png\" alt=\"Other\"/>\n",
    );
    write(
        &root.join("posts/a.sw"),
        "<h1>A post</h1>\nBack <a href=\"../index\">home</a>, on to <a href=\"./b\">b</a>.\n<h2>Later</h2>\n<a href=\"#later\">here</a>\n",
    );
    write(&root.join("posts/b.sw"), "<h1>@sidebar</h1>\n<a href=\"./a\">only a</a>\n<h1>B</h1>\nb\n");
    write(&root.join("pics/me.png"), "me");
    write(&root.join("cv.pdf"), "cv");
    write(&root.join("not-linked.sw"), "<h1>Not linked</h1>\n");
    let above = root.parent().unwrap();
    write(&above.join("outside.sw"), "<h1>Out</h1>\n");
    write(&above.join("icons/fav.png"), "fav");
    write(&above.join("other/fav.png"), "other");
    index
}

#[test]
fn a_document_and_those_it_links_to_are_pages() {
    let root = home().join("site");
    let index = site(&root);
    let out = home().join("public");
    let doc = Document::open(&index).unwrap();
    let report = site::export(&index, &doc, &out).unwrap();

    let mut pages: Vec<_> = report.pages.iter().map(|(p, w)| (p.to_str().unwrap(), *w)).collect();
    pages.sort();
    assert_eq!(pages, [("index.html", true), ("posts/a.html", true), ("posts/b.html", true)]);
    assert!(!out.join("not-linked.html").exists());
    // Files out of the root's directory are in `files/`, by their names.
    let mut copied: Vec<_> = report.files.iter().map(|(p, _)| p.to_str().unwrap()).collect();
    copied.sort();
    assert_eq!(copied, ["cv.pdf", "files/fav-2.png", "files/fav.png", "pics/me.png"]);
    assert_eq!(read(&out.join("pics/me.png")), "me");
    assert_eq!(read(&out.join("cv.pdf")), "cv");
    assert_eq!(read(&out.join("files/fav.png")), "fav");
    assert_eq!(read(&out.join("files/fav-2.png")), "other");

    // The root: its special sections are its sidebar and its icon, not its text.
    let html = read(&out.join("index.html"));
    assert!(html.contains("<title>Hello</title>"), "{html}");
    assert!(html.contains("<link rel=\"icon\" href=\"files/fav.png\">"), "{html}");
    let nav = between(&html, "<nav id=\"sidebar\">", "</nav>");
    // A list right after a paragraph is a directory named by it; after an
    // empty line, a list. A link to the page itself is marked.
    assert!(nav.starts_with("\n<p>Gabriel</p>\n\n<ul><li><a href=\"index.html\" aria-current=\"page\">Home</a></li>"), "{nav}");
    assert!(nav.contains("<a href=\"https://git.example.com/\">Git</a>"), "{nav}");
    assert!(nav.contains("<details><summary>Posts/</summary>\n<ul><li><a href=\"posts/a.html\">A</a></li></ul></details>"), "{nav}");
    assert!(nav.ends_with("<button id=\"themetoggle\" type=\"button\" hidden>Toggle dark mode</button>\n"), "{nav}");
    let main = between(&html, "<main>", "</main>");
    assert!(!main.contains("@sidebar") && !main.contains("@favicon") && !main.contains("Posts"), "{main}");
    assert!(main.contains("<a href=\"posts/a.html#later\">the post</a>"), "{main}");
    assert!(main.contains("<a href=\"cv.pdf\">my CV</a>"), "{main}");
    assert!(main.contains("<img src=\"pics/me.png\" alt=\"Me\">") && main.contains("<img src=\"files/fav-2.png\" alt=\"Other\">"), "{main}");
    // A document out of the root's directory: only its text, and said so.
    assert!(main.contains(" and elsewhere."), "{main}");
    assert_eq!(report.skipped.len(), 1, "{:?}", report.skipped);
    assert_eq!((report.skipped[0].from.as_str(), report.skipped[0].target.as_str()), ("index.sw", "../outside"));

    // A page without a sidebar or an icon has the root's, its links from it;
    // the directory linking to it is open.
    let html = read(&out.join("posts/a.html"));
    assert!(html.contains("<link rel=\"icon\" href=\"../files/fav.png\">"), "{html}");
    let nav = between(&html, "<nav id=\"sidebar\">", "</nav>");
    assert!(nav.contains("<a href=\"../index.html\">Home</a>"), "{nav}");
    assert!(nav.contains("<details open><summary>Posts/</summary>\n<ul><li><a href=\"a.html\" aria-current=\"page\">A</a></li></ul></details>"), "{nav}");
    let main = between(&html, "<main>", "</main>");
    assert!(main.contains("<a href=\"../index.html\">home</a>") && main.contains("<a href=\"b.html\">b</a>"), "{main}");
    assert!(main.contains("<h2 id=\"later\">Later</h2>") && main.contains("<a href=\"#later\">here</a>"), "{main}");

    // One with a sidebar of its own has it.
    let html = read(&out.join("posts/b.html"));
    let nav = between(&html, "<nav id=\"sidebar\">", "</nav>");
    assert!(nav.contains("<a href=\"a.html\">only a</a>") && !nav.contains("Home"), "{nav}");
    assert!(html.contains("<title>B</title>"), "{html}");

    // Again: nothing changed, nothing written.
    let again = site::export(&index, &doc, &out).unwrap();
    assert!(again.pages.iter().chain(&again.files).all(|(_, written)| !written), "{again:?}");
    assert_eq!(again.summary(), "3 pages and 4 files (7 unchanged); 1 link not exported");
}

#[test]
fn a_site_exported_where_it_is_keeps_its_files() {
    let root = home().join("here");
    let index = site(&root);
    let doc = Document::open(&index).unwrap();
    let report = site::export(&index, &doc, &root).unwrap();
    // Its own are not copied; those out of it are, to `files/`.
    let written: Vec<_> = report.files.iter().filter(|(_, w)| *w).map(|(p, _)| p.to_str().unwrap()).collect();
    assert_eq!(written, ["files/fav.png", "files/fav-2.png"]);
    assert_eq!(read(&root.join("pics/me.png")), "me");
    // Those copies are not taken for others the next time.
    let again = site::export(&index, &doc, &root).unwrap();
    assert!(again.files.iter().all(|(_, w)| !w), "{again:?}");
    assert!(again.files.iter().any(|(p, _)| p == Path::new("files/fav.png")) && !root.join("files/fav-3.png").exists());
    assert!(read(&root.join("index.html")).contains("<h1 id=\"hello\">Hello</h1>"));
}

#[test]
fn a_page_alone_has_its_sidebar_and_icon() {
    let doc = Document::parse("<h1>@favicon</h1>\n<a href=\"./i.png\">icon</a>\n<h1>T</h1>\nt\n<h2>@sidebar</h2>\n<a href=\"notes\">Notes</a>\n").unwrap();
    let html = export::to_html(&doc.text, "T");
    assert!(html.contains("<link rel=\"icon\" href=\"./i.png\">"), "{html}");
    assert!(html.contains("<body class=\"sidebar\">\n<nav id=\"sidebar\">\n<p><a href=\"notes.html\">Notes</a></p>\n<button id=\"themetoggle\""), "{html}");
    assert!(between(&html, "<main>", "</main>") == "\n<h1 id=\"t\">T</h1>\n<p>t</p>\n", "{html}");
    assert_eq!(export::title(&doc.text).as_deref(), Some("T"));
    // Without them, neither: the button choosing the theme ends the page.
    let html = export::to_html(&Document::parse("x\n").unwrap().text, "x");
    assert!(html.contains("<body>\n<main>\n<p>x</p>\n</main>\n<footer>\n<button id=\"themetoggle\""), "{html}");
    assert!(!html.contains("rel=\"icon\""), "{html}");
}

#[test]
fn pages_are_light_or_dark_as_the_browser_prefers_or_the_reader_chooses() {
    let html = export::to_html(&Document::parse("x\n").unwrap().text, "x");
    let style = between(&html, "<style>", "</style>");
    assert!(style.contains("@media (prefers-color-scheme:dark){:root:not([data-theme=\"light\"]){color-scheme:dark;"), "{style}");
    assert!(style.contains(":root[data-theme=\"dark\"]{color-scheme:dark;"), "{style}");
    let script = between(&html, "<script>", "</script>");
    assert!(script.contains("localStorage.getItem(\"theme\")") && script.contains("getElementById(\"themetoggle\")"), "{script}");
    // In the head: the theme chosen is set before the page shows.
    assert!(html.find("<script>").unwrap() < html.find("</head>").unwrap());
}
