//! Rich text: the text of a document between its blocks of code, as one
//! string with its formatting as ranges ([`Mark`]s).
//!
//! Spans (bold, italic) are ranges inside a line, nested or disjoint; a
//! line mark (a heading, a list item) covers exactly the content of one
//! line, without its line break. An anchor ([`Anchor`]) is a named place
//! of the text, between two characters.
//!
//! A place in the text is an [`At`]: a byte offset, and a *depth* telling
//! where it is among the markers of the spans that start or end there (see
//! [`RichText::boundaries`]): `a |*b*` and `a *|b*` are the same offset at
//! depths 0 and 1. Text typed at a place goes inside the spans whose opening
//! marker is before it, and not inside those whose closing marker is.
//!
//! Every edit returns a [`Shift`], which moves other places along.

use crate::{Markup, Name};

/// Formatting of a range of the text (byte offsets).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Mark {
    pub start: usize,
    pub end: usize,
    pub kind: Markup,
    /// For an empty span: how many markers of the other spans at its offset
    /// come before its own (where it is among them).
    pub at: u8,
    /// For a line holding others (a title, a list item, the first line of a
    /// block of code): what it holds is hidden (see `folds`).
    pub folded: bool,
}

impl Mark {
    pub fn span(start: usize, end: usize, kind: Markup) -> Mark {
        Mark { start, end, kind, at: 0, folded: false }
    }

    pub fn is_line(&self) -> bool {
        self.kind.is_line()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RichText {
    pub text: String,
    pub marks: Vec<Mark>,
    /// Named places of the text (`<a id="name"></a>`), in order.
    pub anchors: Vec<Anchor>,
}

/// A named place of the text: right before the byte at `offset`. Text
/// typed there goes after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Anchor {
    pub offset: usize,
    pub name: Name,
}

/// A place in rich text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct At {
    pub offset: usize,
    pub depth: u8,
}

impl At {
    pub fn new(offset: usize, depth: u8) -> At {
        At { offset, depth }
    }
}

/// A marker of a span at an offset: the span (its index in the marks) and
/// whether it opens it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Marker {
    pub mark: usize,
    pub open: bool,
}

/// How an edit moves the places in the text.
#[derive(Clone, Debug, PartialEq)]
pub enum Shift {
    None,
    /// `len` bytes inserted at `at` (places there at its depth or deeper
    /// go after them).
    Insert { at: At, len: usize },
    /// Bytes `from..to` removed (places inside go to `from`, at `depth`).
    Delete { from: usize, to: usize, depth: u8 },
    /// Markers removed: at each offset, the depths they had.
    Unmark(Vec<(usize, u8)>),
    /// A line break inserted at `at`: places after it go to the next line.
    Break { at: At, len: usize },
    /// Several shifts, in order.
    Seq(Vec<Shift>),
}

impl Shift {
    pub fn map(&self, p: At) -> At {
        match self {
            Shift::None => p,
            Shift::Insert { at, len } | Shift::Break { at, len } => {
                if p.offset > at.offset {
                    At::new(p.offset + len, p.depth)
                } else if p.offset == at.offset && p.depth >= at.depth {
                    At::new(p.offset + len, p.depth - at.depth)
                } else {
                    p
                }
            }
            Shift::Delete { from, to, depth } => {
                if p.offset >= *to {
                    At::new(p.offset - (to - from), p.depth)
                } else if p.offset > *from {
                    At::new(*from, *depth)
                } else {
                    p
                }
            }
            Shift::Unmark(removed) => {
                let n = removed.iter().filter(|(o, d)| *o == p.offset && *d < p.depth).count();
                At::new(p.offset, p.depth - n as u8)
            }
            Shift::Seq(xs) => xs.iter().fold(p, |p, s| s.map(p)),
        }
    }
}

fn is_span(m: &Mark) -> bool {
    !m.is_line()
}

impl RichText {
    pub fn plain(text: impl Into<String>) -> RichText {
        RichText { text: text.into(), marks: vec![], anchors: vec![] }
    }

