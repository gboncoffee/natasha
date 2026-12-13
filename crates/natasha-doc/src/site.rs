//! A document and those it links to, exported as a website.
//!
//! The document is the *root*: it is a page of HTML (see `export`), and so is
//! every document a page links to, recursively. Each is written in the
//! directory of the site at the path of its document relative to the
//! root's, with `.html` for `.nat` (`posts/a.nat` is `posts/a.html`); one out
//! of the root's directory, at its name in `~/nat` (`literature/sonnet.html`),
//! or at its file's name when it is out of `~/nat` too (numbered when another
//! page is there: `index-2.html`). The other files the pages link to and
//! the pictures they show are copied the same way, those out of the root's
//! directory to `files/`, by their names. Links go from page to page by
//! relative paths; a URL stays as it is. What is not there is not exported:
//! a link to it is only its text, an image of it keeps its path. Nor is a
//! document tagged `hidden` (see `tags`), but for the root.
//!
//! A page without a sidebar, a footer or an icon of its own (titles tagged
//! `sidebar` and `footer`, an image tagged `favicon`, see `tags`) has the
//! root's.
//!
//! Files are written only when that changes what they hold.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::{Component, Path, PathBuf};

use crate::docs::{self, Location, Target};
use crate::document::Document;
use crate::export::{self, Links, Page};
use crate::files;
use crate::tags;

/// What an export did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The pages, by their paths in the site's directory, each with whether
    /// it was written (`false`: it already held the page).
    pub pages: Vec<(PathBuf, bool)>,
    /// The files copied (pictures, files linked to), the same way.
    pub files: Vec<(PathBuf, bool)>,
    /// What was not exported.
    pub skipped: Vec<Skipped>,
}

/// A link or an image that was not exported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    /// The document it is in, by its path relative to the root's directory.
    pub from: String,
    /// Its target, or the path of its picture, as written.
    pub target: String,
    pub why: String,
}

impl std::fmt::Display for Skipped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {} ({})", self.from, self.target, self.why)
    }
}

impl Report {
    /// How many pages and files were exported, how many of them were
    /// already, and how many links were not exported (`3 pages and 1 file (2
    /// unchanged); 1 link not exported`).
    pub fn summary(&self) -> String {
        let plural = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
        let mut s = plural(self.pages.len(), "page");
        if !self.files.is_empty() {
            s.push_str(&format!(" and {}", plural(self.files.len(), "file")));
        }
        let unchanged = self.pages.iter().chain(&self.files).filter(|(_, written)| !written).count();
        if unchanged > 0 {
            s.push_str(&format!(" ({unchanged} unchanged)"));
        }
        if !self.skipped.is_empty() {
            s.push_str(&format!("; {} not exported", plural(self.skipped.len(), "link")));
        }
        s
    }
}

/// The directory of the site the files out of the root's directory are
/// copied to.
pub const FILES: &str = "files";

/// The metadata naming the directory a document was last exported to, from
/// the editor.
pub const DIR: &str = "export-dir";

fn canon(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| files::normalize(p))
}

/// `path` with `.html` for its extension.
fn html_path(path: &Path) -> PathBuf {
    path.with_extension("html")
}

/// A component of a path in a URL: the characters that would end or change
/// it escaped.
fn encode(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '"' => out.push_str("%22"),
            '#' => out.push_str("%23"),
            '%' => out.push_str("%25"),
            '?' => out.push_str("%3F"),
            c => out.push(c),
        }
    }
    out
}

/// The relative URL of the file `to` from the page `from`, both relative to
/// the site's directory (`posts/a.html` to `index.html` is `../index.html`).
pub fn relative(from: &Path, to: &Path) -> String {
    let names = |p: &Path| p.components().filter_map(|c| match c {
        Component::Normal(n) => Some(n.to_string_lossy().into_owned()),
        _ => None,
    }).collect::<Vec<_>>();
    let from = names(from);
    let to = names(to);
    let dir = &from[..from.len().saturating_sub(1)];
    let common = dir.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<String> = vec!["..".into(); dir.len() - common];
    parts.extend(to[common..].iter().map(|n| encode(n)));
    parts.join("/")
}

/// `rel`, numbered `n` when `n` is not 1: `a/b-2.html` for `a/b.html`.
fn numbered(rel: &Path, n: usize) -> PathBuf {
    if n == 1 {
        return rel.to_path_buf();
    }
    let stem = rel.file_stem().unwrap_or_default().to_string_lossy();
    rel.with_file_name(match rel.extension() {
        Some(x) => format!("{stem}-{n}.{}", x.to_string_lossy()),
        None => format!("{stem}-{n}"),
    })
}

/// A document to export as a page.
struct Queued {
    /// Its file.
    path: PathBuf,
    /// Its page, relative to the site's directory.
    page: PathBuf,
    doc: Document,
}

