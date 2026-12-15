//! Directories: one opened is listed, an entry a line (see
//! `natasha_doc::listing`), as a file manager lists them. The directories in it
//! show their entries under them, set in, once opened inline (a tree); the
//! line `..` is the directory holding it.
//!
//! Keys go through the entries, select them and open them as `Ctrl+O`
//! would; a click opens one in a window of its own (see `Editor::windows`).
//! Entries are copied or cut, then pasted elsewhere (in any window),
//! renamed, made, moved to the trash or deleted for good. What is selected
//! is kept by paths, so that it stays as the listing is read again (every
//! two seconds, and once something is done). Copying, moving and deleting
//! run apart from the window, one at a time (see [`Job`]): the editor goes
//! on, and says how it went once done.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use natasha_doc::docs::{self, Location};
use natasha_doc::listing::{self, Counts, Entry};
use natasha_doc::{Document, files, trash};

use super::{Editor, Layout, Opened};
use crate::action::{Action, FindMode, Motion, PromptKind};

/// How long a listing is kept before what it shows is read again.
const KEPT: Duration = Duration::from_secs(2);

/// How many lines `PageUp` and `PageDown` go.
const PAGE: usize = 10;

/// A line of a listing.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub entry: Entry,
    /// How deep in the directories opened inline it is (0: in the one
    /// listed).
    pub depth: usize,
    /// A directory: whether its entries show under it.
    pub expanded: Option<bool>,
    pub selected: bool,
    /// The line of the directory holding the one listed (`..`).
    pub up: bool,
}

/// A directory listed, and what is selected in it.
pub struct Listing {
    pub dir: PathBuf,
    /// Its lines, as shown.
    pub rows: Vec<Row>,
    /// Why it (or a directory opened in it) cannot be read.
    pub error: Option<String>,
    /// Hidden entries show.
    pub hidden: bool,
    /// The entries of the directories shown, as last read (or why they
    /// cannot be).
    entries: HashMap<PathBuf, Result<Vec<Entry>, String>>,
    counts: Counts,
    /// The directories opened inline.
    expanded: HashSet<PathBuf>,
    /// The entry keys act on, where a selection with `Shift` starts, and
    /// the entries selected.
    cursor: Option<PathBuf>,
    anchor: Option<PathBuf>,
    selected: Vec<PathBuf>,
    read_at: Instant,
}

impl Listing {
    fn new(dir: PathBuf, hidden: bool) -> Listing {
        let mut l = Listing {
            dir,
            rows: vec![],
            error: None,
            hidden,
            entries: HashMap::new(),
            counts: Counts::default(),
            expanded: HashSet::new(),
            cursor: None,
            anchor: None,
            selected: vec![],
            read_at: Instant::now(),
        };
        l.reload(hidden);
        l
    }

    /// Reads again what it shows (hidden entries too, or not).
    fn reload(&mut self, hidden: bool) {
        self.hidden = hidden;
        self.entries.clear();
        self.read_at = Instant::now();
        self.rebuild();
    }

    /// Its lines again, from the entries read (those of directories shown
    /// and not read yet, read now). What no longer shows is no longer
    /// selected, and the cursor goes to the directory holding it.
    fn rebuild(&mut self) {
        self.error = None;
        let mut rows = vec![];
        if let Some(parent) = self.dir.parent()
            && let Ok(mut e) = Entry::read(parent, self.hidden, &mut self.counts)
        {
            e.name = "..".into();
            rows.push(Row { entry: e, depth: 0, expanded: None, selected: false, up: true });
        }
        let dir = self.dir.clone();
        self.push(&dir, 0, &mut rows);
        self.rows = rows;
        let shown: HashSet<PathBuf> = self.rows.iter().filter(|r| !r.up).map(|r| r.entry.path.clone()).collect();
        self.selected.retain(|p| shown.contains(p));
        if let Some(c) = self.cursor.clone()
            && self.row_of(&c).is_none()
        {
            self.cursor = c.ancestors().skip(1).find(|a| shown.contains(*a)).map(Path::to_path_buf);
        }
        if self.anchor.as_ref().is_some_and(|a| self.row_of(a).is_none()) {
            self.anchor = self.cursor.clone();
        }
        self.mark();
    }

