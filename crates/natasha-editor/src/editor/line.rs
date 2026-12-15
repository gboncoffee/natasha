//! A line of text being typed, apart from the document: the line asked for
//! (see `Prompt`) and the fields of the find bar (see `find`). Typing,
//! deleting, pasting and the horizontal motions edit it; with `Shift`, they
//! select in it.

use std::ops::Range;

use super::{next_boundary, prev_boundary};
use crate::action::{Action, Motion};

/// A line of text and its cursor, possibly selecting some of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineEdit {
    pub text: String,
    /// The cursor (a byte offset of `text`).
    pub cursor: usize,
    /// Where the selection started (the text between it and the cursor is
    /// selected), when there is one.
    pub anchor: Option<usize>,
}

/// What an action did to a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edited {
    /// Its text changed.
    Text,
    /// Only its cursor (or selection).
    Cursor,
    /// Nothing: there was nothing to do (nothing to delete).
    Nothing,
}

impl LineEdit {
    /// A line, the cursor at its end.
    pub fn new(text: impl Into<String>) -> LineEdit {
        let text = text.into();
        LineEdit { cursor: text.len(), text, anchor: None }
    }

    /// A line, all of it selected (typing replaces it).
    pub fn selected(text: impl Into<String>) -> LineEdit {
        let mut l = LineEdit::new(text);
        l.select_all();
        l
    }

    pub fn select_all(&mut self) {
        self.cursor = self.text.len();
        self.anchor = (!self.text.is_empty()).then_some(0);
    }

    /// The bytes selected, when some are.
    pub fn selection(&self) -> Option<Range<usize>> {
        let a = self.anchor?;
        (a != self.cursor).then(|| a.min(self.cursor)..a.max(self.cursor))
    }

    /// The text selected (empty: none).
    pub fn selected_text(&self) -> &str {
        self.selection().map_or("", |r| &self.text[r])
    }

    /// Replaces what is selected (or inserts at the cursor) with `s`.
    pub fn replace_selection(&mut self, s: &str) {
        let r = self.selection().unwrap_or(self.cursor..self.cursor);
        self.text.replace_range(r.clone(), s);
        self.cursor = r.start + s.len();
        self.anchor = None;
    }

    /// Edits the line as an action says, when it is one that edits a line
    /// (`None`: it is not). `clipboard` is what pasting inserts (its line
    /// breaks as spaces).
    pub(crate) fn apply(&mut self, action: &Action, clipboard: &str) -> Option<Edited> {
        Some(match action {
            Action::Insert(t) if !t.contains('\n') => {
                self.replace_selection(t);
                Edited::Text
            }
            Action::Paste => {
                let t = clipboard.replace(['\r', '\n'], " ");
                if t.is_empty() && self.selection().is_none() {
                    return Some(Edited::Nothing);
                }
                self.replace_selection(&t);
                Edited::Text
            }
            Action::DeleteBackward | Action::DeleteForward => {
                let r = match self.selection() {
                    Some(r) => r,
                    None if *action == Action::DeleteBackward => match prev_boundary(&self.text, self.cursor) {
                        Some(j) => j..self.cursor,
                        None => return Some(Edited::Nothing),
                    },
                    None => match next_boundary(&self.text, self.cursor) {
                        Some(j) => self.cursor..j,
                        None => return Some(Edited::Nothing),
                    },
                };
                self.text.replace_range(r.clone(), "");
                self.cursor = r.start;
                self.anchor = None;
                Edited::Text
            }
            Action::Move(m) => {
                let to = match (m, self.selection()) {
                    // A selection collapses to its edge.
                    (Motion::Left, Some(r)) => r.start,
                    (Motion::Right, Some(r)) => r.end,
                    _ => self.target(*m)?,
                };
                self.cursor = to;
                self.anchor = None;
                Edited::Cursor
            }
            Action::Extend(m) => {
                let to = self.target(*m)?;
                self.anchor = Some(self.anchor.unwrap_or(self.cursor));
                self.cursor = to;
                Edited::Cursor
            }
            _ => return None,
        })
    }

    /// Where a motion takes the cursor, when it is one along a line.
    fn target(&self, m: Motion) -> Option<usize> {
        let (t, c) = (&self.text, self.cursor);
        let word = |ch: char| ch.is_alphanumeric() || ch == '_';
        Some(match m {
            Motion::Left => prev_boundary(t, c).unwrap_or(0),
            Motion::Right => next_boundary(t, c).unwrap_or(t.len()),
            Motion::LineStart | Motion::DocStart => 0,
            Motion::LineEnd | Motion::DocEnd => t.len(),
            Motion::WordLeft => {
                let before: Vec<(usize, char)> = t[..c].char_indices().collect();
                let mut i = before.len();
                while i > 0 && !word(before[i - 1].1) {
                    i -= 1;
                }
                while i > 0 && word(before[i - 1].1) {
                    i -= 1;
                }
                before.get(i).map_or(c, |(o, _)| *o)
            }
            Motion::WordRight => {
                let mut it = t[c..].char_indices().peekable();
                while it.next_if(|(_, ch)| !word(*ch)).is_some() {}
                while it.next_if(|(_, ch)| word(*ch)).is_some() {}
                it.peek().map_or(t.len(), |(o, _)| c + o)
            }
            _ => return None,
        })
    }

    /// Places the cursor before character `index` (at the end, past it).
    pub fn place(&mut self, index: usize) {
        self.cursor = self.text.char_indices().nth(index).map_or(self.text.len(), |(o, _)| o);
        self.anchor = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_typed_selected_and_deleted() {
        let mut l = LineEdit::selected("old");
        l.apply(&Action::Insert("n".into()), "");
        assert_eq!((l.text.as_str(), l.cursor), ("n", 1));
        l.apply(&Action::Insert("ew words".into()), "");
        l.apply(&Action::Extend(Motion::WordLeft), "");
        assert_eq!(l.selected_text(), "words");
        l.apply(&Action::DeleteBackward, "");
        assert_eq!(l.text, "new ");
        l.apply(&Action::Paste, "a\nb");
        assert_eq!(l.text, "new a b");
        l.apply(&Action::Move(Motion::LineStart), "");
        l.apply(&Action::Move(Motion::WordRight), "");
        assert_eq!(l.cursor, 3);
        assert_eq!(l.apply(&Action::Move(Motion::Up), ""), None);
        l.apply(&Action::Move(Motion::LineEnd), "");
        assert_eq!(l.apply(&Action::DeleteForward, ""), Some(Edited::Nothing));
    }
}
