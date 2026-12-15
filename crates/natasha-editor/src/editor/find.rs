//! The find bar, as in a browser or VS Code: a query typed (`Ctrl+F`), every
//! match of it in the document found as it is typed and highlighted, the
//! first one after the cursor selected; the next and the one before
//! (`Enter`, `Shift+Enter`, `F3`, `Shift+F3`); what replaces them
//! (`Ctrl+H`), one at a time or all at once; and options: capitals told
//! apart, whole words, a regular expression (see `natasha_doc::search`).
//!
//! What is searched is the document's text (what it shows: its markup is
//! not), or its markup while it is open (`Ctrl+E`). A match in what is
//! folded unfolds it once selected.
//!
//! While one of its fields is being typed in, the keys edit it (see
//! `keys::find_binding` for those it takes first); a click in the document
//! leaves the document the keys, the bar still shown and its matches still
//! highlighted. The same bar searches the files (`Ctrl+Shift+F`, see
//! `results`).

use std::ops::Range;
use std::sync::Mutex;

use natasha_doc::search::{Matcher, Query, Scope};
use natasha_doc::text::At;

use super::line::{Edited, LineEdit};
use super::{Editor, Opened, Selection};
use crate::action::{Action, FindField, FindMode, FindOption};
use crate::view::Pos;

/// The find bar of a window.
#[derive(Clone, Debug)]
pub struct Find {
    pub mode: FindMode,
    pub query: LineEdit,
    pub replace: LineEdit,
    /// The field being typed in (`None`: the document has the keys).
    pub focus: Option<FindField>,
    /// Capitals and small letters are told apart.
    pub case: bool,
    /// Only whole words match.
    pub word: bool,
    /// The query is a regular expression.
    pub regex: bool,
    /// Why the query finds nothing: it is not a regular expression.
    pub error: Option<String>,
    /// The bar shows. Hidden, its matches are not highlighted, but in a
    /// window of what a search in files found (see `results`).
    pub open: bool,
    /// The matches (bytes of the document's text, or of its markup while
    /// it is open), in order.
    matches: Vec<Range<usize>>,
    /// The matches are of the markup.
    in_markup: bool,
    /// Where finding as the query is typed starts (where the cursor was
    /// when the bar was shown).
    origin: usize,
    matcher: Option<(Query, Result<Matcher, String>)>,
}

/// The last query of any find bar and its replacement: where a new one
/// starts.
static LAST: Mutex<Option<(Query, String)>> = Mutex::new(None);

impl Find {
    fn new(mode: FindMode, query: &Query, replace: &str) -> Find {
        Find {
            mode,
            query: LineEdit::selected(query.text.clone()),
            replace: LineEdit::new(replace),
            focus: None,
            case: query.case,
            word: query.word,
            regex: query.regex,
            error: None,
            open: true,
            matches: vec![],
            in_markup: false,
            origin: 0,
            matcher: None,
        }
    }

    /// A bar hidden, finding `query`: that of a window of what a search in
    /// files found.
    pub(super) fn hidden(query: &Query) -> Find {
        Find { open: false, query: LineEdit::new(query.text.clone()), ..Find::new(FindMode::Find, query, "") }
    }

    /// What it finds.
    pub fn query(&self) -> Query {
        Query { text: self.query.text.clone(), case: self.case, word: self.word, regex: self.regex }
    }

    /// The matches found (bytes of what is searched), in order.
    pub fn matches(&self) -> &[Range<usize>] {
        &self.matches
    }

    /// The field typed in, when one is.
    fn field(&mut self) -> Option<&mut LineEdit> {
        match self.focus? {
            FindField::Query => Some(&mut self.query),
            FindField::Replace => Some(&mut self.replace),
        }
    }

    /// The query's matcher, made again only when the query changed.
    fn matcher(&mut self) -> Result<Matcher, String> {
        let q = self.query();
        if self.matcher.as_ref().is_none_or(|(old, _)| *old != q) {
            self.matcher = Some((q.clone(), q.matcher()));
        }
        self.matcher.as_ref().unwrap().1.clone()
    }

