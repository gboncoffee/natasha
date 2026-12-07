//! What the documents of `~/sw` say about each other: links between them
//! (and the backlinks they make), links that lead nowhere, open tasks.

use std::collections::BTreeMap;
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

/// The documents of a directory (and its subdirectories), read again when
/// their files change.
#[derive(Default)]
pub struct Index {
    dir: PathBuf,
    entries: BTreeMap<PathBuf, (Option<Stamp>, Entry)>,
}

pub(crate) fn sw_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            sw_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "sw") {
            out.push(p);
        }
    }
}

impl Index {
    /// The documents of `dir`, read now.
    pub fn new(dir: &Path) -> Index {
        let mut index = Index { dir: dir.to_path_buf(), entries: BTreeMap::new() };
        index.refresh();
        index
    }

    /// The documents of `~/sw`.
    pub fn docs() -> Index {
        Index::new(&docs::docs_dir())
    }

    /// Reads the documents whose files changed (and forgets removed ones).
    pub fn refresh(&mut self) {
        let mut paths = vec![];
        sw_files(&self.dir, &mut paths);
        self.entries.retain(|p, _| paths.contains(p));
        for p in paths {
            let stamp = Stamp::of(&p);
            if self.entries.get(&p).is_some_and(|(s, _)| *s == stamp) {
                continue;
            }
            if let Ok(doc) = Document::open(&p) {
                self.entries.insert(p.clone(), (stamp, Entry::of(&p, &doc)));
            }
        }
    }

    /// Replaces what is known of a document (one being edited).
    pub fn update(&mut self, path: &Path, doc: &Document) {
        if path.starts_with(&self.dir) {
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

    /// Why a link of the document at `from` leads nowhere (`None`: it leads somewhere).
    pub fn check(&self, from: &Path, link: &Link) -> Option<Broken> {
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
            for l in &e.links {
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