    /// A text that is one block: every line of it a line of `kind` (a
    /// block of code, for a file of text; see `files::Kind::Text`).
    pub fn code(text: impl Into<String>, kind: Markup) -> RichText {
        let mut t = RichText::plain(text);
        t.marks = t.lines().map(|(s, e)| Mark::span(s, e, kind)).collect();
        t
    }

    /// Whether it is one block of lines of `kind` (see [`RichText::code`]),
    /// none folded.
    pub fn is_code(&self, kind: Markup) -> bool {
        self.anchors.is_empty()
            && self.marks.len() == self.lines().count()
            && self.lines().zip(&self.marks).all(|((s, e), m)| m.kind == kind && m.start == s && m.end == e && !m.folded)
    }

    /// The markers of spans at an offset, in order: the closing markers of
    /// the spans ending there (innermost first), then the opening markers
    /// of those starting there (outermost first); an empty span's two
    /// markers go among them where it was made.
    pub fn boundaries(&self, offset: usize) -> Vec<Marker> {
        let spans = || self.marks.iter().enumerate().filter(|(_, m)| is_span(m));
        let mut closers: Vec<usize> =
            spans().filter(|(_, m)| m.end == offset && m.start < m.end).map(|(i, _)| i).collect();
        closers.sort_by_key(|&i| (std::cmp::Reverse(self.marks[i].start), std::cmp::Reverse(i)));
        let mut openers: Vec<usize> =
            spans().filter(|(_, m)| m.start == offset && m.start < m.end).map(|(i, _)| i).collect();
        openers.sort_by_key(|&i| (std::cmp::Reverse(self.marks[i].end), i));
        let mut seq: Vec<Marker> = closers
            .into_iter()
            .map(|mark| Marker { mark, open: false })
            .chain(openers.into_iter().map(|mark| Marker { mark, open: true }))
            .collect();
        let mut empties: Vec<usize> = spans().filter(|(_, m)| m.start == offset && m.end == offset).map(|(i, _)| i).collect();
        empties.sort_by_key(|&i| (self.marks[i].at, i));
        for (k, i) in empties.into_iter().enumerate() {
            let at = (self.marks[i].at as usize + 2 * k).min(seq.len());
            seq.insert(at, Marker { mark: i, open: false });
            seq.insert(at, Marker { mark: i, open: true });
        }
        seq
    }

    /// The deepest place at an offset (right before what follows it).
    pub fn max_depth(&self, offset: usize) -> u8 {
        self.boundaries(offset).len() as u8
    }