    /// Keeps the query and its replacement for the next bar.
    fn remember(&self) {
        if !self.query.text.is_empty() {
            *LAST.lock().unwrap() = Some((self.query(), self.replace.text.clone()));
        }
    }
}

impl Editor {
    /// Whether a field of the find bar is being typed in.
    pub fn find_focused(&self) -> bool {
        self.find.as_ref().is_some_and(|f| f.open && f.focus.is_some())
    }

    /// Leaves the document the keys (a click in it), the find bar staying.
    pub(super) fn unfocus_find(&mut self) {
        if let Some(f) = self.find.as_mut() {
            f.focus = None;
        }
    }

    /// The match selected (the main selection is it) and how many there
    /// are, while the find bar shows (or in a window of what a search in
    /// files found).
    pub fn find_count(&self) -> Option<(Option<usize>, usize)> {
        let f = self.find.as_ref().filter(|f| f.open || self.results.is_some())?;
        Some((self.current_match(), f.matches.len()))
    }

    /// Where a search in files from this window goes: the documents of
    /// `~/nat`, or the directory of its file (see `natasha_doc::search::Scope`).
    pub fn find_scope(&self) -> Scope {
        match &self.results {
            Some(r) => r.scope.clone(),
            None => Scope::of(self.name.as_deref(), self.listing.is_some()),
        }
    }

    /// The matches highlighted, as `(block, from, to, selected)` character
    /// ranges, for drawing (see `selected_ranges`).
    pub fn found_ranges(&self) -> Vec<(usize, usize, usize, bool)> {
        let Some(f) = self.find.as_ref().filter(|f| f.open || self.results.is_some()) else { return vec![] };
        let current = self.current_match();
        let mut out = vec![];
        for (i, r) in f.matches.iter().enumerate() {
            let s = self.match_selection(r);
            let (Some(a), Some(b)) = (self.location(s.anchor), self.location(s.head)) else { continue };
            for block in a.0..=b.0 {
                let from = if block == a.0 { a.1 } else { 0 };
                let to = if block == b.0 { b.1 } else { self.view.blocks[block].len };
                if from < to {
                    out.push((block, from, to, Some(i) == current));
                }
            }
        }
        out
    }

    /// Delivers a click on character `index` of a field of the find bar
    /// (its end, past it): it is typed in, its cursor there.
    pub fn pointer_find(&mut self, button: &str, field: FindField, index: usize) -> bool {
        let Some(f) = self.find.as_mut().filter(|f| f.open && button == "Left") else { return false };
        if field == FindField::Replace && f.mode == FindMode::Find {
            f.mode = FindMode::Replace;
        }
        f.focus = Some(field);
        f.field().expect("focused").place(index);
        true
    }

    /// The text searched, and whether it is the markup.
    fn searched(&self) -> (&str, bool) {
        match &self.source {
            Some(src) => (&src.buffer, true),
            None => (&self.doc.text.text, false),
        }
    }

    /// Finds the matches again (the document, or the query, changed): while
    /// the bar shows and finds in the document, or in a window of what a
    /// search in files found (in the lines found only, see `results`).
    pub(super) fn refind(&mut self) {
        let Some(mut f) = self.find.take() else { return };
        f.matches.clear();
        f.error = None;
        let shown = (f.open && f.mode != FindMode::Files) || self.results.is_some();
        if shown && !f.query.text.is_empty() {
            match f.matcher() {
                Ok(m) => {
                    let (text, markup) = self.searched();
                    f.in_markup = markup;
                    f.matches = match self.result_contents().filter(|_| !markup) {
                        Some(contents) => contents.into_iter().flat_map(|c| m.find_all(&text[c.clone()]).into_iter().map(move |r| c.start + r.start..c.start + r.end)).collect(),
                        None => m.find_all(text),
                    };
                }
                Err(e) => f.error = Some(e),
            }
        }
        self.find = Some(f);
    }