    /// The lines of the entries of `dir`, and of those of the directories
    /// opened in it, under them.
    fn push(&mut self, dir: &Path, depth: usize, rows: &mut Vec<Row>) {
        if !self.entries.contains_key(dir) {
            let read = listing::list(dir, self.hidden, &mut self.counts).map_err(|e| format!("cannot read {}: {e}", docs::short_name(dir)));
            self.entries.insert(dir.to_path_buf(), read);
        }
        let entries = match &self.entries[dir] {
            Ok(entries) => entries.clone(),
            Err(e) => {
                self.error.get_or_insert_with(|| e.clone());
                return;
            }
        };
        for e in entries {
            let open = e.is_dir() && self.expanded.contains(&e.path);
            let path = e.path.clone();
            rows.push(Row { expanded: e.is_dir().then_some(open), entry: e, depth, selected: false, up: false });
            if open {
                self.push(&path, depth + 1, rows);
            }
        }
    }

    /// Marks the lines selected.
    fn mark(&mut self) {
        let selected: HashSet<&PathBuf> = self.selected.iter().collect();
        for r in &mut self.rows {
            r.selected = !r.up && selected.contains(&r.entry.path);
        }
    }

    fn row_of(&self, path: &Path) -> Option<usize> {
        self.rows.iter().position(|r| r.entry.path == path)
    }

    /// The line of the cursor.
    pub fn cursor_row(&self) -> Option<usize> {
        self.cursor.as_deref().and_then(|c| self.row_of(c))
    }

    /// The line of the cursor, when it is an entry (not `..`).
    fn cursor_entry(&self) -> Option<&Row> {
        self.cursor_row().map(|i| &self.rows[i]).filter(|r| !r.up)
    }

    /// How many entries it shows (`..` aside).
    pub fn count(&self) -> usize {
        self.rows.iter().filter(|r| !r.up).count()
    }

    /// How many entries are selected.
    pub fn selected_count(&self) -> usize {
        self.selected.len()
    }

    /// Puts the cursor on a line, selecting it alone (`extend`: selecting
    /// every line from where the selection started).
    fn place(&mut self, row: usize, extend: bool) {
        let path = self.rows[row].entry.path.clone();
        if extend {
            let from = self.anchor.as_deref().and_then(|a| self.row_of(a)).or(self.cursor_row()).unwrap_or(row);
            let (lo, hi) = (from.min(row), from.max(row));
            self.selected = self.rows[lo..=hi].iter().filter(|r| !r.up).map(|r| r.entry.path.clone()).collect();
            self.anchor = Some(self.rows[from].entry.path.clone());
        } else {
            self.anchor = Some(path.clone());
            self.selected = if self.rows[row].up { vec![] } else { vec![path.clone()] };
        }
        self.cursor = Some(path);
        self.mark();
    }

    /// Selects a line too, or no longer (`Ctrl` and a click): the cursor
    /// goes there.
    fn toggle_selected(&mut self, row: usize) {
        let r = &self.rows[row];
        if r.up {
            return;
        }
        let path = r.entry.path.clone();
        match self.selected.iter().position(|p| *p == path) {
            Some(i) => {
                self.selected.remove(i);
            }
            None => self.selected.push(path.clone()),
        }
        self.cursor = Some(path.clone());
        self.anchor = Some(path);
        self.mark();
    }

    /// Selects the entries at `paths` shown, the cursor on the first.
    fn select(&mut self, paths: &[PathBuf]) {
        self.selected = paths.iter().filter(|p| self.row_of(p).is_some()).cloned().collect();
        self.cursor = self.selected.first().cloned().or(self.cursor.take());
        self.anchor = self.cursor.clone();
        self.mark();
    }

    /// The entries what is done acts on: those selected, in order, or else
    /// the cursor's.
    fn chosen(&self) -> Vec<PathBuf> {
        let selected: Vec<PathBuf> = self.rows.iter().filter(|r| r.selected).map(|r| r.entry.path.clone()).collect();
        match selected.is_empty() {
            true => self.cursor_entry().map(|r| vec![r.entry.path.clone()]).unwrap_or_default(),
            false => selected,
        }
    }

    /// Where pasting (or making an entry) puts it: in the directory of the
    /// cursor, beside its file, or else in the one listed.
    fn target(&self) -> PathBuf {
        match self.cursor_entry() {
            Some(r) if r.entry.is_dir() => r.entry.path.clone(),
            Some(r) => r.entry.path.parent().map_or_else(|| self.dir.clone(), Path::to_path_buf),
            None => self.dir.clone(),
        }
    }