    /// The spans a place is inside of.
    pub fn spans_at(&self, at: At) -> Vec<usize> {
        let seq = self.boundaries(at.offset);
        self.marks
            .iter()
            .enumerate()
            .filter(|(i, m)| {
                if !is_span(m) {
                    return false;
                }
                let open = seq.iter().position(|k| k.mark == *i && k.open);
                let close = seq.iter().position(|k| k.mark == *i && !k.open);
                let after_open = match open {
                    Some(k) => k < at.depth as usize,
                    None => m.start < at.offset,
                };
                let before_close = match close {
                    Some(k) => k >= at.depth as usize,
                    None => m.end > at.offset,
                };
                after_open && before_close
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Start of the line holding an offset.
    pub fn line_start(&self, offset: usize) -> usize {
        self.text[..offset].rfind('\n').map_or(0, |k| k + 1)
    }

    /// End of the line holding an offset (before its line break).
    pub fn line_end(&self, offset: usize) -> usize {
        self.text[offset..].find('\n').map_or(self.text.len(), |k| offset + k)
    }

    /// The line mark of the line holding an offset.
    pub fn line_mark(&self, offset: usize) -> Option<usize> {
        let ls = self.line_start(offset);
        self.marks.iter().position(|m| m.is_line() && m.start == ls)
    }

    /// The kind of the line holding an offset.
    pub fn line_kind(&self, offset: usize) -> Option<Markup> {
        self.line_mark(offset).map(|i| self.marks[i].kind)
    }

    /// The line holding an offset is code (a line of a block of code), or the
    /// place is inside code in the text.
    pub fn in_code(&self, at: At) -> bool {
        self.line_kind(at.offset).is_some_and(Markup::is_code) || self.spans_at(at).iter().any(|&i| self.marks[i].kind.is_code())
    }

    fn shift_anchors(&mut self, from: usize, n: usize) {
        for a in &mut self.anchors {
            if a.offset > from {
                a.offset += n;
            }
        }
    }

    fn sort(&mut self) {
        // Line marks first, then spans outermost first; empty spans keep their place.
        self.marks.sort_by_key(|m| (!m.is_line(), m.start, std::cmp::Reverse(m.end)));
    }

    /// Inserts text (without line breaks) at a place.
    fn insert_inline(&mut self, at: At, s: &str) -> Shift {
        let n = s.len();
        if n == 0 {
            return Shift::None;
        }
        let o = at.offset;
        let seq = self.boundaries(o);
        let mut moved_empty = vec![];
        for (i, m) in self.marks.iter_mut().enumerate() {
            if m.is_line() {
                if m.start <= o && o <= m.end {
                    m.end += n;
                } else if m.start > o {
                    m.start += n;
                    m.end += n;
                }
                continue;
            }
            let open = seq.iter().position(|k| k.mark == i && k.open);
            let close = seq.iter().position(|k| k.mark == i && !k.open);
            match open {
                Some(k) if k >= at.depth as usize => m.start += n,
                Some(_) => {}
                None if m.start > o => m.start += n,
                None => {}
            }
            match close {
                Some(k) if k >= at.depth as usize => m.end += n,
                Some(_) => {}
                None if m.end > o => m.end += n,
                None => {}
            }
            if m.start == m.end && m.start == o + n {
                moved_empty.push(i);
            }
        }
        // An empty span that moved along keeps its place among the markers that moved.
        for i in moved_empty {
            let k = seq.iter().position(|x| x.mark == i).unwrap_or(0);
            let before = seq[at.depth as usize..k.max(at.depth as usize)].iter().filter(|x| self.marks[x.mark].start != self.marks[x.mark].end).count();
            self.marks[i].at = before as u8;
        }
        self.text.insert_str(o, s);
        self.shift_anchors(o, n);
        Shift::Insert { at, len: n }
    }

    /// Inserts text at a place: line breaks follow [`RichText::break_line`].
    /// Returns the place after it.
    pub fn insert(&mut self, at: At, s: &str) -> (At, Shift) {
        let mut shifts = vec![];
        let mut p = at;
        let s: String = s.chars().filter(|c| *c != '\r').collect();
        for (i, piece) in s.split('\n').enumerate() {
            if i > 0 {
                let (q, sh) = self.break_line(p);
                p = q;
                shifts.push(sh);
            }
            let sh = self.insert_inline(p, piece);
            p = sh.map(p);
            shifts.push(sh);
        }
        (p, Shift::Seq(shifts))
    }

    /// A line break typed at a place: spans around it are closed before it
    /// and opened again after it; a list item goes on in a new item (an
    /// empty one stops being an item, and no line break is added); a
    /// heading goes on in plain text; a line of code goes on in code, and a
    /// line of a verse in the verse.
    pub fn break_line(&mut self, at: At) -> (At, Shift) {
        let o = at.offset;
        if let Some(li) = self.line_mark(o) {
            let m = self.marks[li];
            if m.start == m.end && m.kind.is_list() {
                let sh = self.remove_mark(li);
                return (sh.map(at), sh);
            }
        }
        let inside = self.spans_at(at);
        let line = self.line_mark(o);
        let seq = self.boundaries(o);
        let n = 1;
        let mut new_marks = vec![];
        let mut split = vec![];
        for (i, m) in self.marks.iter_mut().enumerate() {
            if m.is_line() {
                if Some(i) == line {
                    let end = m.end;
                    m.end = o;
                    if !matches!(m.kind, Markup::Heading(..)) {
                        new_marks.push(Mark::span(o + n, end + n, next_line_kind(m.kind)));
                    }
                } else if m.start > o {
                    m.start += n;
                    m.end += n;
                }
                continue;
            }
            if inside.contains(&i) {
                let end = m.end;
                m.end = o;
                split.push(i);
                if end > o {
                    new_marks.push(Mark::span(o + n, end + n, m.kind));
                }
                continue;
            }
            let opener_after = seq.iter().position(|k| k.mark == i && k.open).is_some_and(|k| k >= at.depth as usize);
            if m.end > o || (m.start == o && opener_after) {
                m.start += n;
                m.end += n;
            }
        }
        self.text.insert(o, '\n');
        self.shift_anchors(o, n);
        let mut k = 0;
        self.marks.retain(|m| {
            let keep = !(split.contains(&k) && m.start == m.end);
            k += 1;
            keep
        });
        self.marks.extend(new_marks);
        self.sort();
        (At::new(o + n, 0), Shift::Break { at: At::new(o, at.depth), len: n })
    }

    /// Removes bytes `from..to` (on character boundaries): spans left empty
    /// go away, lines joined keep the mark of the first one, anchors inside
    /// the range go away.
    pub fn delete(&mut self, from: At, to: usize) -> Shift {
        let a = from.offset;
        let b = to;
        if b <= a {
            return Shift::None;
        }
        let len = b - a;
        self.anchors.retain(|x| x.offset <= a || x.offset >= b);
        for x in &mut self.anchors {
            if x.offset >= b {
                x.offset -= len;
            }
        }
        let clip = |x: usize| if x <= a { x } else if x >= b { x - len } else { a };
        let was_empty: Vec<bool> = self.marks.iter().map(|m| m.start == m.end).collect();
        for m in &mut self.marks {
            m.start = clip(m.start);
            m.end = clip(m.end);
        }
        self.text.replace_range(a..b, "");
        let mut keep = vec![];
        let text = &self.text;
        let line_start = |o: usize| text[..o].rfind('\n').map_or(0, |k| k + 1);
        let line_end = |o: usize| text[o..].find('\n').map_or(text.len(), |k| o + k);
        let mut seen_lines = vec![];
        for (m, empty) in self.marks.iter().zip(was_empty) {
            let mut m = *m;
            if m.is_line() {
                // A line mark stays on a line it starts; joined lines keep the first one's.
                if line_start(m.start) != m.start || seen_lines.contains(&m.start) {
                    continue;
                }
                seen_lines.push(m.start);
                m.end = line_end(m.start);
            } else if m.start == m.end && !empty {
                continue;
            }
            keep.push(m);
        }
        self.marks = keep;
        self.sort();
        Shift::Delete { from: a, to: b, depth: from.depth }
    }

    /// Removes a mark: its text stays, plain.
    pub fn remove_mark(&mut self, i: usize) -> Shift {
        let m = self.marks[i];
        let mut removed = vec![];
        if !m.is_line() {
            for o in if m.start == m.end { vec![m.start] } else { vec![m.start, m.end] } {
                for (k, x) in self.boundaries(o).iter().enumerate() {
                    if x.mark == i {
                        removed.push((o, k as u8));
                    }
                }
            }
        }
        self.marks.remove(i);
        Shift::Unmark(removed)
    }

    /// Removes the formatting of a line (its mark), one level at a time: a
    /// line of a verse in a quote stays in the quote (see `Markup::outer`),
    /// any other is plain.
    pub fn unwrap_line(&mut self, i: usize) -> Shift {
        match self.marks[i].kind.outer() {
            Some(outer) => {
                self.marks[i].kind = outer;
                Shift::None
            }
            None => self.remove_mark(i),
        }
    }

    /// Adds an empty span at a place; returns the place inside it.
    pub fn add_span(&mut self, at: At, kind: Markup) -> (At, Shift) {
        // Markers of the other spans before the place (empty ones not counted).
        let before =
            self.boundaries(at.offset).iter().take(at.depth as usize).filter(|k| self.marks[k.mark].start != self.marks[k.mark].end).count();
        self.marks.push(Mark { start: at.offset, end: at.offset, kind, at: before as u8, folded: false });
        self.sort();
        let inside = At::new(at.offset, at.depth + 1);
        (inside, Shift::Insert { at: At::new(at.offset, at.depth + 1), len: 0 })
    }

    /// Starts a plain, empty line right before the line starting at
    /// `offset` (which keeps its formatting, one line down).
    pub fn line_before(&mut self, offset: usize) -> Shift {
        for m in &mut self.marks {
            if m.start >= offset {
                m.start += 1;
                m.end += 1;
            }
        }
        self.text.insert(offset, '\n');
        for a in &mut self.anchors {
            if a.offset >= offset {
                a.offset += 1;
            }
        }
        Shift::Insert { at: At::new(offset, 0), len: 1 }
    }

    /// Starts a plain, empty line right after the line ending at `end`
    /// (which keeps its formatting; what follows goes one line down).
    pub fn line_after(&mut self, end: usize) -> Shift {
        for m in &mut self.marks {
            if m.start > end {
                m.start += 1;
                m.end += 1;
            }
        }
        self.text.insert(end, '\n');
        for a in &mut self.anchors {
            if a.offset > end {
                a.offset += 1;
            }
        }
        Shift::Insert { at: At::new(end + 1, 0), len: 1 }
    }

    /// Formats bytes `start..end` of a line as a span, when it nests with the
    /// other spans (and, for a link, is in no other link; an image's text is
    /// plain: no span is inside it): true when done.
    pub fn wrap(&mut self, start: usize, end: usize, kind: Markup) -> bool {
        if start >= end || end > self.text.len() || self.text[start..end].contains('\n') {
            return false;
        }
        let spans = || self.marks.iter().filter(|m| !m.is_line() && m.start < m.end);
        let crosses = spans().any(|m| (m.start < start && start < m.end && m.end < end) || (start < m.start && m.start < end && end < m.end));
        let in_link = matches!(kind, Markup::Link(_)) && spans().any(|m| matches!(m.kind, Markup::Link(_)) && m.start < end && start < m.end);
        let in_image = spans().any(|m| matches!(m.kind, Markup::Image(..)) && m.start <= start && end <= m.end);
        let holds = matches!(kind, Markup::Image(..)) && spans().any(|m| start <= m.start && m.end <= end);
        if crosses || in_link || in_image || holds {
            return false;
        }
        self.marks.push(Mark::span(start, end, kind));
        self.sort();
        true
    }

    /// Makes the line holding an offset a line of a kind (replacing its
    /// mark, folded as it was).
    pub fn set_line(&mut self, offset: usize, kind: Markup) {
        let folded = self.line_mark(offset).is_some_and(|i| self.marks.remove(i).folded);
        let (s, e) = (self.line_start(offset), self.line_end(offset));
        self.marks.push(Mark { folded, ..Mark::span(s, e, kind) });
        self.sort();
    }

    /// Splits the text at a line start: what is before (without the line
    /// break before it) and what is from it on.
    pub fn split_at_line(&self, offset: usize) -> (RichText, RichText) {
        let ls = self.line_start(offset);
        let before_end = ls.saturating_sub(1);
        let mut a = RichText { text: self.text[..before_end].to_string(), ..RichText::default() };
        let mut b = RichText { text: self.text[ls..].to_string(), ..RichText::default() };
        for x in &self.anchors {
            if x.offset >= ls {
                b.anchors.push(Anchor { offset: x.offset - ls, ..*x });
            } else {
                a.anchors.push(Anchor { offset: x.offset.min(before_end), ..*x });
            }
        }
        for m in &self.marks {
            if m.end <= before_end && (m.start < before_end || m.end < ls || ls == 0) && m.start < ls {
                a.marks.push(*m);
            } else if m.start >= ls {
                b.marks.push(Mark { start: m.start - ls, end: m.end - ls, ..*m });
            }
        }
        if ls == 0 {
            a = RichText::default();
        }
        (a, b)
    }

    /// The text followed by another one, on the next line.
    pub fn join(&self, other: &RichText) -> RichText {
        let base = self.text.len() + 1;
        let mut out = self.clone();
        out.text.push('\n');
        out.text.push_str(&other.text);
        out.marks.extend(other.marks.iter().map(|m| Mark { start: m.start + base, end: m.end + base, ..*m }));
        out.anchors.extend(other.anchors.iter().map(|x| Anchor { offset: x.offset + base, ..*x }));
        out
    }
}

impl RichText {
    /// Cut at an offset: what is before and what is after (marks across the
    /// cut are cut too; a line mark goes with its line's start).
    pub fn split_at(&self, offset: usize) -> (RichText, RichText) {
        let mut a = RichText { text: self.text[..offset].to_string(), ..RichText::default() };
        let mut b = RichText { text: self.text[offset..].to_string(), ..RichText::default() };
        for m in &self.marks {
            if m.start < offset || (m.start == offset && m.end == offset && offset > 0 && !m.is_line()) {
                let mut x = *m;
                x.end = x.end.min(offset);
                if x.start < x.end || m.start == m.end || m.is_line() {
                    a.marks.push(x);
                }
            }
            if m.end > offset || (m.start >= offset && (m.is_line() || m.start < m.end)) {
                if m.start < offset && m.is_line() {
                    continue;
                }
                let mut x = *m;
                x.start = x.start.max(offset) - offset;
                x.end -= offset;
                if x.start < x.end || m.is_line() {
                    b.marks.push(x);
                }
            }
        }
        for x in &self.anchors {
            if x.offset < offset {
                a.anchors.push(*x);
            } else {
                b.anchors.push(Anchor { offset: x.offset - offset, ..*x });
            }
        }
        (a, b)
    }

    /// The first offset after `offset` where a span starts or ends (the
    /// text's length when none does).
    pub fn next_span_edge(&self, offset: usize) -> usize {
        self.marks
            .iter()
            .filter(|m| !m.is_line())
            .flat_map(|m| [m.start, m.end])
            .filter(|&o| o > offset)
            .min()
            .unwrap_or(self.text.len())
    }

    /// Adds an anchor at an offset (replacing one of the same name).
    pub fn add_anchor(&mut self, offset: usize, name: Name) {
        self.anchors.retain(|a| a.name != name);
        let i = self.anchors.partition_point(|a| a.offset <= offset);
        self.anchors.insert(i, Anchor { offset, name });
    }

    /// Removes the anchors at an offset; true when there was one.
    pub fn remove_anchors_at(&mut self, offset: usize) -> bool {
        let n = self.anchors.len();
        self.anchors.retain(|a| a.offset != offset);
        self.anchors.len() != n
    }

    /// Its lines, as byte ranges.
    pub fn lines(&self) -> Lines<'_> {
        Lines { text: &self.text, at: Some(0) }
    }
}

/// The lines of a text: `(start, end)` byte offsets, `end` before the line break.
pub struct Lines<'a> {
    text: &'a str,
    at: Option<usize>,
}

impl Iterator for Lines<'_> {
    type Item = (usize, usize);