    /// What replaces each match: the replacement typed, with the groups of
    /// a regular expression filled in.
    fn replacements(&mut self) -> Vec<(Range<usize>, String)> {
        let Some(mut f) = self.find.take() else { return vec![] };
        let template = f.replace.text.clone();
        let out = match f.matcher() {
            Ok(m) => {
                let (text, _) = self.searched();
                let found = match self.result_contents().filter(|_| !f.in_markup) {
                    Some(contents) => contents
                        .into_iter()
                        .flat_map(|c| m.replace_all(&text[c.clone()], &template).into_iter().map(move |(r, s)| (c.start + r.start..c.start + r.end, s)))
                        .collect(),
                    None => m.replace_all(text, &template),
                };
                found.into_iter().filter(|(r, _)| f.matches.binary_search_by(|m| (m.start, m.end).cmp(&(r.start, r.end))).is_ok()).collect()
            }
            Err(_) => vec![],
        };
        self.find = Some(f);
        out
    }

    /// The selection of a match: inside the spans starting where it starts,
    /// and inside those ending where it ends.
    fn match_selection(&self, r: &Range<usize>) -> Selection {
        if self.find.as_ref().is_some_and(|f| f.in_markup) {
            return Selection { anchor: Pos::Source(r.start), head: Pos::Source(r.end) };
        }
        let t = &self.doc.text;
        Selection { anchor: Pos::Text(At::new(r.start, t.max_depth(r.start))), head: Pos::Text(At::new(r.end, 0)) }
    }

    /// The bytes a selection selects, in order.
    fn selection_bytes(&self, s: Selection) -> Option<Range<usize>> {
        let at = |p: Pos| match p {
            Pos::Text(a) => Some(a.offset),
            Pos::Before(o) | Pos::After(o) | Pos::Source(o) => Some(o),
        };
        let (a, b) = (at(s.anchor)?, at(s.head)?);
        Some(a.min(b)..a.max(b))
    }

    /// The match the main selection selects, if any.
    fn current_match(&self) -> Option<usize> {
        let f = self.find.as_ref()?;
        let r = self.selection_bytes(*self.selections.get(self.primary)?)?;
        f.matches.binary_search_by(|m| (m.start, m.end).cmp(&(r.start, r.end))).ok()
    }

    /// Selects the `i`-th match.
    fn select_match(&mut self, i: usize) {
        let Some(r) = self.find.as_ref().and_then(|f| f.matches.get(i)).cloned() else { return };
        self.selections = vec![self.match_selection(&r)];
        self.primary = 0;
    }

    /// Selects the first match at or after a byte (the first, past the last
    /// one); whether there is one.
    fn seek(&mut self, from: usize) -> bool {
        let Some(f) = self.find.as_ref() else { return false };
        if f.matches.is_empty() {
            return false;
        }
        let i = f.matches.iter().position(|m| m.start >= from).unwrap_or(0);
        self.select_match(i);
        true
    }

    /// The bar shown with the last query, when none is (`F3` before any
    /// `Ctrl+F`).
    fn find_or_last(&mut self) -> bool {
        if self.find.as_ref().is_some_and(|f| f.open || self.results.is_some()) {
            return true;
        }
        let Some((q, r)) = LAST.lock().unwrap().clone() else {
            self.status = "nothing to find: Ctrl+F asks what".into();
            return false;
        };
        let mut f = Find::new(FindMode::Find, &q, &r);
        f.query = LineEdit::new(q.text);
        self.find = Some(f);
        self.refind();
        true
    }

    /// Selects the next match (`forward`) or the one before, from the main
    /// selection (from the start or the end of the document without one),
    /// past the last or the first to the other end.
    fn find_next(&mut self, forward: bool) -> bool {
        if !self.find_or_last() {
            return false;
        }
        let f = self.find.as_ref().unwrap();
        let n = f.matches.len();
        if n == 0 {
            self.status = match &f.error {
                Some(e) => e.clone(),
                None => format!("no {}", f.query().describe()),
            };
            return false;
        }
        let here = self.selections.get(self.primary).and_then(|s| self.selection_bytes(*s));
        let i = if forward {
            let from = here.map_or(0, |r| r.end);
            f.matches.iter().position(|m| m.start >= from).unwrap_or(0)
        } else {
            let to = here.map_or(usize::MAX, |r| r.start);
            f.matches.iter().rposition(|m| m.start < to).unwrap_or(n - 1)
        };
        self.select_match(i);
        true
    }

