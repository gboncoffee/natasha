//! Editing the text: a string with its formatting as ranges (see
//! `natasha_doc::text`). Typing, deleting and line breaks are those of a plain
//! text editor; formatting is started by its name after a backslash;
//! deleting a marker removes its formatting. Code (blocks of it and code in
//! the text) is verbatim: no formatting starts inside it. A verse is
//! scanned as it is typed (see `natasha_doc::verse`).

use natasha_doc::text::{At, RichText, Shift};
use natasha_doc::verse::{self, SEPARATOR, STRESS};
use natasha_doc::{Document, Markup, Name, format, tags};

use super::{Editor, Expansion, Pos, Selection, SourceView, next_boundary, prev_boundary};
use crate::action::PromptKind;

/// What a markup expansion does once its trigger is taken out of the text.
enum Make {
    Span(Markup),
    /// A link: its target is asked for, then inserted there.
    Link,
    /// An image: the path of its file is asked for, then inserted there.
    Image,
    /// A block of code: its language is asked for.
    Block,
    /// An anchor: its name is asked for.
    Anchor,
    /// A tag (of the image, the title, the block of code or the document):
    /// it is asked for.
    Tag,
    Line(Markup),
}

/// What a tag is given to (see `natasha_doc::tags`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Tagged {
    /// A title, by the start of its line.
    Title(usize),
    /// A block of code, by the starts of its lines.
    Block(Vec<usize>),
    /// An image, by its mark.
    Image(usize),
    Document,
}

/// The formatting `unwrap` removes (see `Editor::unwrapped`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unwrapped {
    /// A span, by its mark.
    Span(usize),
    /// The anchors at an offset.
    Anchors(usize),
    /// The formatting of a line, by its mark.
    Line(usize),
}

impl Tagged {
    /// What it is, as the status bar names it.
    fn name(&self) -> &'static str {
        match self {
            Tagged::Title(_) => "the title",
            Tagged::Block(_) => "the block of code",
            Tagged::Image(_) => "the image",
            Tagged::Document => "the document",
        }
    }

    /// The tags meaning something on it, and what.
    fn supported(&self) -> &'static [(&'static str, &'static str)] {
        match self {
            Tagged::Title(_) => tags::TITLE,
            Tagged::Block(_) => tags::BLOCK,
            Tagged::Image(_) => tags::IMAGE,
            Tagged::Document => tags::DOCUMENT,
        }
    }
}

impl Editor {
    /// Edits the text; the places of the cursors move along. `f` returns
    /// the shift its edit made.
    pub(super) fn edit_text(&mut self, f: impl FnOnce(&mut RichText) -> Shift) -> Shift {
        let shift = f(&mut self.doc.text);
        let sh = shift.clone();
        self.map(|q| match q {
            Pos::Text(at) => Pos::Text(sh.map(at)),
            Pos::Before(offset) => Pos::Before(sh.map(At::new(offset, 0)).offset),
            Pos::After(offset) => Pos::After(sh.map(At::new(offset, 0)).offset),
            q => q,
        });
        // The holes of templates move along (text typed at the end of one
        // goes in it: it is filled).
        for h in &mut self.holes {
            h.range = sh.map(At::new(h.range.start, 0)).offset..sh.map(At::new(h.range.end, 0)).offset;
        }
        shift
    }

    /// Inserts text at a place; returns the place after it.
    fn text_insert(&mut self, at: At, s: &str) -> At {
        let mut after = at;
        self.edit_text(|t| {
            let (p, sh) = t.insert(at, s);
            after = p;
            sh
        });
        after
    }

    /// Deletes bytes `from..to` of the text. A span whose whole text it
    /// deletes from inside it (a link's, an image's) stays, empty, with the
    /// cursors that were in it inside it, so that its text can be typed
    /// again; it goes once no cursor is in it (see `prune_empty_spans`).
    pub(super) fn text_delete(&mut self, from: At, to: usize) {
        let t = &self.doc.text;
        let a = from.offset;
        let seq = t.boundaries(a);
        let open = |i: usize| seq.iter().position(|k| k.mark == i && k.open);
        // The innermost span the deletion empties that it starts inside of
        // (an empty span holds no other one).
        let emptied = t.spans_at(from).into_iter().filter(|&i| a < to && t.marks[i].start == a && t.marks[i].end == to).max_by_key(|&i| open(i));
        let kept = emptied.map(|i| {
            // The markers before its own that stay (of the spans not emptied).
            let gone = |k: usize| t.marks[k].start >= a && t.marks[k].end <= to;
            let before = seq[..open(i).unwrap_or(0)].iter().filter(|k| !gone(k.mark)).count();
            let inside: Vec<(usize, bool)> = self
                .selections
                .iter()
                .enumerate()
                .flat_map(|(n, s)| [(n, true, s.head), (n, false, s.anchor)])
                .filter(|&(_, _, p)| matches!(p, Pos::Text(x) if t.spans_at(x).contains(&i)))
                .map(|(n, head, _)| (n, head))
                .collect();
            (t.marks[i].kind, before, inside)
        });
        self.edit_text(|t| t.delete(from, to));
        let Some((kind, before, inside)) = kept else { return };
        // Its place: after the `before` markers of non-empty spans there.
        let t = &self.doc.text;
        let seq = t.boundaries(a);
        let mut depth = 0;
        let mut n = 0;
        while n < before && depth < seq.len() {
            let m = t.marks[seq[depth].mark];
            n += usize::from(m.start < m.end);
            depth += 1;
        }
        let mut place = At::new(a, depth as u8);
        self.edit_text(|t| {
            let (p, _) = t.add_span(place, kind);
            place = p;
            Shift::None
        });
        for (n, head) in inside {
            let s = &mut self.selections[n];
            *(if head { &mut s.head } else { &mut s.anchor }) = Pos::Text(place);
        }
    }

