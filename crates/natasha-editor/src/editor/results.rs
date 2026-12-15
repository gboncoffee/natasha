//! Searching the files (`Ctrl+Shift+F`, see `natasha_doc::search`): the
//! documents of `~/nat` and those linked to from them, or, from a file
//! outside `~/nat`, its directory and those in it (its documents and its
//! files of text). The search runs apart from the window; what it found
//! shows in a window of its own, a document of the lines found, by file, as
//! Emacs's `grep` shows them:
//!
//! ```text
//! “ferret” in ~/nat: 2 lines in 1 document
//! ## notes
//! 3: a ferret, sleeping
//! 9: ferrets
//! ```
//!
//! each number a link to its line (clicked, the file opens there, in a
//! window of its own), each title one to its file (folded, its lines hide).
//!
//! As with Emacs's `wgrep`, the text of the lines found is edited there
//! (typed, deleted, replaced with the find bar, `Ctrl+H`), and saving
//! (`Ctrl+S`) writes the lines changed to their files: a document's text as
//! it is edited in it (its formatting kept around what changed), a file of
//! text as it was written. A line that changed in its file since it was
//! found is not written; nor are those of a document tagged `read_only`.
//! The rest of the window is read-only.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::path::PathBuf;
use std::thread::JoinHandle;

use natasha_doc::search::{self, Found, Query, Scope};
use natasha_doc::semantics::LineIndex;
use natasha_doc::text::At;
use natasha_doc::{Document, Markup, docs, files, format};

use super::find::{Find, count};
use super::line::LineEdit;
use super::{Editor, Opened, Selection};
use crate::action::{Action, FindMode, PromptKind};
use crate::view::Pos;

/// What a search in files found, shown in a window.
pub(super) struct Results {
    pub(super) query: Query,
    pub(super) scope: Scope,
    /// The lines found as they were in their files (as they were last
    /// written from here), by the targets of their links (`notes@3.1`).
    lines: HashMap<String, Original>,
    /// How many files have lines found.
    pub(super) files: usize,
}

/// A line found, as it is in its file.
struct Original {
    path: PathBuf,
    /// Its number, from 1.
    line: usize,
    text: String,
}

/// A search in files running, apart from the window.
pub(super) struct Searching {
    query: Query,
    scope: Scope,
    /// What replaces what it finds, once found (see `Action::SearchFiles`).
    replace: Option<String>,
    handle: JoinHandle<Found>,
}

/// A line found, in the window: the target of its link and where its text
/// is.
struct ResultLine {
    target: String,
    content: Range<usize>,
}

/// What the window of a search shows, as markup: what was searched, then,
/// for each file, a title linking to it and its lines found, each linking
/// to its line.
fn results_source(query: &Query, scope: &Scope, found: &Found) -> (String, HashMap<String, Original>) {
    let things = if *scope == Scope::Documents { ("document", "documents") } else { ("file", "files") };
    let mut summary = format!(
        "{} in {}: {} in {}",
        query.describe(),
        scope.describe(),
        count(found.lines(), "line", "lines"),
        count(found.files.len(), things.0, things.1)
    );
    if found.truncated {
        summary.push_str(&format!(" (only the first {})", search::LIMIT));
    }
    let mut src = format!("{}\n", format::escape(&summary));
    let mut lines = HashMap::new();
    for f in &found.files {
        let name = docs::short_name(&f.path);
        src.push_str(&format!("<h2><a href=\"{}\">{}</a></h2>\n", format::escape_attr(&name), format::escape(&name)));
        for h in &f.lines {
            let col = h.matches.first().map_or(0, |m| h.text[..m.start].chars().count()) + 1;
            let target = format!("{name}@{}.{col}", h.line);
            src.push_str(&format!("<a href=\"{}\">{}</a>: <code>{}</code>\n", format::escape_attr(&target), h.line, format::escape(&h.text)));
            lines.insert(target, Original { path: f.path.clone(), line: h.line, text: h.text.clone() });
        }
    }
    // No empty line after the last.
    src.pop();
    (src, lines)
}

/// The lengths of what two texts have in common at their start and at
/// their end (bytes, whole characters, not overlapping).
fn common_affix(a: &str, b: &str) -> (usize, usize) {
    let p: usize = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum();
    let q: usize = a[p..].chars().rev().zip(b[p..].chars().rev()).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum();
    (p, q)
}

impl Editor {
    /// Whether it shows what a search in files found.
    pub fn is_results(&self) -> bool {
        self.results.is_some()
    }

    /// In a window of what a search in files found: how many lines and
    /// files it found.
    pub fn results_count(&self) -> Option<(usize, usize)> {
        let r = self.results.as_ref()?;
        Some((r.lines.len(), r.files))
    }