    /// Runs what the find bar does (see `Action::Find` and the actions after
    /// it); `None` for any other action.
    pub(super) fn find_action(&mut self, action: &Action) -> Option<bool> {
        Some(match action {
            Action::Find(mode) => self.show_find(*mode),
            Action::FindNext => self.find_next(true),
            Action::FindPrevious => self.find_next(false),
            Action::ReplaceOne => self.replace_one(),
            Action::ReplaceAll => self.replace_all(),
            Action::SelectAllMatches => self.select_all_matches(),
            Action::ToggleFindOption(o) => self.toggle_find_option(*o),
            Action::FocusFind(field) => {
                let Some(f) = self.find.as_mut().filter(|f| f.open) else { return Some(false) };
                if *field == FindField::Replace && f.mode == FindMode::Find {
                    f.mode = FindMode::Replace;
                }
                f.focus = Some(*field);
                f.field().expect("focused").select_all();
                true
            }
            Action::CloseFind => match self.find.as_mut().filter(|f| f.open) {
                Some(f) => {
                    f.open = false;
                    f.focus = None;
                    if self.results.is_none() {
                        f.matches.clear();
                    }
                    true
                }
                None => false,
            },
            Action::SearchFiles(with) => self.search_files(*with),
            _ => return None,
        })
    }

    /// Shows the find bar for a mode, typing its query (all of it selected:
    /// the text selected in the document, when on one line, or else the
    /// query it had, or the last one).
    fn show_find(&mut self, mode: FindMode) -> bool {
        if mode != FindMode::Files && matches!(self.opened, Opened::Image | Opened::Directory) {
            return false;
        }
        let selected = self.selections.get(self.primary).and_then(|s| self.selection_bytes(*s)).and_then(|r| {
            let (text, _) = self.searched();
            let t = text.get(r)?;
            (!t.is_empty() && !t.contains('\n') && t.chars().count() <= 200).then(|| t.to_string())
        });
        let origin = self.selections.get(self.primary).and_then(|s| self.selection_bytes(*s)).map_or(0, |r| r.start);
        let was_open = self.find.as_ref().is_some_and(|f| f.open);
        let mut f = match self.find.take() {
            Some(f) if f.open || self.results.is_some() => f,
            _ => {
                let (q, r) = LAST.lock().unwrap().clone().unwrap_or_default();
                Find::new(mode, &q, &r)
            }
        };
        f.open = true;
        if let Some(s) = selected {
            f.query = LineEdit::selected(if f.regex { regex_escape(&s) } else { s });
        } else {
            f.query.select_all();
        }
        // Finding again while replacing goes on replacing.
        f.mode = if mode == FindMode::Find && was_open && f.mode == FindMode::Replace { FindMode::Replace } else { mode };
        let field = if mode == FindMode::Replace && !f.query.text.is_empty() { FindField::Replace } else { FindField::Query };
        f.focus = Some(field);
        if field == FindField::Replace {
            f.replace.select_all();
        }
        f.origin = origin;
        self.find = Some(f);
        self.refind();
        if mode != FindMode::Files && field == FindField::Query {
            self.seek(origin);
        }
        true
    }

    /// The query (or its options) changed: what it finds is found again,
    /// and, in the document, the first match from where finding started
    /// is selected.
    fn query_changed(&mut self) {
        self.refind();
        let Some(f) = self.find.as_ref() else { return };
        f.remember();
        if f.mode != FindMode::Files {
            let origin = f.origin;
            self.seek(origin);
        }
    }

    fn toggle_find_option(&mut self, o: FindOption) -> bool {
        if !self.find_or_last() {
            return false;
        }
        let f = self.find.as_mut().unwrap();
        let on = match o {
            FindOption::Case => &mut f.case,
            FindOption::Word => &mut f.word,
            FindOption::Regex => &mut f.regex,
        };
        *on = !*on;
        self.query_changed();
        true
    }