    /// Removes the empty spans no cursor is in (made by `\bold`, or emptied
    /// by deleting their text): they stay only while their text is typed.
    pub(super) fn prune_empty_spans(&mut self) {
        loop {
            let t = &self.doc.text;
            let places: Vec<At> = self
                .selections
                .iter()
                .flat_map(|s| [s.head, s.anchor])
                .filter_map(|p| match p {
                    Pos::Text(a) => Some(a),
                    _ => None,
                })
                .collect();
            let unused = (0..t.marks.len()).find(|&i| {
                let m = t.marks[i];
                !m.is_line() && m.start == m.end && !places.iter().any(|&p| p.offset == m.start && t.spans_at(p).contains(&i))
            });
            let Some(i) = unused else { return };
            self.edit_text(|t| t.remove_mark(i));
        }
    }

    /// Deleting next to the cursor, when it is a marker (Backspace right
    /// after one, Delete right before one; at the start of a formatted
    /// line, its marker) or a character: true when done.
    fn text_delete_at(&mut self, at: At, backward: bool) -> bool {
        let t = &self.doc.text;
        let seq = t.boundaries(at.offset);
        if backward && at.depth > 0 {
            let mark = seq[at.depth as usize - 1].mark;
            self.edit_text(|t| t.remove_mark(mark));
            return true;
        }
        if !backward && (at.depth as usize) < seq.len() {
            let mark = seq[at.depth as usize].mark;
            self.edit_text(|t| t.remove_mark(mark));
            return true;
        }
        if backward
            && let Some(li) = t.line_mark(at.offset)
            && t.marks[li].start == at.offset
        {
            // Inside a block of code or a verse, lines join as in plain
            // text, and so do the paragraphs of a quote (with its verses).
            // At the start of one, the line loses its formatting: a verse
            // in a quote, only the verse's.
            let kind = t.marks[li].kind;
            let before = if at.offset > 0 { t.line_kind(at.offset - 1) } else { None };
            let joins = match kind {
                Markup::Quote => before.is_some_and(Markup::in_quote),
                k => k.is_block() && before == Some(k),
            };
            // A file of text is its block of code: its lines stay code.
            if !joins && !self.is_text_file() {
                self.edit_text(|t| t.unwrap_line(li));
                return true;
            }
        }
        if backward {
            let Some(prev) = prev_boundary(&t.text, at.offset) else { return false };
            let depth = t.max_depth(prev) + at.depth;
            self.text_delete(At::new(prev, depth), at.offset);
            // The place where the character was: past the markers before it.
            let max = self.doc.text.max_depth(prev);
            self.map(|q| match q {
                Pos::Text(a) if a.offset == prev && a.depth > max => Pos::Text(At::new(prev, max)),
                q => q,
            });
        } else {
            // In a verse, a stress is not a character to delete: the one
            // after it is.
            if t.text[at.offset..].starts_with(STRESS) && t.line_kind(at.offset).is_some_and(Markup::is_verse) {
                let from = at.offset + STRESS.len_utf8();
                let Some(next) = next_boundary(&t.text, from) else { return false };
                self.text_delete(At::new(from, 0), next);
                return true;
            }
            let Some(next) = next_boundary(&t.text, at.offset) else { return false };
            self.text_delete(at, next);
        }
        true
    }

    /// Inserts text at a position, moving the positions after it.
    pub(super) fn insert_at(&mut self, p: Pos, t: &str) {
        match p {
            Pos::Source(off) => {
                let Some(src) = self.source.as_mut() else { return };
                let off = off.min(src.buffer.len());
                src.buffer.insert_str(off, t);
                self.source_dirty = true;
                let n = t.len();
                self.map(|q| match q {
                    Pos::Source(o) if o >= off => Pos::Source(o + n),
                    q => q,
                });
            }
            Pos::Text(at) => {
                let after = self.text_insert(at, t);
                let here = Pos::Text(at);
                self.map(|q| if q == here { Pos::Text(after) } else { q });
            }
            Pos::Before(offset) => {
                // A plain line before the formatted one; a line break only
                // makes it, the cursor staying before the formatted line.
                self.edit_text(|rt| rt.line_before(offset));
                if t == "\n" {
                    return;
                }
                let start = Pos::Text(At::new(offset, 0));
                let moved = Pos::Before(offset + 1);
                self.map(|q| if q == moved { start } else { q });
                self.insert_at(start, t);
            }
            Pos::After(offset) => {
                // A plain line after the block (of code, a verse), the cursor on it.
                self.edit_text(|rt| rt.line_after(offset));
                let start = Pos::Text(At::new(offset + 1, 0));
                self.map(|q| if q == p { start } else { q });
                if t != "\n" {
                    self.insert_at(start, t);
                }
            }
        }
    }

    /// The offset of a position of the text (a place before a line is its start).
    pub(super) fn text_at(p: Pos) -> Option<At> {
        match p {
            Pos::Text(a) => Some(a),
            Pos::Before(o) | Pos::After(o) => Some(At::new(o, 0)),
            Pos::Source(_) => None,
        }
    }