    /// The lines found, as the window shows them now.
    fn result_lines(&self) -> Vec<ResultLine> {
        let Some(r) = self.results.as_ref() else { return vec![] };
        let t = &self.doc.text;
        // The links, by where they start.
        let links: HashMap<usize, (natasha_doc::Name, usize)> = t
            .marks
            .iter()
            .filter_map(|m| match m.kind {
                Markup::Link(target) => Some((m.start, (target, m.end))),
                _ => None,
            })
            .collect();
        let mut out = vec![];
        let mut start = 0;
        for line in t.text.split('\n') {
            let end = start + line.len();
            let link = links.get(&start).filter(|(_, e)| *e <= end).map(|(target, e)| (target.get().to_string(), *e));
            if let Some((target, after)) = link
                && r.lines.contains_key(&target)
                && t.text[after..end].starts_with(": ")
            {
                out.push(ResultLine { target, content: after + 2..end });
            }
            start = end + 1;
        }
        out
    }

    /// Where the text of the lines found is (bytes), in a window of what a
    /// search in files found (`None`: it is no such window).
    pub(super) fn result_contents(&self) -> Option<Vec<Range<usize>>> {
        self.results.as_ref()?;
        Some(self.result_lines().into_iter().map(|l| l.content).collect())
    }

    /// Whether lines found were changed and not written.
    pub(super) fn results_changed(&self) -> bool {
        let Some(r) = self.results.as_ref() else { return false };
        self.result_lines().iter().any(|l| r.lines.get(&l.target).is_some_and(|o| o.text != self.doc.text.text[l.content.clone()]))
    }

    /// What an action does in a window of what a search in files found
    /// (`None`: what it does elsewhere): saving writes the lines changed to
    /// their files, and only the text of the lines found is edited.
    pub(super) fn results_input(&mut self, action: &Action) -> Option<bool> {
        use Action::*;
        self.results.as_ref()?;
        let refuse = |e: &mut Editor| {
            e.status = "what a search found is edited only in the text of its lines".into();
            Some(false)
        };
        match action {
            Save => return Some(self.write_results()),
            ToggleSource | Rename(_) | DeleteDocument | Tangle | RunBlock(_) | RunIn(_) | Export(_) => return refuse(self),
            Prompt(k) if !matches!(k, PromptKind::Open | PromptKind::Command | PromptKind::Task | PromptKind::ShellCommand | PromptKind::Section) => {
                return refuse(self);
            }
            // Folding hides the lines of a file; the find bar replaces in the
            // lines' text only.
            ToggleFold(_) | UnfoldAll | Undo | Redo | ReplaceOne | ReplaceAll => return None,
            _ if !action.changes_document() => return None,
            _ => {}
        }
        let typed = match action {
            Insert(t) => !t.contains('\n'),
            Paste => !self.clipboard.contains('\n'),
            DeleteBackward | DeleteForward | Cut => true,
            _ => false,
        };
        let contents = self.result_contents().unwrap_or_default();
        let at = |p: Pos| match p {
            Pos::Text(a) => Some(a.offset),
            _ => None,
        };
        let inside = |s: &Selection| {
            let (Some(a), Some(h)) = (at(s.anchor), at(s.head)) else { return false };
            contents.iter().any(|c| {
                let within = |o: usize| c.start <= o && o <= c.end;
                within(a)
                    && within(h)
                    && (!s.is_empty() && a != h
                        || match action {
                            DeleteBackward => h > c.start,
                            DeleteForward => h < c.end,
                            _ => true,
                        })
            })
        };
        if !typed || self.selections.is_empty() || !self.selections.iter().all(inside) {
            return refuse(self);
        }
        None
    }

