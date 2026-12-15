//! What the documents say about each other: links between them (and the
//! backlinks they make), links that lead nowhere, open tasks.
//!
//! The documents are those of `~/nat` and those outside it that `first`
//! links to; while a document outside `~/nat` is edited, the documents
//! outside `~/nat` it links to too, and those they link to, and so on
//! ([`documents`]).

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use crate::docs::{self, Location};
use crate::document::Document;
use crate::files::{self, Stamp};
use crate::semantics::{self, Heading, LineIndex, Link, Task};

/// What is known of a document.
#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    /// Its name, as links name it.
    pub name: String,
    pub headings: Vec<Heading>,
    pub anchors: Vec<String>,
    pub tasks: Vec<Task>,
    pub links: Vec<Link>,
    pub lines: usize,
}

impl Entry {
    pub fn of(path: &Path, doc: &Document) -> Entry {
        let t = &doc.text;
        Entry {
            path: path.to_path_buf(),
            name: docs::short_name(path),
            headings: semantics::outline(t),
            anchors: semantics::anchors(t).into_iter().map(|(n, _)| n).collect(),
            tasks: semantics::tasks(t),
            links: semantics::links(t),
            lines: LineIndex::new(&t.text).count(),
        }
    }

    /// Whether a place of this document exists.
    pub fn has(&self, loc: &Location) -> bool {
        match loc {
            Location::Start => true,
            Location::Anchor(a) => self.anchors.contains(a),
            Location::Line(l, _) => *l <= self.lines,
        }
    }
}

/// Why a link leads nowhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Broken {
    /// Its target is not written as one.
    Target(String),
    NoDocument(PathBuf),
    NoPlace(Location),
}

impl std::fmt::Display for Broken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Broken::Target(e) => f.write_str(e),
            Broken::NoDocument(p) => write!(f, "no document {}", docs::short_name(p)),
            Broken::NoPlace(l) => write!(f, "no place {}", docs::Target { doc: None, loc: l.clone() }),
        }
    }
}

fn canon(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// The documents of a directory (and its subdirectories), and those
/// outside it that are linked to (see [`documents`]), read again when their
/// files change.
#[derive(Default)]
pub struct Index {
    dir: PathBuf,
    /// The document whose links make the documents outside `dir` they go
    /// to known (`first`, for `~/nat`).
    first: Option<PathBuf>,
    /// The document being edited: outside `dir`, the documents outside
    /// `dir` it links to are known, recursively.
    current: Option<PathBuf>,
    entries: BTreeMap<PathBuf, (Option<Stamp>, Entry)>,
}

pub(crate) fn nat_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            nat_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "nat") {
            out.push(p);
        }
    }
}

/// Whether the file `path` is in `dir` (or its subdirectories).
pub(crate) fn inside(dir: &Path, path: &Path) -> bool {
    files::normalize(path).starts_with(files::normalize(dir)) || canon(path).starts_with(canon(dir))
}

/// The documents outside `dir` that the links of the document at `from`
/// go to: `.nat` files, written or not yet.
fn outside(dir: &Path, from: &Path, links: &[Link]) -> Vec<PathBuf> {
    let base = files::dir_of(from);
    links
        .iter()
        .filter(|l| !docs::is_url(&l.target))
        .filter_map(|l| docs::resolve_target(&l.target, base.as_deref()).ok()?.0)
        .map(|p| files::normalize(&p))
        .filter(|p| p.extension().is_some_and(|x| x == "nat") && !p.is_dir() && !inside(dir, p))
        .collect()
}

/// The documents outside `dir` that are known: those `first` links to and,
/// when `current` is outside `dir`, it and those it links to, and those
/// they link to, and so on (only through documents outside `dir`).
/// `links_of` gives the links of a document (`None`: it does not read).
fn reached(dir: &Path, first: Option<&Path>, current: Option<&Path>, mut links_of: impl FnMut(&Path) -> Option<Vec<Link>>) -> Vec<PathBuf> {
    let mut known = vec![];
    let mut keys = HashSet::new();
    let mut know = |p: &Path, known: &mut Vec<PathBuf>| {
        if keys.insert(canon(p)) {
            known.push(p.to_path_buf());
        }
    };
    if let Some(first) = first
        && let Some(links) = links_of(first)
    {
        for p in outside(dir, first, &links) {
            know(&p, &mut known);
        }
    }
    if let Some(current) = current.filter(|c| !inside(dir, c)) {
        know(current, &mut known);
        let mut followed = HashSet::new();
        let mut todo = vec![current.to_path_buf()];
        while let Some(p) = todo.pop() {
            if !followed.insert(canon(&p)) {
                continue;
            }
            let Some(links) = links_of(&p) else { continue };
            for q in outside(dir, &p, &links) {
                know(&q, &mut known);
                todo.push(q);
            }
        }
    }
    known
}

/// The files of the documents known while the document at `current` is
/// edited: those of `~/nat`; those outside it that `first` links to; and,
/// when `current` is outside `~/nat`, it and the documents outside `~/nat` it
/// links to, recursively. Those linked to are known before they are written.
/// `links` are those of `current` as it is edited, saved or not (`None`:
/// those of its file).
pub fn documents(current: Option<&Path>, links: Option<&[Link]>) -> Vec<PathBuf> {
    let dir = docs::docs_dir();
    let mut paths = vec![];
    nat_files(&dir, &mut paths);
    paths.extend(reached(&dir, Some(&docs::first()), current, |p| match links {
        Some(l) if current == Some(p) => Some(l.to_vec()),
        _ => Document::open(p).ok().map(|d| semantics::links(&d.text)),
    }));
    paths
}