    /// Deletes the selected text of a selection.
    fn delete_selection(&mut self, s: Selection) {
        let (lo, hi) = self.ordered(s);
        match (lo, hi) {
            (Pos::Source(x), Pos::Source(y)) => {
                let Some(src) = self.source.as_mut() else { return };
                let (x, y) = (x.min(y).min(src.buffer.len()), x.max(y).min(src.buffer.len()));
                if x == y {
                    return;
                }
                src.buffer.replace_range(x..y, "");
                self.source_dirty = true;
                self.map(|q| match q {
                    Pos::Source(o) if o >= y => Pos::Source(o - (y - x)),
                    Pos::Source(o) if o > x => Pos::Source(x),
                    q => q,
                });
            }
            _ => {
                let (Some(x), Some(y)) = (Editor::text_at(lo), Editor::text_at(hi)) else { return };
                let (x, y) = if y < x { (y, x) } else { (x, y) };
                if x.offset < y.offset {
                    self.text_delete(x, y.offset);
                }
            }
        }
    }

    pub(super) fn insert(&mut self, t: &str) {
        self.suggestion = 0;
        for i in 0..self.selections.len() {
            self.insert_one(i, t);
        }
        self.refresh();
        self.normalize();
    }

    /// Inserts text at a selection, replacing what it selects.
    pub(super) fn insert_one(&mut self, i: usize, t: &str) {
        self.collapse(i);
        self.insert_at(self.selections[i].head, t);
    }

    /// Deletes what a selection selects: it is a caret where it started.
    pub(super) fn collapse(&mut self, i: usize) {
        let s = self.selections[i];
        if !s.is_empty() {
            self.delete_selection(s);
            let (lo, _) = self.ordered(self.selections[i]);
            self.selections[i] = Selection::caret(lo);
        }
    }

    /// Whether typing at a place scans a verse: it is in the text of one,
    /// not in code.
    fn scans(&self, at: At) -> bool {
        let t = &self.doc.text;
        t.line_kind(at.offset).is_some_and(Markup::is_verse) && !t.in_code(at)
    }

    /// Typed text. In the text of a verse, `.` separates two syllables and
    /// `'` stresses the syllable (or unstresses it); after a backslash,
    /// either is typed as it is, the backslash taken out (`\.`, `\'`). In
    /// a scanned verse of a document scanned by hand (tagged
    /// `manual_scansion`), a space breaks the syllable too, when it has more
    /// than spaces (see `natasha_doc::verse::breaks_at`); elsewhere, verses
    /// are scanned as they are typed (see `Editor::run`). A line break in a block
    /// of code keeps the indentation of its line (see `newline`).
    /// Elsewhere, text is inserted.
    pub(super) fn type_text(&mut self, s: &str) {
        if s == "\n" {
            return self.newline();
        }
        if !matches!(s, "." | "'" | " ") {
            return self.insert(s);
        }
        self.suggestion = 0;
        // The syllables stressed or unstressed, once each.
        let mut toggled = vec![];
        for i in 0..self.selections.len() {
            if s == " " {
                self.collapse(i);
                let head = self.selections[i].head;
                let text = match head {
                    Pos::Text(at) if self.scans(at) && self.doc.manual_scansion() && verse::breaks_at(&self.doc.text, at.offset) => {
                        format!("{SEPARATOR} ")
                    }
                    _ => " ".into(),
                };
                self.insert_at(head, &text);
                continue;
            }
            let sel = self.selections[i];
            let at = match sel.head {
                Pos::Text(at) if self.scans(at) => at,
                _ => {
                    self.insert_one(i, s);
                    continue;
                }
            };
            if sel.is_empty() && self.doc.text.text[..at.offset].ends_with('\\') {
                self.text_delete(At::new(at.offset - 1, 0), at.offset);
                self.insert_one(i, s);
            } else if s == "." {
                self.insert_one(i, &SEPARATOR.to_string());
            } else {
                let (start, _) = verse::syllable_at(&self.doc.text, at.offset);
                if !toggled.contains(&start) {
                    toggled.push(start);
                    self.edit_text(|t| verse::toggle_stress(t, at.offset));
                }
            }
        }
        self.refresh();
        self.normalize();
    }

    /// A line break typed (`Enter`) at every cursor: in a block of code, the
    /// new line starts with the indentation of the line broken (see
    /// `Editor::indentation_at`).
    fn newline(&mut self) {
        self.suggestion = 0;
        for i in 0..self.selections.len() {
            self.collapse(i);
            let head = self.selections[i].head;
            let text = match head {
                Pos::Text(at) => format!("\n{}", self.indentation_at(at)),
                _ => "\n".into(),
            };
            self.insert_at(head, &text);
        }
        self.refresh();
        self.normalize();
    }

    /// Joins the syllable of every cursor in a verse with the one before it
    /// on its line, removing the separator between them (see
    /// `settle_verses` for their stresses).
    pub(super) fn join_syllables(&mut self) -> bool {
        let t = &self.doc.text;
        let mut separators: Vec<usize> = self
            .selections
            .iter()
            .filter_map(|s| match s.head {
                Pos::Text(at) => verse::separator_before(t, at.offset),
                _ => None,
            })
            .collect();
        separators.sort_unstable();
        separators.dedup();
        if separators.is_empty() {
            self.status = "no syllable before it to join, on its line of a verse".into();
            return false;
        }
        // From the end, so that the others stay where they are.
        for &k in separators.iter().rev() {
            self.text_delete(At::new(k, 0), k + SEPARATOR.len_utf8());
        }
        self.refresh();
        self.normalize();
        true
    }