    /// Replaces the match selected and selects the next one; without one
    /// selected, selects the next one.
    fn replace_one(&mut self) -> bool {
        if !self.find_or_last() {
            return false;
        }
        let Some(i) = self.current_match() else { return self.find_next(true) };
        let reps = self.replacements();
        let r = self.find.as_ref().unwrap().matches[i].clone();
        let Some((_, with)) = reps.into_iter().find(|(m, _)| *m == r) else { return false };
        self.selections = vec![self.match_selection(&r)];
        self.primary = 0;
        self.insert(&with);
        self.refresh();
        if let Some(f) = self.find.as_ref() {
            f.remember();
        }
        self.find_next(true);
        true
    }

    /// Replaces every match (one step to undo).
    pub(super) fn replace_all(&mut self) -> bool {
        if !self.find_or_last() {
            return false;
        }
        let reps = self.replacements();
        if reps.is_empty() {
            self.status = format!("no {}", self.find.as_ref().unwrap().query().describe());
            return false;
        }
        self.selections = reps.iter().map(|(r, _)| self.match_selection(r)).collect();
        self.primary = 0;
        for (i, (_, with)) in reps.iter().enumerate() {
            self.insert_one(i, with);
        }
        self.selections.truncate(1);
        self.refresh();
        self.normalize();
        if let Some(f) = self.find.as_ref() {
            f.remember();
        }
        self.status = format!("replaced {}", count(reps.len(), "match", "matches"));
        true
    }

    /// A cursor selecting each match; the document has the keys.
    fn select_all_matches(&mut self) -> bool {
        if !self.find_or_last() {
            return false;
        }
        let current = self.current_match();
        let f = self.find.as_mut().unwrap();
        f.focus = None;
        if f.matches.is_empty() {
            return false;
        }
        let matches = f.matches.clone();
        self.selections = matches.iter().map(|r| self.match_selection(r)).collect();
        self.primary = current.unwrap_or(0);
        self.status = format!("{} selected", count(matches.len(), "match", "matches"));
        true
    }

    /// Edits the field of the find bar being typed in, when the action is
    /// one that edits a line (`None`: the action is not for it).
    pub(super) fn find_edit(&mut self, action: &Action) -> Option<bool> {
        if !self.find_focused() || self.prompt.is_some() {
            return None;
        }
        let clipboard = self.clipboard.clone();
        let f = self.find.as_mut()?;
        let query = f.focus == Some(FindField::Query);
        let line = f.field()?;
        match action {
            Action::Copy | Action::Cut => {
                let text = line.selected_text().to_string();
                if text.is_empty() {
                    return Some(false);
                }
                if *action == Action::Cut {
                    line.replace_selection("");
                }
                self.clipboard = text;
                self.copied = true;
                if *action == Action::Cut && query {
                    self.query_changed();
                }
                return Some(true);
            }
            // The document is not undone from the bar.
            Action::Undo | Action::Redo => return Some(false),
            _ => {}
        }
        let edited = match line.apply(action, &clipboard) {
            Some(e) => e,
            // Nothing else moves along a line, nor breaks it.
            None if matches!(action, Action::Insert(_) | Action::Move(_) | Action::Extend(_)) => return Some(false),
            None => return None,
        };
        Some(match edited {
            Edited::Text => {
                if query {
                    self.query_changed();
                } else {
                    self.find.as_ref().unwrap().remember();
                }
                true
            }
            Edited::Cursor => true,
            Edited::Nothing => false,
        })
    }
}

/// `s` as a regular expression matching it.
fn regex_escape(s: &str) -> String {
    let specials = "\\.+*?()|[]{}^$#&-~";
    s.chars().fold(String::new(), |mut out, c| {
        if specials.contains(c) {
            out.push('\\');
        }
        out.push(c);
        out
    })
}

/// `n` things, in words (`1 match`, `3 matches`).
pub(super) fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
