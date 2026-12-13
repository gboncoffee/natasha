//! Exporting a document and those it links to as a website: pages at the
//! paths of their documents, the root's sidebar and icon on every page, the
//! files they link to copied. `$NATASHA_HOME` stands for the home directory, a
//! fresh one for this test binary.

use std::path::{Path, PathBuf};
use std::sync::Once;

use natasha_doc::{Document, export, files, site};

fn home() -> PathBuf {
    static INIT: Once = Once::new();
    let dir = std::env::temp_dir().join(format!("natasha-site-{}", std::process::id()));
    INIT.call_once(|| {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: set once, before any test reads the environment.
        unsafe { std::env::set_var("NATASHA_HOME", &dir) };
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
/// name as the icon, documents out of it (one of `~/nat`, `notes/x`; one named
/// as the root, `elsewhere/index`) and one that is not there.
fn site(root: &Path) -> PathBuf {
    let index = root.join("index.nat");
    write(
        &index,
        "<h2 tags=\"sidebar\">Navigation</h2>\n\
         <a href=\"#hello\">Gabriel</a>\n\
         \n\
         <ul>\n<li><a href=\"./index\">Home</a></li>\n<li><a href=\"https://git.example.com/\">Git</a></li>\n</ul>\n\
         Posts/\n\
         <ul>\n<li><a href=\"./posts/a\">A</a></li>\n</ul>\n\
         <img src=\"../icons/fav.png\" tags=\"favicon hidden\"/>\n\
         <h1>Hello</h1>\n\
         See <a href=\"./posts/a#later\">the post</a>, <a href=\"./cv.pdf\">my CV</a>, <a href=\"notes/x\">notes</a>, <a href=\"../elsewhere/index\">elsewhere</a> and <a href=\"./missing\">nothing</a>.\n\
         <img src=\"pics/me.png\" alt=\"Me\"/>\n\
         <img src=\"../other/fav.png\" alt=\"Other\"/>\n",
    );
    write(
        &root.join("posts/a.nat"),
        "<h1>A post</h1>\nBack <a href=\"../index\">home</a>, on to <a href=\"./b\">b</a>.\n<h2>Later</h2>\n<a href=\"#later\">here</a>\n",
    );
    write(&root.join("posts/b.nat"), "<h1 tags=\"sidebar\">Mine</h1>\n<a href=\"./a\">only a</a>\n<h1>B</h1>\nb\n");
    write(&root.join("pics/me.png"), "me");
    write(&root.join("cv.pdf"), "cv");
    write(&root.join("not-linked.nat"), "<h1>Not linked</h1>\n");
    let above = root.parent().unwrap();
    write(&above.join("nat/notes/x.nat"), "<h1>X</h1>\n<a href=\"~/elsewhere/index\">back</a>\n");
    write(&above.join("elsewhere/index.nat"), "<h1>Elsewhere</h1>\n");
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
    // Out of the root's directory: a document of `~/nat` by its name, another
    // by its file's (numbered, the root's page being there).
    assert_eq!(pages, [("index-2.html", true), ("index.html", true), ("notes/x.html", true), ("posts/a.html", true), ("posts/b.html", true)]);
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
    assert!(nav.starts_with("\n<p><a href=\"#hello\">Gabriel</a></p>\n\n<ul><li><a href=\"index.html\" aria-current=\"page\">Home</a></li>"), "{nav}");
    assert!(nav.contains("<a href=\"https://git.example.com/\">Git</a>"), "{nav}");
    assert!(nav.contains("<details><summary>Posts/</summary>\n<ul><li><a href=\"posts/a.html\">A</a></li></ul></details>"), "{nav}");
    // The icon, hidden, is not shown.
    assert!(nav.ends_with("</details>\n<button id=\"themetoggle\" type=\"button\" hidden>Toggle dark mode</button>\n"), "{nav}");
    let main = between(&html, "<main>", "</main>");
    assert!(!main.contains("Navigation") && !main.contains("fav.png\" alt=\"\"") && !main.contains("Posts"), "{main}");
    assert!(main.contains("<a href=\"posts/a.html#later\">the post</a>"), "{main}");
    assert!(main.contains("<a href=\"cv.pdf\">my CV</a>"), "{main}");
    assert!(main.contains("<img src=\"pics/me.png\" alt=\"Me\">") && main.contains("<img src=\"files/fav-2.png\" alt=\"Other\">"), "{main}");
    assert!(main.contains("<a href=\"notes/x.html\">notes</a>, <a href=\"index-2.html\">elsewhere</a>"), "{main}");
    assert!(read(&out.join("notes/x.html")).contains("<a href=\"../index-2.html\">back</a>"));
    // What is not there: only its text, and said so.
    assert!(main.contains(" and nothing."), "{main}");
    assert_eq!(report.skipped.len(), 1, "{:?}", report.skipped);
    assert_eq!((report.skipped[0].from.as_str(), report.skipped[0].target.as_str()), ("index.nat", "./missing"));

    // A page without a sidebar or an icon has the root's, its links from it;
    // the directory linking to it is open.
    let html = read(&out.join("posts/a.html"));
    assert!(html.contains("<link rel=\"icon\" href=\"../files/fav.png\">"), "{html}");
    let nav = between(&html, "<nav id=\"sidebar\">", "</nav>");
    // A place of the root, from its sidebar, is on the root's page.
    assert!(nav.contains("<a href=\"../index.html#hello\">Gabriel</a>") && nav.contains("<a href=\"../index.html\">Home</a>"), "{nav}");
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
    assert_eq!(again.summary(), "5 pages and 4 files (9 unchanged); 1 link not exported");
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
    let doc = Document::parse("<h1>T</h1>\n<img src=\"./i.png\" tags=\"favicon hidden\"/>t\n<h2 tags=\"sidebar\">S</h2>\n<a href=\"notes\">Notes</a>\n").unwrap();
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

#[test]
fn documents_tagged_hidden_are_not_exported_but_for_the_root() {
    let root = home().join("drafts");
    let index = root.join("index.nat");
    write(&index, "<h1>Hi</h1>\nSee <a href=\"./draft\">the draft</a> and <a href=\"./done\">the done</a>.\n");
    write(&root.join("draft.nat"), "<meta tags=\"hidden\"/>\n<h1>Draft</h1>\n<a href=\"./done\">done</a>\n");
    write(&root.join("done.nat"), "<h1>Done</h1>\n");
    let out = home().join("drafts-public");
    let report = site::export(&index, &Document::open(&index).unwrap(), &out).unwrap();
    assert!(!out.join("draft.html").exists() && out.join("done.html").exists());
    // A link to it is only its text, and said so.
    let html = read(&out.join("index.html"));
    assert!(html.contains("<p>See the draft and <a href=\"done.html\">the done</a>.</p>"), "{html}");
    assert_eq!(report.skipped.len(), 1, "{:?}", report.skipped);
    assert_eq!((report.skipped[0].target.as_str(), report.skipped[0].why.as_str()), ("./draft", "the document is hidden"));
    // Exported itself, it is.
    let draft = root.join("draft.nat");
    let report = site::export(&draft, &Document::open(&draft).unwrap(), &out).unwrap();
    assert_eq!(report.pages.len(), 2, "{:?}", report.pages);
    assert!(out.join("draft.html").exists());
}

#[test]
fn pages_say_when_their_documents_were_created_unless_tagged_no_date() {
    let root = home().join("dated");
    let index = root.join("index.nat");
    write(&index, "<meta creation=\"2026-12-08T21:01:42-03:00\" tags=\"no_date\"/>\n<h1 tags=\"sidebar\">Nav</h1>\n<a href=\"./a\">A</a>\n<h1>Hi</h1>\n<a href=\"./b\">b</a>\n");
    write(&root.join("a.nat"), "<meta creation=\"2025-06-02T09:05:00+00:00\"/>\n<h1>A</h1>\n");
    write(&root.join("b.nat"), "<h1>B, never saved with its times</h1>\n");
    let out = home().join("dated-public");
    site::export(&index, &Document::open(&index).unwrap(), &out).unwrap();
    // `no_date` keeps the date off its document's page only, not off the
    // pages with its sidebar.
    let html = read(&out.join("index.html"));
    assert!(!html.contains("id=\"date\""), "{html}");
    let html = read(&out.join("a.html"));
    assert!(
        html.contains("<main>\n<p id=\"date\"><time datetime=\"2025-06-02T09:05:00+00:00\">02 June, 2025 <i>Anno Domini</i> - 09:05</time></p>\n<h1 id=\"a\">A</h1>"),
        "{html}"
    );
    // Without its time of creation, no date.
    assert!(!read(&out.join("b.html")).contains("id=\"date\""));
}

#[test]
fn footers_are_written_and_had_as_sidebars_are() {
    let root = home().join("footed");
    let index = root.join("index.nat");
    write(
        &index,
        "<h1>Hi</h1>\n<a href=\"./a\">a</a> <a href=\"./b\">b</a>\n<h1 tags=\"footer\">F</h1>\n© me, <a href=\"#hi\">top</a>\n<h1 tags=\"sidebar\">Nav</h1>\n<a href=\"./index\">Home</a>\n",
    );
    write(&root.join("a.nat"), "<h1>A</h1>\n");
    write(&root.join("b.nat"), "<h1>B</h1>\n<h2 tags=\"footer\">F</h2>\nB's own\n");
    let out = home().join("footed-public");
    site::export(&index, &Document::open(&index).unwrap(), &out).unwrap();
    // The footer follows the text; with a sidebar, the button choosing the
    // theme ends that.
    let html = read(&out.join("index.html"));
    assert!(!between(&html, "<main>", "</main>").contains("©"), "{html}");
    assert!(html.contains("</main>\n<footer>\n<p>© me, <a href=\"#hi\">top</a></p>\n</footer>\n</body>"), "{html}");
    assert!(between(&html, "<nav id=\"sidebar\">", "</nav>").contains("themetoggle"), "{html}");
    // A page without one has the root's, its links from it.
    let html = read(&out.join("a.html"));
    assert!(html.contains("<footer>\n<p>© me, <a href=\"index.html#hi\">top</a></p>\n</footer>"), "{html}");
    // One with its own has it.
    let html = read(&out.join("b.html"));
    assert!(html.contains("<footer>\n<p>B's own</p>\n</footer>") && !html.contains("©"), "{html}");
    // Alone, without a sidebar, the footer ends with the button.
    let doc = Document::parse("x\n<h1 tags=\"footer\">F</h1>\nfoot\n").unwrap();
    let html = export::to_html(&doc.text, "x");
    assert!(html.contains("</main>\n<footer>\n<p>foot</p>\n<button id=\"themetoggle\""), "{html}");
}

#[test]
fn a_footer_inside_the_sidebar_is_still_the_footer() {
    // The sidebar's section goes on to the end, holding the footer's and a
    // hidden one, titled lower: each is still its own, and out of the sidebar.
    let doc = Document::parse(
        "<h1>Hi</h1>\nhi\n<h1 tags=\"sidebar\">Nav</h1>\n<h2>Me</h2>\n<a href=\"notes\">Notes</a>\n<h6 tags=\"footer\">F</h6>\n© me\n<h6 tags=\"hidden\">I</h6>\n<img src=\"i.png\"/>\n",
    )
    .unwrap();
    let html = export::to_html(&doc.text, "x");
    let footer = between(&html, "<footer>", "</footer>");
    assert!(footer.contains("<p>© me</p>") && !footer.contains("Notes") && !footer.contains("i.png"), "{html}");
    let sidebar = between(&html, "<nav id=\"sidebar\">", "</nav>");
    assert!(sidebar.contains("Notes") && !sidebar.contains("©") && !sidebar.contains("i.png"), "{html}");
}