    /// Scans the verse of every cursor anew, automatically, in place of the
    /// scansion its lines had (see `natasha_doc::verse::scan_lines`).
    pub(super) fn scan_verses(&mut self) -> bool {
        let t = &self.doc.text;
        let mut verses: Vec<(usize, usize)> =
            self.selections.iter().filter_map(|s| Editor::text_at(s.head)).filter_map(|a| verse::verse_at(t, a.offset)).collect();
        verses.sort_unstable();
        verses.dedup();
        if verses.is_empty() {
            self.status = "not in a verse".into();
            return false;
        }
        // From the end, so that the others stay where they are.
        for &(from, to) in verses.iter().rev() {
            self.edit_text(|t| verse::scan_lines(t, from, to));
        }
        self.status = if verses.len() == 1 { "the verse is scanned anew".into() } else { format!("{} verses are scanned anew", verses.len()) };
        self.refresh();
        self.normalize();
        true
    }

    /// Tags the document `manual_scansion` (its verses scanned by hand
    /// only), or untags it (scanned as they are typed).
    pub(super) fn toggle_auto_scansion(&mut self) -> bool {
        let (list, manual) = tags::toggle(self.doc.meta(tags::META).unwrap_or_default(), tags::MANUAL_SCANSION);
        if list.is_empty() {
            self.doc.remove_meta(tags::META);
        } else {
            self.doc.set_meta(tags::META, &list);
        }
        self.status = if manual {
            format!("verses are scanned by hand only (the document is tagged {})", tags::MANUAL_SCANSION)
        } else {
            "verses are scanned as they are typed".into()
        };
        true
    }

    /// After an edit: stresses typed or joined into a syllable go to its
    /// start (see `natasha_doc::verse::settle`), and no cursor is left between a
    /// stress and its syllable (it goes before the stress).
    pub(super) fn settle_verses(&mut self) {
        let settled = !matches!(self.edit_text(verse::settle), Shift::None);
        let t = &self.doc.text;
        let fix = |p: Pos| match p {
            Pos::Text(a) if a.depth == 0 && t.text[..a.offset].ends_with(STRESS) && t.line_kind(a.offset).is_some_and(Markup::is_verse) => {
                let o = a.offset - STRESS.len_utf8();
                Pos::Text(At::new(o, t.max_depth(o)))
            }
            p => p,
        };
        let fixed: Vec<Selection> = self.selections.iter().map(|s| Selection { anchor: fix(s.anchor), head: fix(s.head) }).collect();
        if settled || fixed != self.selections {
            self.selections = fixed;
            self.refresh();
            self.normalize();
        }
    }

    pub(super) fn delete(&mut self, backward: bool) {
        self.suggestion = 0;
        // Before a formatted line, deleting forward is as at its start, and
        // after a block of code or a verse, deleting backward is as at its
        // end. The other way, the cursor is outside of the line next to it,
        // whose text is not its to delete: nothing is.
        self.map(|q| match q {
            Pos::Before(offset) if !backward => Pos::Text(At::new(offset, 0)),
            Pos::After(offset) if backward => Pos::Text(At::new(offset, 0)),
            q => q,
        });
        for i in 0..self.selections.len() {
            let s = self.selections[i];
            if !s.is_empty() {
                self.delete_selection(s);
                let (lo, _) = self.ordered(self.selections[i]);
                self.selections[i] = Selection::caret(lo);
                continue;
            }
            match s.head {
                Pos::Source(off) => {
                    let Some(src) = self.source.as_ref() else { continue };
                    let off = off.min(src.buffer.len());
                    let other = if backward { prev_boundary(&src.buffer, off) } else { next_boundary(&src.buffer, off) };
                    if let Some(o) = other {
                        self.delete_selection(Selection { anchor: Pos::Source(off), head: Pos::Source(o) });
                    }
                }
                // In an indentation of spaces in code, back to the level before.
                Pos::Text(at) if backward && self.delete_level(at) => {}
                Pos::Text(at) => {
                    self.text_delete_at(at, backward);
                }
                Pos::Before(_) | Pos::After(_) => {}
            }
        }
        self.refresh();
        self.normalize();
    }

    // ------------------------------------------------------------ markup

