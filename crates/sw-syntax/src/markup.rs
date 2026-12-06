//! The document format: text with markup, like Org or Markdown. Code is in
//! blocks between lines of three backquotes, or between backquotes inside
//! the text; everything else is prose, formatted by markup:
//!
//! - `*bold*` and `/italic/` (spans inside a line, nestable);
//! - `# Title` (up to six `#`), `- item`, `1. item`, `- [ ] item` and
//!   `- [X] item` (whole lines; lists are indented by two spaces per level);
//! - `\` makes the next character plain text.
//!
//! The text between two blocks of code is one item, a [`RichText`]: its
//! spans and lines are marks over it, its code is embedded in it.
//!
//! A marker not escaped always is markup, anywhere (in the middle of a
//! word too): it opens a span, closed by the next same marker on its line.
//! In text, `*` and `/` are always escaped (`std\/editor.sw`, `2 \* 3`); a
//! marker that does not close its span on its line is read as text.

use sw_graph::text::{EMBED, Mark, RichText};
use sw_graph::{Graph, Markup, Node, NodeId};

use crate::{ParseError, printer};

/// The span markup a character marks.
pub fn span_markup(c: char) -> Option<Markup> {
    match c {
        '*' => Some(Markup::Bold),
        '/' => Some(Markup::Italic),
        _ => None,
    }
}

fn span_char(m: Markup) -> char {
    match m {
        Markup::Italic => '/',
        _ => '*',
    }
}

/// The line markup a line starts with, and the length in bytes of its marker.
pub fn line_markup(line: &str) -> Option<(Markup, usize)> {
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
        return Some((Markup::Heading(hashes as u8), hashes + 1));
    }
    let spaces = line.bytes().take_while(|b| *b == b' ').count();
    let indent = (spaces / 2).min(u8::MAX as usize) as u8;
    let rest = &line[spaces..];
    for (pat, done) in [("- [ ] ", false), ("- [X] ", true), ("- [x] ", true)] {
        if rest.starts_with(pat) {
            return Some((Markup::Check { indent, done }, spaces + pat.len()));
        }
    }
    if rest.starts_with("- ") {
        return Some((Markup::Bullet { indent }, spaces + 2));
    }
    let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if (1..=9).contains(&digits) && rest[digits..].starts_with(". ") {
        let n = rest[..digits].parse().ok()?;
        return Some((Markup::Numbered { indent, n }, spaces + digits + 2));
    }
    None
}

/// Whether a line opens or closes a block of code.
pub fn is_fence(line: &str) -> bool {
    line.trim_end() == "```"
}

/// Inline content, as parsed.
enum Piece {
    Text(String),
    Span(Markup, Vec<Piece>),
    Code(NodeId),
}

struct DocParser<'s, 'g> {
    src: &'s str,
    i: usize,
    g: &'g mut Graph,
}

/// Parses code that is the part of `src` starting at byte `base`, with
/// errors located in `src`.
fn code<T>(
    src: &str,
    base: usize,
    seg: &str,
    f: impl FnOnce(&str) -> Result<T, ParseError>,
) -> Result<T, ParseError> {
    f(seg).map_err(|e| ParseError::at(src, base + e.offset, e.message))
}

impl DocParser<'_, '_> {
    /// Code between backquotes at `self.i`: an expression.
    fn inline_code(&mut self) -> Result<NodeId, ParseError> {
        let open = self.i;
        let start = open + 1;
        let end = code_end(self.src, start).ok_or_else(|| ParseError::at(self.src, open, "unterminated code (missing `` ` ``)"))?;
        let seg = &self.src[start..end];
        self.i = end + 1;
        let g = &mut *self.g;
        code(self.src, start, seg, |s| crate::parse_expr(g, s))
    }