    /// Opens inline `dir` and the directories holding it, up to the one
    /// listed (when it is under it).
    fn show(&mut self, dir: &Path) {
        for d in dir.ancestors().take_while(|d| *d != self.dir && d.starts_with(&self.dir)) {
            self.expanded.insert(d.to_path_buf());
        }
    }

    /// Whether the entries of the line `row` show under it.
    fn toggle(&mut self, row: usize) -> bool {
        let Some(r) = self.rows.get(row).filter(|r| r.expanded.is_some() && !r.up) else { return false };
        let path = r.entry.path.clone();
        if !self.expanded.remove(&path) {
            self.expanded.insert(path);
        }
        self.rebuild();
        true
    }
}

/// Entries copied or cut, to paste elsewhere.
#[derive(Clone, Debug, PartialEq, Eq)]
struct FileClip {
    paths: Vec<PathBuf>,
    cut: bool,
}

thread_local! {
    /// The entries copied or cut last: the program's, every window's (its
    /// windows are on one thread), as the clipboard is the desktop's.
    static FILES: RefCell<Option<FileClip>> = const { RefCell::new(None) };
}

/// The entries copied or cut last.
fn files_copied() -> Option<FileClip> {
    FILES.with(|f| f.borrow().clone())
}

fn set_files_copied(clip: Option<FileClip>) {
    FILES.with(|f| *f.borrow_mut() = clip);
}

impl FileClip {
    /// What copying them puts on the clipboard: their paths, one a line.
    /// They are pasted while it still has them.
    fn text(&self) -> String {
        lines(&self.paths)
    }
}

/// Paths, one a line.
fn lines(paths: &[PathBuf]) -> String {
    paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n")
}