    /// What a markup expansion would do at the caret, and how many bytes of
    /// the text before the caret its trigger takes: `\name` typed there, a
    /// prefix of the expansion's name (`\bo` for `bold`). Spans and anchors
    /// apply anywhere in the text; the kinds of a line, blocks of code,
    /// verses and quotes only alone at the start of a line (after its
    /// indentation), and a verse in a quote alone at the start of a
    /// paragraph of the quote.
    fn markup_at(&self, e: &Expansion) -> Option<(Make, usize)> {
        let sel = self.selections.get(self.primary)?;
        let Pos::Text(at) = sel.head else { return None };
        let word = self.typed_word()?;
        if !e.name.starts_with(&*word) {
            return None;
        }
        let t = &self.doc.text;
        let remove = word.len() + 1;
        let start = at.offset - remove;
        // What is before the trigger on its line, when it may start the line
        // (on a formatted line, its content does not start a line).
        let prefix = t.line_mark(start).is_none().then(|| &t.text[t.line_start(start)..start]);
        let alone = prefix.filter(|p| p.chars().all(|c| c == ' '));
        // Alone at the start of a paragraph of a quote.
        let quoted = t.line_kind(start) == Some(Markup::Quote) && t.line_start(start) == start;
        let indent = |p: &str| (p.len() / 2).min(u8::MAX as usize) as u8;
        // An image's text is plain: nothing starts inside it.
        let in_image = t.spans_at(At::new(start, 0)).iter().any(|&i| matches!(t.marks[i].kind, Markup::Image(..)));
        let span = |m: Markup| {
            // Not inside a span of the same kind (nor a link in a link).
            let same = |k: Markup| std::mem::discriminant(&k) == std::mem::discriminant(&m);
            (!in_image && !t.spans_at(At::new(start, 0)).iter().any(|&i| same(t.marks[i].kind))).then_some((Make::Span(m), remove))
        };
        match e.kind {
            "bold" => span(Markup::Bold),
            "italic" => span(Markup::Italic),
            "code" => span(Markup::Code),
            "link" => span(Markup::Link(Name::new("?"))).map(|_| (Make::Link, remove)),
            "image" => span(Markup::Image(Name::new("?"), Name::new(""))).map(|_| (Make::Image, remove)),
            "anchor" => (!in_image).then_some((Make::Anchor, remove)),
            // In an image, it tags the image.
            "tag" => Some((Make::Tag, remove)),
            "block" => (alone? == "").then_some((Make::Block, remove)),
            "verse" if quoted => Some((Make::Line(Markup::Verse { quote: true }), remove)),
            "verse" => (alone? == "").then_some((Make::Line(Markup::Verse { quote: false }), remove)),
            "quote" => (alone? == "").then_some((Make::Line(Markup::Quote), remove)),
            "bullet" => Some((Make::Line(Markup::Bullet { indent: indent(alone?) }), remove + alone?.len())),
            "numbered" => Some((Make::Line(Markup::Numbered { indent: indent(alone?), n: 1 }), remove + alone?.len())),
            "check" => Some((Make::Line(Markup::Check { indent: indent(alone?), done: false }), remove + alone?.len())),
            kind => {
                let level = match kind.strip_prefix("heading")? {
                    "" => 1,
                    l => l.parse().ok().filter(|l| (1..=6).contains(l))?,
                };
                (alone? == "").then_some((Make::Line(Markup::Heading(level, Name::new(""))), remove))
            }
        }
    }

    /// Whether a markup expansion applies at the caret.
    pub(super) fn applies(&self, e: &Expansion) -> bool {
        self.markup_at(e).is_some()
    }

    /// Accepts the selected suggestion: takes its trigger out of the text
    /// and formats the text there (a span, the line, a block of code, an
    /// anchor or a link, asking for what they need).
    pub(super) fn expand(&mut self) -> bool {
        if self.code_template().is_some() {
            return self.expand_code();
        }
        let suggestions = self.suggestions();
        let Some(e) = suggestions.get(self.suggestion.min(suggestions.len().saturating_sub(1))).copied() else { return false };
        self.suggestion = 0;
        let Some((make, remove)) = self.markup_at(&e) else { return false };
        let Some(Pos::Text(at)) = self.cursor() else { return false };
        let start = At::new(at.offset - remove, 0);
        self.text_delete(start, at.offset);
        let ask = |e: &mut Editor, kind| {
            e.set_caret(Pos::Text(start));
            e.ask(kind);
        };
        match make {
            Make::Span(m) => {
                let mut inside = start;
                self.edit_text(|t| {
                    let (p, sh) = t.add_span(start, m);
                    inside = p;
                    sh
                });
                self.set_caret(Pos::Text(inside));
            }
            Make::Link => ask(self, PromptKind::LinkTo),
            Make::Image => ask(self, PromptKind::Image),
            Make::Block => ask(self, PromptKind::Language),
            Make::Anchor => ask(self, PromptKind::Anchor),
            Make::Tag => ask(self, PromptKind::Tag),
            Make::Line(m) => {
                self.edit_text(|t| {
                    t.set_line(start.offset, m);
                    Shift::None
                });
                self.set_caret(Pos::Text(start));
            }
        }
        self.refresh();
        self.normalize();
        true
    }

    /// The offset of the main cursor in the text.
    pub(super) fn cursor_offset(&self) -> Option<usize> {
        self.cursor().and_then(Editor::text_at).map(|a| a.offset)
    }

    /// Makes the main selection's text a link to `target`; without a
    /// selection, inserts the target as a link to itself.
    pub(super) fn make_link(&mut self, target: &str) -> bool {
        self.make_span_to(target, Markup::Link, "a link is text of one line, in no other link and not in code")
    }

    /// Makes the main selection's text an image of the file at `path` (what
    /// describes it); without a selection, inserts the path as the text of
    /// an image of it.
    pub(super) fn make_image(&mut self, path: &str) -> bool {
        self.make_span_to(path, |src| Markup::Image(src, Name::new("")), "an image is text of one line, with no formatting inside, in no other image and not in code")
    }