    /// Inline content from `self.i` up to the end of the line (not
    /// consumed) or, inside a span (`stack` holds the markers of the open
    /// spans), up to its closing marker (consumed). `None`: the span is not
    /// closed on this line.
    fn inline(&mut self, stack: &mut Vec<char>) -> Result<Option<Vec<Piece>>, ParseError> {
        let mut out = vec![];
        let mut text = String::new();
        let flush = |text: &mut String, out: &mut Vec<Piece>| {
            if !text.is_empty() {
                out.push(Piece::Text(std::mem::take(text)));
            }
        };
        while let Some(c) = self.src[self.i..].chars().next() {
            if c == '\n' {
                break;
            }
            if c == '\\' {
                self.i += 1;
                match self.src[self.i..].chars().next() {
                    Some(e) if e != '\n' => {
                        text.push(e);
                        self.i += e.len_utf8();
                    }
                    _ => text.push('\\'),
                }
                continue;
            }
            if c == '`' {
                let node = self.inline_code()?;
                flush(&mut text, &mut out);
                out.push(Piece::Code(node));
                continue;
            }
            if c == EMBED || c == '\r' {
                self.i += c.len_utf8();
                continue;
            }
            if let Some(m) = span_markup(c) {
                if stack.last() == Some(&c) {
                    self.i += 1;
                    flush(&mut text, &mut out);
                    return Ok(Some(out));
                }
                if !stack.contains(&c) {
                    let save = self.i;
                    self.i += 1;
                    stack.push(c);
                    let inner = self.inline(stack)?;
                    stack.pop();
                    if let Some(children) = inner.filter(|c| !c.is_empty()) {
                        flush(&mut text, &mut out);
                        out.push(Piece::Span(m, children));
                        continue;
                    }
                    self.i = save;
                }
            }
            text.push(c);
            self.i += c.len_utf8();
        }
        if !stack.is_empty() {
            return Ok(None);
        }
        flush(&mut text, &mut out);
        Ok(Some(out))
    }
}

/// Appends parsed inline content to rich text.
fn append(t: &mut RichText, pieces: Vec<Piece>) {
    for p in pieces {
        match p {
            Piece::Text(s) => t.text.push_str(&s),
            Piece::Code(n) => {
                t.text.push(EMBED);
                t.embeds.push(n);
            }
            Piece::Span(m, kids) => {
                let start = t.text.len();
                let at = t.marks.len();
                append(t, kids);
                // Outer spans come before the ones inside them.
                t.marks.insert(at, Mark::span(start, t.text.len(), m));
            }
        }
    }
}

/// Where the code starting at `start` ends: its closing backquote (string
/// and prose literals are skipped).
fn code_end(src: &str, start: usize) -> Option<usize> {
    let b = src.as_bytes();
    let mut j = start;
    while j < b.len() {
        match b[j] {
            b'`' => return Some(j),
            b'"' => {
                j += 1;
                while j < b.len() && b[j] != b'"' {
                    j += if b[j] == b'\\' { 2 } else { 1 };
                }
                j += 1;
            }
            b'/' if b.get(j + 1) == Some(&b'*') => {
                j += 2;
                while j < b.len() && !(b[j] == b'*' && b.get(j + 1) == Some(&b'/')) {
                    j += if b[j] == b'\\' { 2 } else { 1 };
                }
                j += 2;
            }
            _ => j += 1,
        }
    }
    None
}

/// Parses a document in the markup format: its items (cells) are the
/// text between blocks of code ([`Node::TextItem`]), and the code.
pub fn parse_document_items(g: &mut Graph, src: &str) -> Result<Vec<NodeId>, ParseError> {
    let mut p = DocParser { src, i: 0, g };
    let mut items = vec![];
    // The text being read, and whether it has a line yet.
    let mut cur: Option<RichText> = None;
    let flush = |cur: &mut Option<RichText>, items: &mut Vec<NodeId>, g: &mut Graph| {
        if let Some(t) = cur.take().filter(|t| !t.text.is_empty() || !t.marks.is_empty()) {
            items.push(g.add(Node::TextItem(t)));
        }
    };
    let len = src.len();
    let line_end = |from: usize| src[from..].find('\n').map_or(len, |k| from + k);
    loop {
        let end = line_end(p.i);
        let line = &src[p.i..end];
        if is_fence(line) {
            flush(&mut cur, &mut items, p.g);
            let body = (end + 1).min(len);
            let mut j = body;
            let close = loop {
                if j >= len {
                    return Err(ParseError::at(src, p.i, "unterminated code block (missing a line with ```)"));
                }
                let e = line_end(j);
                if is_fence(&src[j..e]) {
                    break (j, e);
                }
                j = e + 1;
            };
            let g = &mut *p.g;
            items.extend(code(src, body, &src[body..close.0], |s| crate::parse_items(g, s))?);
            if close.1 >= len {
                break;
            }
            p.i = close.1 + 1;
            continue;
        }
        let start = cur.get_or_insert_with(RichText::default).text.len();
        let (mark, skip) = match line_markup(line) {
            Some((m, n)) => (Some(m), n),
            None => (None, 0),
        };
        p.i += skip;
        let pieces = p.inline(&mut vec![])?.unwrap_or_default();
        let t = cur.get_or_insert_with(RichText::default);
        append(t, pieces);
        if let Some(m) = mark {
            let at = t.marks.iter().position(|x| !x.is_line()).unwrap_or(t.marks.len());
            t.marks.insert(at, Mark::span(start, t.text.len(), m));
        }
        if p.i >= len {
            break;
        }
        // The line break: part of the text, unless a block of code follows.
        p.i += 1;
        let next = &src[p.i..line_end(p.i)];
        if !is_fence(next) {
            t.text.push('\n');
        }
    }
    flush(&mut cur, &mut items, p.g);
    Ok(items)
}

