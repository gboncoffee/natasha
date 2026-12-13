//! Folding: a title, a list item or a block of code hides what it holds
//! (see `natasha_doc::folds`), and no cursor is where nothing shows. Folding
//! moves the cursors in what is hidden to the end of the line folded; a
//! cursor going to a hidden place (a link followed there) unfolds what
//! hides it, and so does an edit reaching into it: a line broken on a
//! folded line (then broken), and deleting the line break after one, or
//! the one before the line after what it holds (only unfolded: what would
//! be joined shows first).

use natasha_doc::folds::{self, Fold};
use natasha_doc::text::{At, Shift};

use super::Editor;
use crate::action::Action;
use crate::view::Pos;

/// Whether a fold hides a place.
fn hides(f: &Fold, p: Pos) -> bool {
    match p {
        Pos::Text(At { offset, .. }) | Pos::Before(offset) => f.hides(offset, false),
        Pos::After(offset) => f.hides(offset, true),
        Pos::Source(_) => false,
    }
}

impl Editor {
    /// Folds or unfolds the line starting at `line`.
    fn set_folded(&mut self, line: usize, folded: bool) {
        let Some(i) = self.doc.text.line_mark(line) else { return };
        self.edit_text(|t| {
            t.marks[i].folded = folded;
            Shift::None
        });
    }

    /// What `ToggleFold` does at an offset: the fold of its line, folded,
    /// or else the innermost one holding the line (or of the line).
    pub(super) fn fold_at(&self, offset: usize) -> Option<Fold> {
        let t = &self.doc.text;
        let line = t.line_start(offset.min(t.text.len()));
        let all = folds::all(t);
        all.iter().find(|f| f.line == line && f.folded).or_else(|| all.iter().rev().find(|f| f.line == line || (f.from < line && line <= f.to))).copied()
    }

    /// Folds or unfolds the line holding others at an offset (the main
    /// cursor's, when `None`; see `fold_at`).
    pub(super) fn toggle_fold(&mut self, at: Option<usize>) -> bool {
        let offset = at.or_else(|| self.cursor().and_then(Editor::text_at).map(|a| a.offset));
        let Some(f) = offset.and_then(|o| self.fold_at(o)) else {
            self.status = "nothing to fold here".into();
            return false;
        };
        if f.folded {
            self.set_folded(f.line, false);
            return true;
        }
        // The cursors in what it holds go to the end of its line.
        let end = Pos::Text(At::new(f.from, self.doc.text.max_depth(f.from)));
        let folded = Fold { folded: true, ..f };
        self.map(|p| if hides(&folded, p) { end } else { p });
        self.set_folded(f.line, true);
        self.normalize();
        true
    }

    /// Unfolds every line folded.
    pub(super) fn unfold_all(&mut self) -> bool {
        let lines: Vec<usize> = folds::all(&self.doc.text).into_iter().filter(|f| f.folded).map(|f| f.line).collect();
        if lines.is_empty() {
            self.status = "nothing folded".into();
            return false;
        }
        for line in lines {
            self.set_folded(line, false);
        }
        true
    }

    /// Whether a line of the text is folded.
    fn any_folded(&self) -> bool {
        self.source.is_none() && self.doc.text.marks.iter().any(|m| m.folded)
    }

    /// Unfolds the lines hiding a cursor (gone to a place in what they
    /// hold).
    pub(super) fn reveal_cursors(&mut self) {
        if !self.any_folded() {
            return;
        }
        let places: Vec<Pos> = self.selections.iter().flat_map(|s| [s.anchor, s.head]).collect();
        let lines: Vec<usize> = folds::all(&self.doc.text).into_iter().filter(|f| places.iter().any(|&p| hides(f, p))).map(|f| f.line).collect();
        for line in lines {
            self.set_folded(line, false);
        }
    }

    /// Before an edit at the cursors, unfolds the lines whose hidden text it
    /// would reach into: text with a line break put on a folded line, the
    /// line break after a folded line deleted forward, or the one before the
    /// line after what it holds deleted backward (at the place after a
    /// folded block of code too). Whether it unfolded any.
    pub(super) fn unfold_for(&mut self, action: &Action) -> bool {
        if !self.any_folded() {
            return false;
        }
        let newline = match action {
            Action::Insert(s) => s.contains('\n'),
            Action::Paste => self.clipboard.contains('\n'),
            _ => false,
        };
        let shown = folds::folded(&self.doc.text);
        let mut lines = vec![];
        for s in &self.selections {
            let (lo, _) = self.ordered(*s);
            for f in &shown {
                let reaches = match (action, lo) {
                    (Action::Insert(_) | Action::Paste, Pos::Text(a)) => newline && f.line <= a.offset && a.offset <= f.from,
                    (Action::DeleteForward, Pos::Text(a)) => s.is_empty() && a.offset == f.from,
                    (Action::DeleteBackward, Pos::Text(a)) => s.is_empty() && a.offset == f.to + 1,
                    (Action::DeleteBackward, Pos::After(o)) => s.is_empty() && f.block && o == f.to,
                    _ => false,
                };
                if reaches {
                    lines.push(f.line);
                }
            }
        }
        for &line in &lines {
            self.set_folded(line, false);
        }
        !lines.is_empty()
    }
}