    /// Where a span of `kind` (bold, italic, code, a link, an image) would
    /// format the main selection, when it can: bytes `start..end` of one
    /// line, not in code nor in a span of the same kind, nesting with the
    /// spans around it. Code holds no other span: the bold and italic in it
    /// go, and it holds no link, no image and no anchor.
    pub(super) fn span_range(&self, kind: Markup) -> Option<(usize, usize)> {
        let sel = self.selections.get(self.primary)?;
        let (a, b) = (Editor::text_at(sel.anchor)?, Editor::text_at(sel.head)?);
        let (start, end) = (a.offset.min(b.offset), a.offset.max(b.offset));
        let t = &self.doc.text;
        let same = |k: Markup| std::mem::discriminant(&k) == std::mem::discriminant(&kind);
        let mut over = t.marks.iter().filter(|m| !m.is_line() && m.start < end && start < m.end);
        if start == end || t.line_kind(start).is_some_and(Markup::is_code) || over.any(|m| m.kind.is_code() || same(m.kind)) {
            return None;
        }
        let mut trial = t.clone();
        if kind.is_code() {
            let inside = |i: usize| !t.marks[i].is_line() && start <= t.marks[i].start && t.marks[i].end <= end;
            let held = (0..t.marks.len()).filter(|&i| inside(i)).any(|i| matches!(t.marks[i].kind, Markup::Link(_) | Markup::Image(..)));
            if held || t.anchors.iter().any(|a| start < a.offset && a.offset <= end) {
                return None;
            }
            for i in (0..t.marks.len()).rev().filter(|&i| inside(i)) {
                trial.remove_mark(i);
            }
        }
        trial.wrap(start, end, kind).then_some((start, end))
    }

    /// Makes the main selection's text a span of `kind`: bold, italic or
    /// code (see `span_range`).
    pub(super) fn make_span(&mut self, kind: Markup) -> bool {
        let name = match kind {
            Markup::Bold => "bold",
            Markup::Italic => "italic",
            _ => "code",
        };
        if self.selections.get(self.primary).is_none_or(Selection::is_empty) {
            self.status = format!("select the text to make {name}");
            return false;
        }
        let Some((start, end)) = self.span_range(kind) else {
            self.status = format!("only text of one line, not in code nor {name} already, is made {name}");
            return false;
        };
        if kind.is_code() {
            let t = &self.doc.text;
            let inside: Vec<usize> = (0..t.marks.len()).rev().filter(|&i| !t.marks[i].is_line() && start <= t.marks[i].start && t.marks[i].end <= end).collect();
            for i in inside {
                self.edit_text(|t| t.remove_mark(i));
            }
        }
        self.edit_text(|t| {
            t.wrap(start, end, kind);
            Shift::None
        });
        self.refresh();
        self.normalize();
        true
    }

    /// Makes the main selection's text a span of `kind` to `target` (a link,
    /// an image); without a selection, inserts the target as the text of
    /// one. `refused`: why it could not be made.
    fn make_span_to(&mut self, target: &str, kind: fn(Name) -> Markup, refused: &str) -> bool {
        let target = target.trim();
        let Some(sel) = self.selections.get(self.primary).copied() else { return false };
        let (Some(a), Some(b)) = (Editor::text_at(sel.anchor), Editor::text_at(sel.head)) else { return false };
        if target.is_empty() {
            return false;
        }
        let (mut start, mut end) = (a.offset.min(b.offset), a.offset.max(b.offset));
        if start == end {
            let after = self.text_insert(b, target);
            (start, end) = (b.offset, after.offset);
        }
        let mut done = false;
        self.edit_text(|t| {
            done = !t.in_code(At::new(start, 0)) && t.wrap(start, end, kind(Name::new(target)));
            Shift::None
        });
        if !done {
            self.status = refused.into();
        }
        self.refresh();
        self.normalize();
        done
    }

    /// Makes the line of the main cursor a block of code in a language.
    pub(super) fn make_block(&mut self, lang: &str) -> bool {
        let Some(offset) = self.cursor_offset() else { return false };
        let t = &self.doc.text;
        // Code already keeps the file it is tangled to.
        let tangle = match t.line_kind(offset) {
            Some(Markup::Pre { tangle, .. }) => tangle,
            Some(_) => {
                self.status = "a block of code is a line of its own".into();
                return false;
            }
            None => Name::new(""),
        };
        // Spans of the line go: code is verbatim.
        let (s, e) = (t.line_start(offset), t.line_end(offset));
        let spans: Vec<usize> = (0..t.marks.len()).rev().filter(|&i| !t.marks[i].is_line() && t.marks[i].start >= s && t.marks[i].end <= e).collect();
        for i in spans {
            self.edit_text(|t| t.remove_mark(i));
        }
        let lang = Name::new(lang.trim());
        self.edit_text(|t| {
            t.set_line(offset, Markup::Pre { lang, tangle, tags: Name::new("") });
            Shift::None
        });
        self.refresh();
        self.normalize();
        true
    }

    /// The starts of the lines of the block holding the line at `offset`:
    /// those around it of the same markup (in order).
    pub(super) fn block_lines(&self, offset: usize) -> Vec<usize> {
        let t = &self.doc.text;
        let kind = t.line_kind(offset);
        let mut first = t.line_start(offset);
        while first > 0 && t.line_kind(first - 1) == kind {
            first = t.line_start(first - 1);
        }
        let mut starts = vec![first];
        loop {
            let end = t.line_end(*starts.last().unwrap());
            if end >= t.text.len() || t.line_kind(end + 1) != kind {
                break;
            }
            starts.push(end + 1);
        }
        starts
    }