// ------------------------------------------------------------------ printing

/// Appends a character of text, escaped when it would otherwise be read as
/// markup: a span marker, a backquote and a backslash always are; the first
/// character of a line that would read as a line's markup (`line_start_escape`).
fn push_char(out: &mut String, c: char, line_start_escape: bool) {
    if c == '\\' || c == '`' || span_markup(c).is_some() || line_start_escape {
        out.push('\\');
    }
    out.push(c);
}

/// Prints rich text with its markup (`g` gives the code of its embeds).
pub fn print_rich(g: &Graph, t: &RichText) -> String {
    let mut out = String::new();
    let chars: Vec<(usize, char)> = t.text.char_indices().collect();
    let mut stack: Vec<char> = vec![];
    let mut embed = 0;
    let mut escape_at = None;
    for k in 0..=chars.len() {
        let o = chars.get(k).map_or(t.text.len(), |c| c.0);
        let line_start = o == 0 || t.text[..o].ends_with('\n');
        if line_start {
            let mark = t.marks.iter().find(|m| m.is_line() && m.start == o);
            match mark {
                Some(m) => out.push_str(&m.kind.marker()),
                None => {
                    // Text that would be read as a line's markup is escaped.
                    let rest: String = chars[k..].iter().map(|c| c.1).take_while(|c| *c != '\n').collect();
                    if line_markup(&rest).is_some() || is_fence(&rest) {
                        escape_at = Some(k + rest.chars().take_while(|c| *c == ' ').count());
                    }
                }
            }
        }
        // Markers of the spans that end and start here (empty ones are not written).
        let seq = t.boundaries(o);
        let mut j = 0;
        while j < seq.len() {
            let m = t.marks[seq[j].mark];
            if m.start == m.end {
                j += 2;
                continue;
            }
            let c = span_char(m.kind);
            if seq[j].open {
                stack.push(c);
            } else {
                stack.pop();
            }
            out.push(c);
            j += 1;
        }
        let Some(&(_, c)) = chars.get(k) else { break };
        if c == EMBED {
            out.push('`');
            if let Some(&e) = t.embeds.get(embed) {
                out.push_str(&printer::print_node(g, e));
            }
            out.push('`');
            embed += 1;
            continue;
        }
        push_char(&mut out, c, escape_at == Some(k));
    }
    out
}

/// The text of a text item, as it is written in the document.
pub fn markup_text(g: &Graph, item: NodeId) -> String {
    match g.get(item) {
        Node::TextItem(t) => print_rich(g, t),
        _ => String::new(),
    }
}

/// Prints the items of a document in the markup format: text, and code in
/// blocks (consecutive code items share one).
pub fn print_document_items(g: &Graph, items: &[NodeId]) -> String {
    let mut parts = vec![];
    let mut k = 0;
    let mut last_code = false;
    while k < items.len() {
        if let Node::TextItem(t) = g.get(items[k]) {
            parts.push(print_rich(g, t));
            last_code = false;
            k += 1;
            continue;
        }
        let mut block = String::from("```\n");
        while k < items.len() && !matches!(g.get(items[k]), Node::TextItem(_)) {
            block.push_str(&printer::print_item(g, items[k]));
            block.push('\n');
            k += 1;
        }
        block.push_str("```");
        parts.push(block);
        last_code = true;
    }
    let mut out = parts.join("\n");
    if last_code {
        out.push('\n');
    }
    out
}