    fn next(&mut self) -> Option<(usize, usize)> {
        let start = self.at?;
        let end = self.text[start..].find('\n').map_or(self.text.len(), |k| start + k);
        self.at = (end < self.text.len()).then_some(end + 1);
        Some((start, end))
    }
}

/// The kind of the line after a line of a kind broken in two.
pub fn next_line_kind(k: Markup) -> Markup {
    match k {
        Markup::Numbered { indent, n } => Markup::Numbered { indent, n: n + 1 },
        Markup::Check { indent, .. } => Markup::Check { indent, done: false },
        k => k,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bold(s: usize, e: usize) -> Mark {
        Mark::span(s, e, Markup::Bold)
    }

    fn rt(text: &str, marks: Vec<Mark>) -> RichText {
        RichText { text: text.into(), marks, anchors: vec![] }
    }

    #[test]
    fn depth_decides_inside_or_outside() {
        // "a *b* c": offset 2 is before or after the opening marker.
        let t = rt("a b c", vec![bold(2, 3)]);
        assert_eq!(t.boundaries(2), [Marker { mark: 0, open: true }]);
        let mut x = t.clone();
        x.insert(At::new(2, 0), "X");
        assert_eq!((x.text.as_str(), x.marks[0]), ("a Xb c", bold(3, 4)));
        let mut x = t.clone();
        let (after, _) = x.insert(At::new(2, 1), "X");
        assert_eq!((x.text.as_str(), x.marks[0], after), ("a Xb c", bold(2, 4), At::new(3, 0)));
        // At the end: before the closing marker, inside.
        let mut x = t.clone();
        x.insert(At::new(3, 0), "Y");
        assert_eq!(x.marks[0], bold(2, 4));
        let mut x = t;
        x.insert(At::new(3, 1), "Y");
        assert_eq!(x.marks[0], bold(2, 3));
    }

    #[test]
    fn nested_markers_are_ordered() {
        // "*/a/*": closers innermost first, openers outermost first.
        let t = rt("a", vec![bold(0, 1), Mark::span(0, 1, Markup::Italic)]);
        assert_eq!(t.boundaries(0).iter().map(|k| k.mark).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(t.boundaries(1).iter().map(|k| k.mark).collect::<Vec<_>>(), [1, 0]);
        assert_eq!(t.spans_at(At::new(0, 1)), [0]);
        assert_eq!(t.spans_at(At::new(0, 2)), [0, 1]);
        assert_eq!(t.spans_at(At::new(1, 1)), [0]);
    }

    #[test]
    fn empty_spans_fill_as_typed() {
        let mut t = rt("ab", vec![]);
        let (inside, _) = t.add_span(At::new(1, 0), Markup::Bold);
        assert_eq!(inside, At::new(1, 1));
        let (after, _) = t.insert(inside, "XY");
        assert_eq!((t.text.as_str(), t.marks[0], after), ("aXYb", bold(1, 3), At::new(3, 0)));
        // Inside a span, at its end: the new one is inside it.
        let mut t = rt("ab", vec![bold(0, 2)]);
        let (inside, _) = t.add_span(At::new(2, 0), Markup::Italic);
        t.insert(inside, "c");
        assert_eq!(t.marks, [bold(0, 3), Mark::span(2, 3, Markup::Italic)]);
    }

    #[test]
    fn deleting_clips_marks() {
        let mut t = rt("a bc d", vec![bold(2, 4)]);
        t.delete(At::new(1, 0), 3);
        assert_eq!((t.text.as_str(), t.marks[0]), ("ac d", bold(1, 2)));
        // A span emptied by deleting goes away.
        let mut t = rt("a b c", vec![bold(2, 3)]);
        t.delete(At::new(2, 0), 3);
        assert!(t.marks.is_empty());
        // Joined lines keep the first line's mark, up to the new end of the line.
        let mut t = rt("x\ny\nz", vec![Mark::span(0, 1, Markup::Heading(1, Name::new(""))), Mark::span(2, 3, Markup::Bullet { indent: 0 })]);
        t.delete(At::new(1, 0), 2);
        assert_eq!((t.text.as_str(), t.marks.clone()), ("xy\nz", vec![Mark::span(0, 2, Markup::Heading(1, Name::new("")))]));
    }

    #[test]
    fn line_breaks_split_spans_and_lines() {
        let mut t = rt("abc", vec![bold(0, 3)]);
        let (after, _) = t.break_line(At::new(1, 1));
        assert_eq!((t.text.as_str(), t.marks.clone(), after), ("a\nbc", vec![bold(0, 1), bold(2, 4)], At::new(2, 0)));
        let item = |s, e, n| Mark::span(s, e, Markup::Numbered { indent: 0, n });
        let mut t = rt("ab", vec![item(0, 2, 1)]);
        t.break_line(At::new(1, 0));
        assert_eq!((t.text.as_str(), t.marks.clone()), ("a\nb", vec![item(0, 1, 1), item(2, 3, 2)]));
        // An empty item stops being one.
        let mut t = rt("a\n", vec![item(0, 1, 1), item(2, 2, 2)]);
        let (after, _) = t.break_line(At::new(2, 0));
        assert_eq!((t.text.as_str(), t.marks.clone(), after), ("a\n", vec![item(0, 1, 1)], At::new(2, 0)));
        // A heading goes on in plain text.
        let mut t = rt("Title", vec![Mark::span(0, 5, Markup::Heading(1, Name::new("")))]);
        t.break_line(At::new(5, 0));
        assert_eq!((t.text.as_str(), t.marks.clone()), ("Title\n", vec![Mark::span(0, 5, Markup::Heading(1, Name::new("")))]));
        // Typing at the start of a list item's content stays in it.
        let mut t = rt("x\nb", vec![Mark::span(2, 3, Markup::Bullet { indent: 0 })]);
        t.insert(At::new(2, 0), "a");
        assert_eq!(t.marks[0], Mark::span(2, 4, Markup::Bullet { indent: 0 }));
    }

    #[test]
    fn removing_a_mark_moves_places_past_its_markers() {
        let mut t = rt("a b c", vec![bold(2, 3)]);
        let sh = t.remove_mark(0);
        assert_eq!(sh.map(At::new(2, 1)), At::new(2, 0));
        assert_eq!(sh.map(At::new(3, 1)), At::new(3, 0));
        assert!(t.marks.is_empty());
    }

    #[test]
    fn shifts_move_other_places() {
        let mut t = rt("ab", vec![]);
        let (_, sh) = t.insert(At::new(1, 0), "xy");
        assert_eq!(sh.map(At::new(2, 0)), At::new(4, 0));
        assert_eq!(sh.map(At::new(0, 0)), At::new(0, 0));
        let sh = t.delete(At::new(1, 0), 3);
        assert_eq!(sh.map(At::new(2, 0)), At::new(1, 0));
        assert_eq!(sh.map(At::new(4, 0)), At::new(2, 0));
    }

    #[test]
    fn lines_start_before_and_after_formatted_ones() {
        let code = Markup::Pre { lang: Name::new("rs"), tangle: Name::new(""), tags: Name::new("") };
        let mut t = rt("x\ny", vec![Mark::span(0, 1, code), bold(2, 3)]);
        let sh = t.line_after(1);
        assert_eq!((t.text.as_str(), t.marks.clone()), ("x\n\ny", vec![Mark::span(0, 1, code), bold(3, 4)]));
        // The end of the line stays; the next line moves down.
        assert_eq!(sh.map(At::new(1, 0)), At::new(1, 0));
        assert_eq!(sh.map(At::new(2, 0)), At::new(3, 0));
        t.line_before(0);
        assert_eq!((t.text.as_str(), t.marks[0]), ("\nx\n\ny", Mark::span(1, 2, code)));
    }

    #[test]
    fn split_and_join_at_lines() {
        let t = rt("a\nb", vec![bold(0, 1), Mark::span(2, 3, Markup::Heading(2, Name::new("")))]);
        let (a, b) = t.split_at_line(2);
        assert_eq!((a.text.as_str(), a.marks.clone()), ("a", vec![bold(0, 1)]));
        assert_eq!((b.text.as_str(), b.marks.clone()), ("b", vec![Mark::span(0, 1, Markup::Heading(2, Name::new("")))]));
        assert_eq!(a.join(&b), t);
    }
}