    /// What a tag is given to at the main cursor: the image it is in (or
    /// right before or after), the title or the block of code it is in, or
    /// else the document.
    pub(super) fn tagged(&self) -> Tagged {
        let Some(offset) = self.cursor_offset() else { return Tagged::Document };
        let t = &self.doc.text;
        if let Some(i) = t.marks.iter().position(|m| matches!(m.kind, Markup::Image(..)) && m.start < m.end && m.start <= offset && offset <= m.end) {
            return Tagged::Image(i);
        }
        match t.line_kind(offset) {
            Some(Markup::Heading(..)) => Tagged::Title(t.line_start(offset)),
            Some(Markup::Pre { .. }) => Tagged::Block(self.block_lines(offset)),
            _ => Tagged::Document,
        }
    }

    /// The tags of what a tag is given to at the main cursor.
    fn tags_of(&self, what: &Tagged) -> String {
        match what {
            Tagged::Title(s) => self.doc.text.line_kind(*s).and_then(Markup::tags).map(|n| n.get().to_string()).unwrap_or_default(),
            Tagged::Block(lines) => self.doc.text.line_kind(lines[0]).and_then(Markup::tags).map(|n| n.get().to_string()).unwrap_or_default(),
            Tagged::Image(i) => self.doc.text.marks[*i].kind.tags().map(|n| n.get().to_string()).unwrap_or_default(),
            Tagged::Document => self.doc.meta(tags::META).unwrap_or_default().to_string(),
        }
    }

    /// The tags offered where the main cursor is: those meaning something
    /// there (`task` only in a block of shell), then those it has besides (answered, they are taken away);
    /// with what each does, or that it has it.
    pub(super) fn tag_candidates(&self) -> Vec<(String, String)> {
        // A read-only document can only be untagged so.
        if self.doc.read_only() {
            return vec![(tags::READ_ONLY.into(), "it can be edited again (tagged: untag)".into())];
        }
        let what = self.tagged();
        let has = self.tags_of(&what);
        let mut out: Vec<(String, String)> = what
            .supported()
            .iter()
            // Only a block of shell is a task.
            .filter(|(tag, _)| *tag != tags::TASK || self.in_shell_block())
            .map(|(tag, does)| {
                let note = if tags::has(&has, tag) { format!("{does} (tagged: untag)") } else { does.to_string() };
                (tag.to_string(), note)
            })
            .collect();
        for tag in tags::list(&has) {
            if !out.iter().any(|(t, _)| t == tag) {
                out.push((tag.to_string(), "(tagged: untag)".into()));
            }
        }
        out
    }

    /// Gives the tag `tag` to the image, the title or the block of code of
    /// the main cursor, or else to the document; takes it away when it has
    /// it.
    pub(super) fn tag(&mut self, tag: &str) -> bool {
        let tag = tag.trim();
        if tag.is_empty() {
            self.status = "no tag".into();
            return false;
        }
        if tag.contains(char::is_whitespace) {
            self.status = "a tag is one word".into();
            return false;
        }
        // `read_only` and `manual_scansion` are a document's, wherever the
        // cursor is.
        let what = if tag == tags::READ_ONLY || tag == tags::MANUAL_SCANSION { Tagged::Document } else { self.tagged() };
        let (tags, has) = tags::toggle(&self.tags_of(&what), tag);
        match &what {
            Tagged::Title(s) => {
                let s = *s;
                let Some(m) = self.doc.text.line_kind(s) else { return false };
                self.edit_text(|t| {
                    t.set_line(s, m.with_tags(Name::new(&tags)));
                    Shift::None
                });
            }
            Tagged::Block(lines) => {
                let Some(m) = self.doc.text.line_kind(lines[0]) else { return false };
                let kind = m.with_tags(Name::new(&tags));
                self.edit_text(|t| {
                    for &s in lines {
                        t.set_line(s, kind);
                    }
                    Shift::None
                });
            }
            Tagged::Image(i) => {
                let i = *i;
                self.edit_text(|t| {
                    t.marks[i].kind = t.marks[i].kind.with_tags(Name::new(&tags));
                    Shift::None
                });
            }
            Tagged::Document => {
                if tags.is_empty() {
                    self.doc.remove_meta(tags::META);
                } else {
                    self.doc.set_meta(tags::META, &tags);
                }
            }
        }
        self.status = if has { format!("{} is tagged {tag}", what.name()) } else { format!("{} is no longer tagged {tag}", what.name()) };
        self.refresh();
        self.normalize();
        true
    }

    /// Sets the file the block of code of the main cursor is tangled to
    /// (`no`: none; empty: the document's default), on all its lines.
    pub(super) fn set_tangle(&mut self, target: &str) -> bool {
        let Some(offset) = self.cursor_offset() else { return false };
        let t = &self.doc.text;
        let Some(Markup::Pre { lang, tags, .. }) = t.line_kind(offset) else {
            self.status = "not in a block of code".into();
            return false;
        };
        let starts = self.block_lines(offset);
        let target = target.trim();
        let kind = Markup::Pre { lang, tangle: Name::new(target), tags };
        self.edit_text(|t| {
            for s in starts {
                t.set_line(s, kind);
            }
            Shift::None
        });
        let (_, file) = natasha_doc::tangle::effective(&self.doc.meta, &lang.get(), target);
        self.status = match file {
            Some(f) => format!("the block is tangled to {f}"),
            None => "the block is not tangled".into(),
        };
        true
    }

