//! Files changed on disk while open: a document or a file of text whose
//! file another window (the lines a search found, written; a block of code
//! tangled) or another program wrote is read again, when it has no changes
//! of its own; with some, the status says that saving it overwrites what
//! was written.

use std::path::Path;
use std::time::{Duration, Instant};

use natasha_doc::files::Stamp;
use natasha_doc::semantics::LineIndex;
use natasha_doc::text::At;

use super::{Editor, Opened};
use crate::view::Pos;

/// A line and a character of it (both from 1).
type LineCol = (usize, usize);

/// How often its file is looked at.
const CHECKED: Duration = Duration::from_secs(1);

impl Editor {
    /// Reads its file again when it changed on disk and it has no changes of
    /// its own (says so when it has). Whether anything changed.
    pub(super) fn poll_disk(&mut self) -> bool {
        if self.live.is_some() || self.results.is_some() || !matches!(self.opened, Opened::Document | Opened::Text(_)) {
            return false;
        }
        let Some(path) = self.name.clone() else { return false };
        if self.disk_checked.is_some_and(|t| t.elapsed() < CHECKED) {
            return false;
        }
        self.disk_checked = Some(Instant::now());
        let now = Stamp::of(&path);
        if now.is_none() || now == self.disk {
            return false;
        }
        // Written for the first time (or renamed to): nothing to read again.
        if std::mem::replace(&mut self.disk, now).is_none() {
            return false;
        }
        if self.modified() {
            self.status = format!("{} changed on disk: saving it here overwrites that", self.short_name());
            return true;
        }
        self.read_again(&path)
    }

    /// Reads its file again, the cursors staying at their lines and
    /// columns. What was done to it is no longer undone.
    fn read_again(&mut self, path: &Path) -> bool {
        let Ok(fresh) = Editor::open_or_new(path) else { return false };
        if !matches!(fresh.opened, Opened::Document | Opened::Text(_)) {
            return false;
        }
        let old = LineIndex::new(&self.doc.text.text);
        let place = |p: Pos| match p {
            Pos::Text(At { offset: o, .. }) | Pos::Before(o) | Pos::After(o) => Some(old.line_col(&self.doc.text.text, o)),
            Pos::Source(_) => None,
        };
        let places: Vec<[Option<LineCol>; 2]> = self.selections.iter().map(|s| [place(s.anchor), place(s.head)]).collect();
        self.doc = fresh.doc;
        self.opened = fresh.opened;
        self.set_saved(fresh.saved);
        self.disk = fresh.disk;
        self.source = None;
        self.source_dirty = false;
        self.undo.clear();
        self.redo.clear();
        self.group = None;
        self.holes.clear();
        self.on_nodes = false;
        let t = &self.doc.text.text;
        let new = LineIndex::new(t);
        let back = |lc: Option<(usize, usize)>| lc.and_then(|(l, c)| new.offset(t, l, Some(c))).map(|o| Pos::Text(At::new(o, 0)));
        let selections: Vec<super::Selection> = places.into_iter().filter_map(|[a, h]| Some(super::Selection { anchor: back(a)?, head: back(h)? })).collect();
        self.selections = selections;
        self.primary = self.primary.min(self.selections.len().saturating_sub(1));
        self.refresh();
        self.normalize();
        self.status = format!("read {} again: it changed on disk", self.short_name());
        true
    }
}