impl Index {
    /// The documents of `dir`, read now (none outside it).
    pub fn new(dir: &Path) -> Index {
        let mut index = Index { dir: dir.to_path_buf(), ..Index::default() };
        index.refresh();
        index
    }

    /// The documents known while the document at `current` is edited (see
    /// [`documents`]), read now.
    pub fn docs(current: Option<&Path>) -> Index {
        let mut index = Index::docs_unread(current);
        index.refresh();
        index
    }

    /// The documents known while the document at `current` is edited, to be
    /// read (see [`Index::refresh`]).
    pub fn docs_unread(current: Option<&Path>) -> Index {
        Index { dir: docs::docs_dir(), first: Some(docs::first()), current: current.map(Path::to_path_buf), ..Index::default() }
    }

    /// Changes the document being edited (see [`documents`]): whether it
    /// changed, and the index is to be refreshed.
    pub fn set_current(&mut self, current: Option<&Path>) -> bool {
        if self.current.as_deref() == current {
            return false;
        }
        self.current = current.map(Path::to_path_buf);
        true
    }

    /// Reads a document again when its file changed: its links (`None`: it
    /// has never read).
    fn read(&mut self, path: &Path) -> Option<Vec<Link>> {
        let stamp = Stamp::of(path);
        if !self.entries.get(path).is_some_and(|(s, _)| *s == stamp)
            && let Ok(doc) = Document::open(path)
        {
            self.entries.insert(path.to_path_buf(), (stamp, Entry::of(path, &doc)));
        }
        self.entries.get(path).map(|(_, e)| e.links.clone())
    }

    /// Reads the documents whose files changed (and forgets removed ones,
    /// and those no longer linked to).
    pub fn refresh(&mut self) {
        let mut paths = vec![];
        nat_files(&self.dir, &mut paths);
        for p in &paths {
            self.read(p);
        }
        let (dir, first, current) = (self.dir.clone(), self.first.clone(), self.current.clone());
        let reached = reached(&dir, first.as_deref(), current.as_deref(), |p| self.read(p));
        // Those only linked to are read too.
        for p in &reached {
            self.read(p);
        }
        paths.extend(reached);
        let paths: HashSet<PathBuf> = paths.into_iter().collect();
        self.entries.retain(|p, _| paths.contains(p));
    }

    /// Replaces what is known of a document (one being edited).
    pub fn update(&mut self, path: &Path, doc: &Document) {
        if path.starts_with(&self.dir) || self.entries.contains_key(path) {
            self.entries.insert(path.to_path_buf(), (Stamp::of(path), Entry::of(path, doc)));
        }
    }

    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.values().map(|(_, e)| e)
    }

    pub fn entry(&self, path: &Path) -> Option<&Entry> {
        self.entries.get(path).map(|(_, e)| e).or_else(|| {
            let c = canon(path);
            self.entries().find(|e| canon(&e.path) == c)
        })
    }

    /// Where a link of the document at `from` goes: its document's file
    /// (`None`: the same document) and the place.
    fn target_of(from: &Path, link: &Link) -> Result<(Option<PathBuf>, Location), String> {
        docs::resolve_target(&link.target, files::dir_of(from).as_deref())
    }

    /// Why a link of the document at `from` leads nowhere (`None`: it leads
    /// somewhere, or out of Natasha, to a URL).
    pub fn check(&self, from: &Path, link: &Link) -> Option<Broken> {
        if docs::is_url(&link.target) {
            return None;
        }
        let (doc, loc) = match Index::target_of(from, link) {
            Ok(t) => t,
            Err(e) => return Some(Broken::Target(e)),
        };
        let path = doc.unwrap_or_else(|| from.to_path_buf());
        let fresh;
        let entry = match self.entry(&path) {
            Some(e) => e,
            None => match Document::open(&path) {
                Ok(d) => {
                    fresh = Entry::of(&path, &d);
                    &fresh
                }
                Err(_) => return Some(Broken::NoDocument(path)),
            },
        };
        (!entry.has(&loc)).then_some(Broken::NoPlace(loc))
    }

    /// The links of other documents to the document at `path`.
    pub fn backlinks(&self, path: &Path) -> Vec<(&Entry, &Link)> {
        let target = canon(path);
        let mut out = vec![];
        for e in self.entries() {
            if canon(&e.path) == target {
                continue;
            }
            for l in e.links.iter().filter(|l| !docs::is_url(&l.target)) {
                if let Ok((Some(doc), _)) = Index::target_of(&e.path, l)
                    && canon(&doc) == target
                {
                    out.push((e, l));
                }
            }
        }
        out
    }

    /// Every link that leads nowhere.
    pub fn broken_links(&self) -> Vec<(&Entry, &Link, Broken)> {
        let mut out = vec![];
        for e in self.entries() {
            for l in &e.links {
                if let Some(b) = self.check(&e.path, l) {
                    out.push((e, l, b));
                }
            }
        }
        out
    }

    /// Every task not done yet.
    pub fn open_tasks(&self) -> Vec<(&Entry, &Task)> {
        self.entries().flat_map(|e| e.tasks.iter().filter(|t| !t.done).map(move |t| (e, t))).collect()
    }
}