    /// Writes the lines found that were changed to their files. A line is
    /// written only when its file still has it as it was found (or last
    /// written from here); a document tagged `read_only` is not written.
    fn write_results(&mut self) -> bool {
        let Some(r) = self.results.as_ref() else { return false };
        let mut by_file: BTreeMap<PathBuf, Vec<(String, usize, String, String)>> = BTreeMap::new();
        for l in self.result_lines() {
            let o = &r.lines[&l.target];
            let new = &self.doc.text.text[l.content];
            if *new != o.text {
                by_file.entry(o.path.clone()).or_default().push((l.target, o.line, o.text.clone(), new.to_string()));
            }
        }
        if by_file.is_empty() {
            self.status = "no line changed: nothing to write".into();
            self.set_saved(self.content());
            return false;
        }
        let mut written: Vec<(String, String)> = vec![];
        let mut files_written = 0;
        let mut problems = vec![];
        for (path, edits) in by_file {
            let name = docs::short_name(&path);
            let mut e = match Editor::open_or_new(&path) {
                Ok(e) if matches!(e.opened, Opened::Document | Opened::Text(_)) && files::exists(&path) => e,
                Ok(_) => {
                    problems.push(format!("{name} is no longer there"));
                    continue;
                }
                Err(err) => {
                    problems.push(format!("cannot read {name}: {err}"));
                    continue;
                }
            };
            if e.doc.read_only() {
                problems.push(format!("{name} is read-only"));
                continue;
            }
            let mut done = vec![];
            for (target, line, old, new) in edits {
                let t = &e.doc.text.text;
                let here = LineIndex::new(t).offset(t, line, None).map(|s| (s, t[s..].find('\n').map_or(t.len(), |k| s + k)));
                let Some((start, end)) = here.filter(|(s, end)| t[*s..*end] == old) else {
                    problems.push(format!("{target} changed since the search"));
                    continue;
                };
                // Only what changed: the formatting around it stays.
                let (p, q) = common_affix(&old, &new);
                let (a, b) = (start + p, end - q);
                let anchor = Pos::Text(At::new(a, e.doc.text.max_depth(a)));
                e.selections = vec![Selection { anchor, head: Pos::Text(At::new(b, 0)) }];
                e.primary = 0;
                e.insert(&new[p..new.len() - q]);
                done.push((target, new));
            }
            if done.is_empty() {
                continue;
            }
            e.selections.clear();
            e.keep_code();
            e.settle_verses();
            e.prune_empty_spans();
            e.save();
            if !e.status.starts_with("saved") {
                problems.push(e.status.clone());
                continue;
            }
            files_written += 1;
            written.extend(done);
        }
        let r = self.results.as_mut().unwrap();
        for (target, new) in &written {
            if let Some(o) = r.lines.get_mut(target) {
                o.text = new.clone();
            }
        }
        self.set_saved(self.content());
        let mut parts = vec![];
        if !written.is_empty() {
            parts.push(format!("wrote {} in {}", count(written.len(), "line", "lines"), count(files_written, "file", "files")));
        }
        if !problems.is_empty() {
            parts.push(format!("not written: {}", problems.join(", ")));
        }
        self.status = parts.join("; ");
        !written.is_empty()
    }

    /// Searches the files for the find bar's query, apart from the window
    /// (see `poll_search`); with its replacement, to replace what it finds.
    pub(super) fn search_files(&mut self, replace: bool) -> bool {
        let Some(f) = self.find.as_ref() else { return false };
        let query = f.query();
        if query.text.is_empty() {
            self.status = "nothing to search for".into();
            return false;
        }
        let matcher = match query.matcher() {
            Ok(m) => m,
            Err(e) => {
                self.status = e;
                return false;
            }
        };
        if self.searching.is_some() {
            self.status = "wait: a search is not done".into();
            return false;
        }
        let replace = replace.then(|| f.replace.text.clone());
        let scope = self.find_scope();
        let s = scope.clone();
        let handle = std::thread::spawn(move || search::search(&s, &matcher, search::LIMIT));
        self.status = format!("searching {} in {}\u{2026}", query.describe(), scope.describe());
        self.searching = Some(Searching { query, scope, replace, handle });
        // What it finds shows in another window.
        if let Some(f) = self.find.as_mut() {
            f.open = false;
            f.focus = None;
        }
        true
    }

    /// Whether a search in files is running from this window.
    pub(super) fn search_running(&self) -> bool {
        self.searching.is_some()
    }

    /// Once the search in files is done, shows what it found in a window of
    /// its own (replaced, when asked to). Whether it was done.
    pub(super) fn poll_search(&mut self) -> bool {
        if !self.searching.as_ref().is_some_and(|s| s.handle.is_finished()) {
            return false;
        }
        let s = self.searching.take().expect("a search");
        let Ok(found) = s.handle.join() else {
            self.status = "the search failed".into();
            return true;
        };
        if found.files.is_empty() {
            self.status = format!("no {} in {} ({})", s.query.describe(), s.scope.describe(), count(found.searched, "file searched", "files searched"));
            return true;
        }
        let (src, lines) = results_source(&s.query, &s.scope, &found);
        let doc = match Document::parse(&src) {
            Ok(d) => d,
            Err(e) => {
                self.status = format!("cannot show what was found: {e}");
                return true;
            }
        };
        let mut out = Editor::new(doc, None);
        out.results = Some(Box::new(Results { query: s.query.clone(), scope: s.scope.clone(), lines, files: found.files.len() }));
        out.find = Some(Find::hidden(&s.query));
        out.clipboard = self.clipboard.clone();
        out.refresh();
        out.set_saved(out.content());
        self.status = format!("found {} in {}", count(found.lines(), "line", "lines"), count(found.files.len(), "file", "files"));
        if let Some(with) = s.replace {
            if let Some(f) = out.find.as_mut() {
                f.mode = FindMode::Replace;
                f.replace = LineEdit::new(with);
                f.open = true;
            }
            // One step to undo, as any action.
            out.run(&Action::ReplaceAll, &super::NoLayout);
            out.status = format!("{}: saving (Ctrl+S) writes them to their files", out.status);
        } else {
            out.status = self.status.clone();
        }
        self.windows.push(out);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::common_affix;

    #[test]
    fn what_changed_is_between_what_is_kept() {
        assert_eq!(common_affix("a ferret here", "a cat here"), (2, 6));
        assert_eq!(common_affix("aaa", "aa"), (2, 0));
        assert_eq!(common_affix("ção", "cão"), (0, 3));
    }
}