    /// Adds an anchor of a name at the main cursor.
    pub(super) fn add_anchor(&mut self, name: &str) -> bool {
        let name = name.trim();
        let Some(at) = self.cursor().and_then(Editor::text_at) else { return false };
        if name.is_empty() || name.contains(char::is_whitespace) {
            self.status = "an anchor's name is one word".into();
            return false;
        }
        if self.doc.text.in_code(at) {
            self.status = "code has no anchors".into();
            return false;
        }
        self.doc.text.add_anchor(at.offset, Name::new(name));
        self.status = format!("anchor #{name}");
        true
    }

    /// The innermost formatting around the main cursor, which `unwrap`
    /// removes: a span, else the anchors there, else the line's.
    pub(super) fn unwrapped(&self) -> Option<Unwrapped> {
        let p = self.cursor()?;
        let at = Editor::text_at(p)?;
        let t = &self.doc.text;
        if matches!(p, Pos::Text(_)) {
            if let Some(i) = t.spans_at(at).into_iter().max_by_key(|&i| t.marks[i].start) {
                return Some(Unwrapped::Span(i));
            }
            if t.anchors.iter().any(|a| a.offset == at.offset) {
                return Some(Unwrapped::Anchors(at.offset));
            }
        }
        t.line_mark(at.offset).map(Unwrapped::Line)
    }

    /// Removes the innermost formatting around the cursor: a span, else an
    /// anchor there, else the line's (a verse in a quote stays in it).
    pub(super) fn unwrap(&mut self) -> bool {
        match self.unwrapped() {
            Some(Unwrapped::Span(i)) => {
                self.edit_text(|t| t.remove_mark(i));
            }
            Some(Unwrapped::Anchors(o)) => {
                self.doc.text.remove_anchors_at(o);
            }
            Some(Unwrapped::Line(i)) => {
                self.edit_text(|t| t.unwrap_line(i));
            }
            None => return false,
        }
        true
    }

    /// Checks or unchecks the checklist item at an offset (the main
    /// cursor's, when `None`).
    pub(super) fn toggle_check(&mut self, at: Option<usize>) -> bool {
        let Some(offset) = at.or(self.cursor_offset()) else { return false };
        let t = &self.doc.text;
        let Some(i) = t.line_mark(offset.min(t.text.len())) else { return false };
        let Markup::Check { indent, done } = t.marks[i].kind else { return false };
        let start = t.marks[i].start;
        self.edit_text(|t| {
            t.set_line(start, Markup::Check { indent, done: !done });
            Shift::None
        });
        true
    }

    // ------------------------------------------------------------ source

    /// Opens the whole document as its markup (its metadata line first),
    /// the cursor at the same place.
    pub(super) fn open_source(&mut self) {
        let meta = format::print_metadata(&self.doc.meta);
        let buffer = self.doc.source();
        let offset = self.cursor_offset().map_or(meta.len(), |o| {
            let mut n = (meta.len() + printed_len(&self.doc.text, o)).min(buffer.len());
            while !buffer.is_char_boundary(n) {
                n -= 1;
            }
            n
        });
        self.source = Some(SourceView { buffer, error: None });
        self.set_caret(Pos::Source(offset));
        self.holes.clear();
    }

    /// Applies the source buffer to the document when it reads as one.
    pub(super) fn reparse(&mut self) {
        let Some(src) = self.source.as_mut() else { return };
        match Document::parse(&src.buffer) {
            Ok(d) => {
                self.doc = d;
                src.error = None;
            }
            Err(e) => src.error = Some(e.to_string()),
        }
    }

    /// Takes the source view down (a buffer that does not read leaves the
    /// last valid version).
    pub(super) fn finish_source(&mut self) {
        if std::mem::take(&mut self.source_dirty) {
            self.reparse();
        }
        if let Some(src) = self.source.take()
            && src.error.is_some()
        {
            self.status = "the markup did not read; the last valid version was kept".into();
        }
    }

    /// Closes the source, the cursor at the same place of the text.
    pub(super) fn close_source(&mut self) {
        let cursor = match (self.cursor(), self.source.as_ref()) {
            // In the text, after the metadata line (in it: at the start).
            (Some(Pos::Source(o)), Some(src)) => o.saturating_sub(src.buffer.len() - format::split_metadata(&src.buffer).1.len()),
            _ => 0,
        };
        self.finish_source();
        // The last place of the text whose markup ends before the cursor.
        let t = &self.doc.text;
        let boundaries: Vec<usize> = t.text.char_indices().map(|(i, _)| i).chain([t.text.len()]).collect();
        let k = boundaries.partition_point(|&o| printed_len(t, o) <= cursor);
        let at = boundaries[k.saturating_sub(1)];
        self.set_caret(Pos::Text(At::new(at, 0)));
    }
}

/// How long the markup of the text before an offset is (without the tags
/// that close what the cut leaves open).
fn printed_len(t: &RichText, offset: usize) -> usize {
    let (before, _) = t.split_at(offset);
    let mut s = format::print(&before);
    loop {
        let trimmed = s.trim_end_matches('\n');
        let Some(open) = trimmed.rfind("</") else { break };
        let tag = &trimmed[open + 2..];
        if !(tag.ends_with('>') && tag[..tag.len() - 1].chars().all(|c| c.is_ascii_alphanumeric())) {
            break;
        }
        s.truncate(open);
    }
    s.len()
}