/// The name of the entry at a path.
fn name_of(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// Entries, as said: one by its name, others by how many they are.
fn entries_text(paths: &[PathBuf]) -> String {
    match paths {
        [p] => name_of(p),
        _ => format!("{} entries", paths.len()),
    }
}

/// A name typed for an entry, from the directory `dir`: `~/…` is in the
/// home directory, a relative name in `dir`.
fn resolve_in(dir: &Path, name: &str) -> PathBuf {
    match name.strip_prefix("~/") {
        Some(rest) => docs::home().join(rest),
        None if name == "~" => docs::home(),
        None => files::normalize(&files::resolve(Some(dir), name)),
    }
}

/// What a job did: what to say, and the entries it made (selected once
/// done).
pub(super) struct Report {
    status: String,
    made: Vec<PathBuf>,
}

impl Report {
    /// Says what was `done` (`copied`) with the entries it went well with,
    /// and what went wrong with the others.
    fn of(done: &str, made: &[PathBuf], to: &str, failed: &[String]) -> Report {
        let mut parts = vec![];
        if !made.is_empty() {
            parts.push(format!("{done} {}{to}", entries_text(made)));
        }
        parts.extend(failed.iter().cloned());
        Report { status: parts.join("; "), made: made.to_vec() }
    }
}

/// Copying, moving or deleting entries, apart from the window.
pub(super) struct Job {
    what: String,
    handle: JoinHandle<Report>,
}

/// What goes on with the editor from one document to another (see
/// `Editor::enter`): the clipboard, whether hidden entries show and the
/// job running.
pub(super) struct Carried {
    clipboard: String,
    hidden: bool,
    job: Option<Job>,
    /// The search in files running (see `results`).
    searching: Option<super::results::Searching>,
}

impl Editor {
    /// An editor listing the directory at `path`.
    pub(super) fn open_directory_at(path: &Path) -> Editor {
        let dir = files::normalize(&std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()));
        let mut e = Editor::opened_as(Document::default(), Some(dir.clone()), Opened::Directory);
        e.listing = Some(Box::new(Listing::new(dir, false)));
        e
    }

    /// The directory it lists, when it lists one.
    pub fn listing(&self) -> Option<&Listing> {
        self.listing.as_deref()
    }

    /// Takes what goes on with the editor to another document.
    pub(super) fn carried(&mut self) -> Carried {
        Carried { clipboard: std::mem::take(&mut self.clipboard), hidden: self.show_hidden, job: self.job.take(), searching: self.searching.take() }
    }

    /// Goes on with what was carried: a directory listed shows what it
    /// holds now.
    pub(super) fn carry(&mut self, c: Carried) {
        self.clipboard = c.clipboard;
        self.show_hidden = c.hidden;
        self.job = c.job;
        self.searching = c.searching;
        if let Some(l) = self.listing.as_mut() {
            l.reload(c.hidden);
        }
    }

    /// What an action does in a directory listed (`None`: what it does
    /// elsewhere; `Some(false)`: nothing, so that the next of an `Either`
    /// is tried): keys go through its entries.
    pub(super) fn directory_action(&mut self, action: &Action, layout: &dyn Layout) -> Option<bool> {
        use Action::*;
        self.listing.as_ref()?;
        Some(match action {
            Move(m) => self.row_motion(*m, false),
            Extend(m) => self.row_motion(*m, true),
            Insert(t) if t == "\n" => self.open_entry(layout),
            Insert(t) => self.jump_to(t),
            Expand => self.toggle_entry(None),
            ToggleEntry(row) => self.toggle_entry(*row),
            OpenEntry => self.open_entry(layout),
            // `Ctrl+Enter`, nothing asked.
            OpenInWindow => self.open_in_window(layout),
            SubmitTyped if self.prompt.is_none() => self.open_in_window(layout),
            DeleteBackward => self.open_directory(layout),
            DeleteForward | Trash => self.trash(),
            DeleteFiles => self.delete_files(),
            Copy | Cut => self.copy_files(*action == Cut),
            Paste => self.paste_files(),
            OpenWithSystem => self.open_with_system(),
            ToggleHidden => self.toggle_hidden(),
            NewDirectory(name) => self.new_entry(name, true, layout),
            NewFile(name) => self.new_entry(name, false, layout),
            Rename(name) => self.rename_entry(name),
            SingleCursor => {
                let l = self.listing.as_mut()?;
                if let Some(i) = l.cursor_row() {
                    l.place(i, false);
                }
                true
            }
            NoCursor => {
                let l = self.listing.as_mut()?;
                (l.cursor, l.anchor) = (None, None);
                l.selected.clear();
                l.mark();
                true
            }
            Prompt(PromptKind::Rename) if self.listing.as_ref()?.cursor_entry().is_none() => {
                self.status = "no entry to rename".into();
                false
            }
            Prompt(PromptKind::DeleteFiles) if self.listing.as_ref()?.chosen().is_empty() => {
                self.status = "nothing selected".into();
                false
            }
            AddCursor(_) | SelectNode | Node(_) | DeleteNode | AddSibling | Raise | SwapNode(_) | NextHole | PrevHole | Indent | Dedent
            | NextSuggestion | PrevSuggestion | JoinSyllables | ScanVerse | ToggleAutoScansion => false,
            // A directory is searched in its files (`Ctrl+Shift+F`), not in
            // its listing: `Ctrl+H` shows its hidden entries.
            Find(FindMode::Find) => {
                self.status = "a directory is searched in its files: Ctrl+Shift+F".into();
                false
            }
            Find(FindMode::Replace) | FindNext | FindPrevious | SelectAllMatches | ReplaceOne | ReplaceAll | Prompt(PromptKind::Section) => false,
            _ => return None,
        })
    }

    /// The line the cursor goes to: the one before or after it, a page
    /// before or after, the first or the last (without a cursor, `Down`
    /// goes to the first and `Up` to the last). `Right` and `Left` go
    /// through the tree.
    fn row_motion(&mut self, m: Motion, extend: bool) -> bool {
        match m {
            Motion::Right if !extend => return self.expand_or_enter(),
            Motion::Left if !extend => return self.collapse_or_leave(),
            _ => {}
        }
        let Some(l) = self.listing.as_mut().filter(|l| !l.rows.is_empty()) else { return false };
        let last = l.rows.len() - 1;
        let to = match (m, l.cursor_row()) {
            (Motion::Up | Motion::ParagraphUp, None) => last,
            (Motion::Down | Motion::ParagraphDown, None) => 0,
            (Motion::Up, Some(i)) => i.saturating_sub(1),
            (Motion::Down, Some(i)) => (i + 1).min(last),
            (Motion::ParagraphUp, Some(i)) => i.saturating_sub(PAGE),
            (Motion::ParagraphDown, Some(i)) => (i + PAGE).min(last),
            (Motion::LineStart | Motion::DocStart, _) => 0,
            (Motion::LineEnd | Motion::DocEnd, _) => last,
            _ => return false,
        };
        l.place(to, extend);
        true
    }

    /// `Right`: on a directory whose entries do not show, shows them; on
    /// one whose entries show, goes to the first.
    fn expand_or_enter(&mut self) -> bool {
        let Some(l) = self.listing.as_mut() else { return false };
        let Some(i) = l.cursor_row() else { return false };
        let (expanded, depth) = (l.rows[i].expanded, l.rows[i].depth);
        match expanded {
            Some(false) => l.toggle(i),
            Some(true) if l.rows.get(i + 1).is_some_and(|c| c.depth > depth) => {
                l.place(i + 1, false);
                true
            }
            _ => false,
        }
    }

    /// `Left`: on a directory whose entries show, hides them; elsewhere,
    /// goes to the directory holding the entry.
    fn collapse_or_leave(&mut self) -> bool {
        let Some(l) = self.listing.as_mut() else { return false };
        let Some(i) = l.cursor_row() else { return false };
        let depth = l.rows[i].depth;
        if l.rows[i].expanded == Some(true) {
            return l.toggle(i);
        }
        match (0..i).rev().find(|&j| l.rows[j].depth < depth && !l.rows[j].up) {
            Some(j) if depth > 0 => {
                l.place(j, false);
                true
            }
            _ => false,
        }
    }

    /// Shows the entries of the directory of a line (the cursor's, when
    /// `None`) under it, or hides them.
    fn toggle_entry(&mut self, row: Option<usize>) -> bool {
        let Some(l) = self.listing.as_mut() else { return false };
        let toggled = row.or(l.cursor_row()).is_some_and(|i| l.toggle(i));
        if !toggled {
            self.status = "not a directory".into();
        }
        toggled
    }

    /// Goes to the next entry whose name starts with what was typed.
    fn jump_to(&mut self, typed: &str) -> bool {
        let Some(l) = self.listing.as_mut().filter(|l| !l.rows.is_empty()) else { return false };
        let typed = typed.to_lowercase();
        let n = l.rows.len();
        let start = l.cursor_row().map_or(0, |i| i + 1);
        let found = (0..n).map(|k| (start + k) % n).find(|&j| !l.rows[j].up && l.rows[j].entry.name.to_lowercase().starts_with(&typed));
        match found {
            Some(j) => {
                l.place(j, false);
                true
            }
            None => {
                self.status = format!("no entry starts with {typed}");
                false
            }
        }
    }

    /// Opens the entry of the cursor as `Ctrl+O` would (`..`: the directory
    /// holding the one listed).
    fn open_entry(&mut self, layout: &dyn Layout) -> bool {
        let Some(l) = self.listing.as_ref() else { return false };
        let Some(r) = l.cursor_row().map(|i| &l.rows[i]) else {
            self.status = "no entry to open".into();
            return false;
        };
        if r.up {
            return self.open_directory(layout);
        }
        let path = r.entry.path.clone();
        self.goto(Some(&path), &Location::Start, layout)
    }

    /// Opens the entry of the cursor as `Ctrl+O` would, but in a window of
    /// its own (`..`: the directory holding the one listed), hidden entries
    /// shown there as here; this one stays. A file of anything else is
    /// opened with the program the system has for it.
    fn open_in_window(&mut self, layout: &dyn Layout) -> bool {
        let Some(l) = self.listing.as_ref() else { return false };
        let Some(path) = l.cursor_row().map(|i| l.rows[i].entry.path.clone()) else {
            self.status = "no entry to open".into();
            return false;
        };
        self.open_window(&path, &Location::Start, layout)
    }

    /// Shows the hidden entries of the directories listed (`hidden`), or
    /// hides them.
    pub(super) fn hidden_as(&mut self, hidden: bool) {
        self.show_hidden = hidden;
        if let Some(l) = self.listing.as_mut() {
            l.reload(hidden);
        }
    }

    /// Lists the directory of the document, its file selected; in a
    /// directory listed, the one holding it, the one left selected (back
    /// to its listing, as it was, when it was visited from it). A document
    /// without a file: `~/nat`.
    pub(super) fn open_directory(&mut self, layout: &dyn Layout) -> bool {
        let (dir, from) = match (&self.listing, &self.name) {
            (Some(l), _) => match l.dir.parent() {
                Some(p) => (p.to_path_buf(), Some(l.dir.clone())),
                None => {
                    self.status = "no directory holds /".into();
                    return false;
                }
            },
            (None, Some(name)) => {
                let dir = files::dir_of(name).unwrap_or_else(docs::docs_dir);
                let from = name.file_name().map(|n| dir.join(n));
                (dir, from)
            }
            (None, None) => (docs::docs_dir(), None),
        };
        let back = self.parent.as_ref().is_some_and(|p| p.listing.as_ref().is_some_and(|l| l.dir == dir));
        if back && self.jumps.is_empty() && !self.modified() {
            self.go_back(layout);
        } else {
            let depth = self.depth();
            self.visit(&dir);
            if self.depth() == depth {
                return false;
            }
        }
        if let (Some(from), Some(l)) = (from, self.listing.as_mut())
            && let Some(i) = l.row_of(&from)
        {
            l.place(i, false);
        }
        true
    }

    /// Opens the entry of the cursor with the program the system has for
    /// it, as the host does (see `open_file`).
    fn open_with_system(&mut self) -> bool {
        let Some(l) = self.listing.as_ref() else { return false };
        let Some(path) = l.cursor_row().map(|i| l.rows[i].entry.path.clone()) else {
            self.status = "no entry to open".into();
            return false;
        };
        self.status = format!("opened {} with xdg-open", docs::short_name(&path));
        self.open_file = Some(path);
        true
    }

    /// Copies the path of the document's file; in a directory listed,
    /// those of the entries selected (of `..`, the cursor on it).
    pub(super) fn copy_path(&mut self) -> bool {
        let paths = match self.listing.as_deref() {
            Some(l) => match l.chosen() {
                c if c.is_empty() => l.cursor_row().map(|i| vec![l.rows[i].entry.path.clone()]).unwrap_or_default(),
                c => c,
            },
            None => self.name.clone().into_iter().collect(),
        };
        if paths.is_empty() {
            self.status = "no path to copy".into();
            return false;
        }
        self.clipboard = lines(&paths);
        self.copied = true;
        self.status = match paths.as_slice() {
            [p] => format!("copied {}", p.display()),
            _ => format!("copied {} paths", paths.len()),
        };
        true
    }

    /// Shows the hidden entries of the directories listed, or hides them.
    fn toggle_hidden(&mut self) -> bool {
        self.show_hidden = !self.show_hidden;
        if let Some(l) = self.listing.as_mut() {
            l.reload(self.show_hidden);
        }
        self.status = if self.show_hidden { "hidden entries shown" } else { "hidden entries hidden" }.into();
        true
    }

    /// Copies (or cuts) the entries selected: they are pasted elsewhere
    /// (see `paste_files`), their paths on the clipboard.
    fn copy_files(&mut self, cut: bool) -> bool {
        let paths = self.listing.as_ref().map(|l| l.chosen()).unwrap_or_default();
        if paths.is_empty() {
            self.status = "nothing selected".into();
            return false;
        }
        self.status = format!("{} {}", if cut { "cut" } else { "copied" }, entries_text(&paths));
        let clip = FileClip { paths, cut };
        self.clipboard = clip.text();
        self.copied = true;
        set_files_copied(Some(clip));
        true
    }

    /// The entries copied or cut that can be pasted: those whose paths the
    /// clipboard still has.
    fn to_paste(&self) -> Option<FileClip> {
        files_copied().filter(|c| c.text() == self.clipboard)
    }

    /// Whether entries copied or cut can be pasted.
    pub(super) fn can_paste(&self) -> bool {
        self.to_paste().is_some()
    }

    /// Whether a job runs (saying so): another waits for it.
    fn busy(&mut self) -> bool {
        let Some(j) = &self.job else { return false };
        self.status = format!("wait: {} is not done", j.what);
        true
    }

    /// Starts a job, apart from the window.
    fn start(&mut self, what: String, work: impl FnOnce() -> Report + Send + 'static) -> bool {
        self.status = format!("{what}\u{2026}");
        self.job = Some(Job { what, handle: std::thread::spawn(work) });
        true
    }

    /// Pastes the entries copied (copies them) or cut (moves them) where
    /// they go (see `Listing::target`); cut, they are no longer to paste.
    fn paste_files(&mut self) -> bool {
        let Some(clip) = self.to_paste() else {
            self.status = "nothing to paste: copy or cut entries first".into();
            return false;
        };
        if self.busy() {
            return false;
        }
        let Some(l) = self.listing.as_mut() else { return false };
        let dir = l.target();
        l.show(&dir);
        l.rebuild();
        if clip.cut {
            set_files_copied(None);
        }
        let to = format!(" to {}", docs::short_name(&dir));
        let what = format!("{} {}{to}", if clip.cut { "moving" } else { "copying" }, entries_text(&clip.paths));
        self.start(what, move || {
            let (mut made, mut failed) = (vec![], vec![]);
            for p in &clip.paths {
                let done = if clip.cut { files::move_into(p, &dir) } else { files::copy_into(p, &dir) };
                match done {
                    Ok(q) if q == *p => failed.push(format!("{} is there already", name_of(p))),
                    Ok(q) => made.push(q),
                    Err(e) => failed.push(format!("cannot {} {}: {e}", if clip.cut { "move" } else { "copy" }, name_of(p))),
                }
            }
            Report::of(if clip.cut { "moved" } else { "copied" }, &made, &to, &failed)
        })
    }

    /// The entries what is done acts on, the cursor going past them (they
    /// are going).
    fn going(&mut self) -> Vec<PathBuf> {
        let Some(l) = self.listing.as_mut() else { return vec![] };
        let paths = l.chosen();
        let gone = |r: &Row| paths.iter().any(|p| r.entry.path.starts_with(p));
        let last = l.rows.iter().rposition(gone);
        let next = last.and_then(|i| (i + 1..l.rows.len()).find(|&j| !gone(&l.rows[j])).or_else(|| (0..i).rev().find(|&j| !gone(&l.rows[j]))));
        if let Some(j) = next {
            l.place(j, false);
        }
        paths
    }

    /// Moves the entries selected to the trash (see `natasha_doc::trash`).
    fn trash(&mut self) -> bool {
        if self.busy() {
            return false;
        }
        let paths = self.going();
        if paths.is_empty() {
            self.status = "nothing selected".into();
            return false;
        }
        let what = format!("moving {} to the trash", entries_text(&paths));
        self.start(what, move || {
            let (mut done, mut failed) = (vec![], vec![]);
            for p in &paths {
                match trash::to_trash(p) {
                    Ok(_) => done.push(p.clone()),
                    Err(e) => failed.push(format!("cannot move {} to the trash: {e} (Shift+Delete deletes it for good)", name_of(p))),
                }
            }
            Report { made: vec![], ..Report::of("moved", &done, " to the trash", &failed) }
        })
    }

    /// Deletes the entries selected for good (asked first: see
    /// `PromptKind::DeleteFiles`).
    fn delete_files(&mut self) -> bool {
        if self.busy() {
            return false;
        }
        let paths = self.going();
        if paths.is_empty() {
            self.status = "nothing selected".into();
            return false;
        }
        let what = format!("deleting {}", entries_text(&paths));
        self.start(what, move || {
            let (mut done, mut failed) = (vec![], vec![]);
            for p in &paths {
                match files::delete(p) {
                    Ok(()) => done.push(p.clone()),
                    Err(e) => failed.push(format!("cannot delete {}: {e}", name_of(p))),
                }
            }
            Report { made: vec![], ..Report::of("deleted", &done, " for good", &failed) }
        })
    }

    /// Makes a directory (`dir`), or an empty file, of a name where pasting
    /// would put it, and selects it; a file is opened then, as `Ctrl+O`
    /// would.
    fn new_entry(&mut self, name: &str, dir: bool, layout: &dyn Layout) -> bool {
        let name = name.trim();
        let Some(l) = self.listing.as_mut().filter(|_| !name.is_empty()) else { return false };
        let path = resolve_in(&l.target(), name);
        if std::fs::symlink_metadata(&path).is_ok() {
            self.status = format!("{} already exists", docs::short_name(&path));
            return false;
        }
        let made = if dir { std::fs::create_dir_all(&path) } else { files::write(&path, b"") };
        if let Err(e) = made {
            self.status = format!("cannot make {}: {e}", docs::short_name(&path));
            return false;
        }
        if let Some(parent) = path.parent() {
            l.show(parent);
        }
        l.reload(self.show_hidden);
        l.select(std::slice::from_ref(&path));
        let made = format!("made {}", docs::short_name(&path));
        if !dir {
            self.goto(Some(&path), &Location::Start, layout);
        }
        self.status = made;
        true
    }

    /// Renames the entry of the cursor: a name typed is in its directory.
    fn rename_entry(&mut self, name: &str) -> bool {
        let name = name.trim();
        let Some(l) = self.listing.as_mut() else { return false };
        let Some(from) = l.cursor_entry().map(|r| r.entry.path.clone()) else {
            self.status = "no entry to rename".into();
            return false;
        };
        if name.is_empty() {
            return false;
        }
        let to = resolve_in(from.parent().unwrap_or(&l.dir), name);
        if to == from {
            return true;
        }
        if std::fs::symlink_metadata(&to).is_ok() {
            self.status = format!("cannot rename: {} already exists", docs::short_name(&to));
            return false;
        }
        if let Err(e) = std::fs::rename(&from, &to) {
            self.status = format!("cannot rename {}: {e}", name_of(&from));
            return false;
        }
        // What showed under it shows under its new name.
        l.expanded = l
            .expanded
            .drain()
            .map(|p| match p.strip_prefix(&from) {
                Ok(rest) if rest.as_os_str().is_empty() => to.clone(),
                Ok(rest) => to.join(rest),
                Err(_) => p,
            })
            .collect();
        if let Some(parent) = to.parent() {
            l.show(parent);
        }
        l.reload(self.show_hidden);
        l.select(std::slice::from_ref(&to));
        self.status = format!("renamed {} to {}", name_of(&from), docs::short_name(&to));
        true
    }

    /// The line `Name: ` starts with in a directory listed: the name of the
    /// entry of the cursor, and where its cursor is (before its extension).
    pub(super) fn rename_start(&self) -> Option<(String, usize)> {
        let r = self.listing.as_ref()?.cursor_entry()?;
        let name = r.entry.name.clone();
        let at = if r.entry.is_dir() { name.len() } else { files::split_extension(&name).0.len() };
        Some((name, at))
    }

    /// Delivers a click on the line `row` of the directory listed: a click
    /// opens its entry as `Ctrl+O` would, in a window of its own (see
    /// `open_in_window`); with `Ctrl`, it is selected too
    /// (or no longer); with `Shift`, every line from where the selection
    /// started; a right click selects it (unless it is) and shows the menu
    /// of what can be done with it.
    pub fn pointer_row(&mut self, button: &str, count: u32, row: usize, layout: &dyn Layout) -> bool {
        if self.prompt.is_some() {
            return false;
        }
        let Some(l) = self.listing.as_mut().filter(|l| row < l.rows.len()) else { return false };
        match (button, count) {
            ("Left", 1) => {
                l.place(row, false);
                self.run(&Action::OpenInWindow, layout);
            }
            ("Ctrl+Left", _) => l.toggle_selected(row),
            ("Shift+Left", _) => l.place(row, true),
            ("Right", _) => {
                if !l.rows[row].selected {
                    l.place(row, false);
                }
                self.menu = Some(self.context_menu());
            }
            _ => return false,
        }
        true
    }

    /// Delivers a click on the button of the line `row` of the directory
    /// listed: the entries of its directory show under it, or hide.
    pub fn pointer_toggle(&mut self, row: usize, layout: &dyn Layout) -> bool {
        self.run(&Action::ToggleEntry(Some(row)), layout);
        true
    }

    /// Ends the job done, if any (saying how it went, the listing read
    /// again, the entries made selected), and reads the listing again once
    /// it is old. Whether anything changed.
    pub(super) fn poll_directory(&mut self) -> bool {
        let mut changed = false;
        if self.job.as_ref().is_some_and(|j| j.handle.is_finished())
            && let Some(job) = self.job.take()
        {
            let what = job.what;
            let report = job.handle.join().unwrap_or_else(|_| Report { status: format!("{what} failed"), made: vec![] });
            self.status = report.status;
            if let Some(l) = self.listing.as_mut() {
                l.reload(self.show_hidden);
                if !report.made.is_empty() {
                    l.select(&report.made);
                }
            }
            changed = true;
        }
        if let Some(l) = self.listing.as_mut().filter(|l| l.read_at.elapsed() >= KEPT) {
            l.reload(self.show_hidden);
            changed = true;
        }
        changed
    }

    /// Whether entries are being copied, moved or deleted.
    pub(super) fn job_running(&self) -> bool {
        self.job.is_some()
    }
}