/// What the export knows so far.
struct State {
    /// The root's directory, canonical: what is in it is at the same place
    /// in the site's.
    dir: PathBuf,
    /// The directory of the documents (`~/nat`), canonical.
    nat: PathBuf,
    /// The pages, by the canonical paths of their documents.
    pages: HashMap<PathBuf, PathBuf>,
    /// The documents whose pages are to be written.
    queue: VecDeque<Queued>,
    /// The files to copy: the file (canonical) and where in the site's
    /// directory.
    files: Vec<(PathBuf, PathBuf)>,
    skipped: Vec<Skipped>,
}

impl State {
    /// `path`, relative to the root's directory, if it is in it.
    fn inside(&self, path: &Path) -> Option<PathBuf> {
        canon(path).strip_prefix(&self.dir).ok().filter(|r| !r.as_os_str().is_empty()).map(Path::to_path_buf)
    }

    fn skip(&mut self, from: &Path, target: &str, why: String) {
        let from = self.inside(from).map_or_else(|| docs::short_name(from), |r| r.display().to_string());
        let s = Skipped { from, target: target.to_string(), why };
        if !self.skipped.contains(&s) {
            self.skipped.push(s);
        }
    }

    /// The page of the document at `path` (queued to be written the first
    /// time), relative to the site's directory; `Err`: why it is not exported.
    fn page(&mut self, path: &Path) -> Result<PathBuf, String> {
        let key = canon(path);
        if let Some(p) = self.pages.get(&key) {
            return Ok(p.clone());
        }
        if !files::exists(path) {
            return Err("no such document".into());
        }
        let doc = Document::open(path)?;
        if doc.meta(tags::META).is_some_and(|t| tags::has(t, tags::HIDDEN)) {
            return Err("the document is hidden".into());
        }
        let rel = match self.inside(path) {
            Some(rel) => rel,
            None => match key.strip_prefix(&self.nat) {
                Ok(name) if !name.as_os_str().is_empty() => name.to_path_buf(),
                _ => PathBuf::from(key.file_name().ok_or("not a document's file")?),
            },
        };
        let page = (1..).map(|n| numbered(&html_path(&rel), n)).find(|p| !self.page_taken(p)).expect("a free name");
        self.pages.insert(key, page.clone());
        self.queue.push_back(Queued { path: path.to_path_buf(), page: page.clone(), doc });
        Ok(page)
    }

    /// Where the file at `path` is copied, relative to the site's
    /// directory: at its path in the root's directory, or, when it is out
    /// of it, in [`FILES`], by its name (numbered when another file has
    /// it: `icon-2.png`); `Err`: why it is not.
    fn file(&mut self, path: &Path) -> Result<PathBuf, String> {
        if !path.is_file() {
            return Err(if path.exists() { "not a file".into() } else { "no such file".into() });
        }
        let key = canon(path);
        if let Some((_, rel)) = self.files.iter().find(|(f, _)| *f == key) {
            return Ok(rel.clone());
        }
        let rel = match self.inside(path) {
            Some(rel) => rel,
            None => {
                let rel = Path::new(FILES).join(key.file_name().ok_or("not a file")?);
                (1..).map(|n| numbered(&rel, n)).find(|rel| !self.taken(rel, &key)).expect("a free name")
            }
        };
        self.files.push((key, rel.clone()));
        Ok(rel)
    }

    /// Whether a page or a file is exported at `rel` in the site's directory.
    fn page_taken(&self, rel: &Path) -> bool {
        self.pages.values().any(|p| p == rel) || self.files.iter().any(|(_, r)| r == rel)
    }

    /// Whether something other than the file `file` is at `rel` in the
    /// site's directory: a file or a page exported, or a file of the root's
    /// directory (not a copy of it, from a site exported there).
    fn taken(&self, rel: &Path, file: &Path) -> bool {
        let there = self.dir.join(rel);
        self.files.iter().any(|(_, r)| r == rel)
            || self.pages.values().any(|p| p == rel)
            || (there.exists() && std::fs::read(&there).ok() != std::fs::read(file).ok())
    }
}

/// The links of a document (`from`) as written on a page (`page`, relative
/// to the site's directory): the page of the document, or another one when
/// it is the root's sidebar or icon.
struct PageLinks<'a> {
    state: &'a RefCell<State>,
    from: &'a Path,
    page: &'a Path,
}

impl Links for PageLinks<'_> {
    fn href(&self, target: &str) -> Option<String> {
        if docs::is_url(target) {
            return Some(target.trim().to_string());
        }
        let mut state = self.state.borrow_mut();
        let t = match Target::parse(target) {
            Ok(t) => t,
            Err(e) => {
                state.skip(self.from, target, e);
                return None;
            }
        };
        let fragment = match &t.loc {
            Location::Anchor(a) => format!("#{}", encode(a)),
            _ => String::new(),
        };
        // A place of the document of the link: on its page, which is not
        // this one for the root's sidebar on another page.
        let Some(doc) = t.doc else {
            return Some(match state.pages.get(&canon(self.from)) {
                Some(own) if own != self.page => format!("{}{fragment}", relative(self.page, own)),
                _ if fragment.is_empty() => "#".into(),
                _ => fragment,
            });
        };
        let path = docs::doc_path(&doc, files::dir_of(self.from).as_deref());
        let found = if path.extension().is_some_and(|x| x == "nat") { state.page(&path) } else { state.file(&path) };
        match found {
            Ok(rel) => Some(format!("{}{fragment}", relative(self.page, &rel))),
            Err(why) => {
                state.skip(self.from, target, why);
                None
            }
        }
    }

    fn current(&self, target: &str) -> bool {
        if docs::is_url(target) {
            return false;
        }
        let Some(doc) = Target::parse(target).ok().and_then(|t| t.doc) else { return false };
        let path = docs::doc_path(&doc, files::dir_of(self.from).as_deref());
        self.state.borrow().pages.get(&canon(&path)).is_some_and(|p| p == self.page)
    }

    fn src(&self, src: &str) -> String {
        if docs::is_url(src) {
            return src.trim().to_string();
        }
        let base = files::dir_of(self.from).unwrap_or_default();
        let mut state = self.state.borrow_mut();
        match state.file(&docs::image_path(src.trim(), &base)) {
            Ok(rel) => relative(self.page, &rel),
            Err(why) => {
                state.skip(self.from, src, why);
                src.to_string()
            }
        }
    }
}

/// Writes `bytes` to `path` unless it holds them already: whether it wrote.
fn write(path: &Path, bytes: &[u8]) -> Result<bool, String> {
    if std::fs::read(path).is_ok_and(|b| b == bytes) {
        return Ok(false);
    }
    files::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}

/// Exports the document `doc` (as it is, saved or not), whose file is
/// `root`, and those it links to, recursively, to the directory `out`.
pub fn export(root: &Path, doc: &Document, out: &Path) -> Result<Report, String> {
    let dir = root.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let name = root.file_name().ok_or_else(|| format!("{}: not a document's file", root.display()))?;
    let state = RefCell::new(State { dir: canon(dir), nat: canon(&docs::docs_dir()), pages: HashMap::new(), queue: VecDeque::new(), files: vec![], skipped: vec![] });
    {
        let mut s = state.borrow_mut();
        let page = html_path(Path::new(name));
        s.pages.insert(canon(root), page.clone());
        s.queue.push_back(Queued { path: root.to_path_buf(), page, doc: doc.clone() });
    }
    let mut report = Report::default();
    loop {
        let Some(q) = state.borrow_mut().queue.pop_front() else { break };
        let own = PageLinks { state: &state, from: &q.path, page: &q.page };
        let inherited = PageLinks { state: &state, from: root, page: &q.page };
        let t = &q.doc.text;
        let title = export::title(t).unwrap_or_else(|| q.page.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
        let page = Page {
            sidebar: export::sidebar(t, &own).or_else(|| export::sidebar(&doc.text, &inherited)),
            footer: export::footer(t, &own).or_else(|| export::footer(&doc.text, &inherited)),
            icon: export::favicon(t, &own).or_else(|| export::favicon(&doc.text, &inherited)),
            // Its own: a page has its document's date, or none.
            date: export::date(&q.doc),
            body: export::body(t, &own),
            title,
        };
        let written = write(&out.join(&q.page), page.html().as_bytes())?;
        report.pages.push((q.page, written));
    }
    let state = state.into_inner();
    for (from, rel) in state.files {
        let to = out.join(&rel);
        // Exported where it is: nothing to copy.
        if canon(&to) == canon(&from) {
            report.files.push((rel, false));
            continue;
        }
        let bytes = std::fs::read(&from).map_err(|e| format!("{}: {e}", from.display()))?;
        report.files.push((rel, write(&to, &bytes)?));
    }
    report.skipped = state.skipped;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_urls() {
        let r = |a: &str, b: &str| relative(Path::new(a), Path::new(b));
        assert_eq!(r("index.html", "posts/a.html"), "posts/a.html");
        assert_eq!(r("posts/a.html", "index.html"), "../index.html");
        assert_eq!(r("posts/a.html", "posts/b.html"), "b.html");
        assert_eq!(r("a/b/c.html", "a/d/e.png"), "../d/e.png");
        assert_eq!(r("x.html", "my pics/a#1.png"), "my%20pics/a%231.png");
    }
}
