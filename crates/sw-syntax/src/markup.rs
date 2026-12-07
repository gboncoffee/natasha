//! The document format: text with markup written like HTML. Everything
//! outside a tag is text, as it is (spaces and line breaks too); only `<`
//! and `>` are escaped, as `&lt;` and `&gt;` (`&amp;` stands for `&` where it
//! would read as one of them, `&quot;` for `"` in an attribute).
//!
//! - `<b>bold</b>`, `<i>italic</i>` and `<a href="target">a link</a>`:
//!   spans inside a line (nestable, with no link inside a link);
//! - `<code>expression</code>`: code in the text;
//! - `<h1>Title</h1>` to `<h6>`: a title, a whole line;
//! - lists, a line per item: `<ul>` and `<ol>` (`start="3"`) holding `<li>`
//!   items (`value="5"` renumbers one), lists nested inside an item, and
//!   checklist items starting with `<input type="checkbox"/>` (`checked`
//!   when done). Spaces and line breaks between the tags of a list are not
//!   text;
//! - `<pre>` and `</pre>`, each alone on a line, around a block of code;
//!   `<pre closed>` holds code shown closed (only its result).
//!
//! A tag that is not one of these, or a span not closed on its line, is
//! text. The text between two blocks of code is one item, a [`RichText`]:
//! its spans and lines are marks over it, its code is embedded in it.

use sw_graph::text::{EMBED, Mark, RichText};
use sw_graph::{Graph, LinkTarget, Markup, Node, NodeId};

use crate::{ParseError, printer};

/// Inline content, as parsed.
enum Piece {
    Text(String),
    Span(Markup, Vec<Piece>),
    Code(NodeId),
}

/// A tag, as written: `<name attr="value" flag>`, `</name>` or `<name/>`.
struct Tag {
    close: bool,
    name: String,
    attrs: Vec<(String, Option<String>)>,
    /// Its length in bytes.
    len: usize,
}

impl Tag {
    fn attr(&self, name: &str) -> Option<Option<&str>> {
        self.attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_deref())
    }

    fn is(&self, close: bool, name: &str) -> bool {
        self.close == close && self.name == name
    }
}

const ENTITIES: [(&str, char); 4] = [("&lt;", '<'), ("&gt;", '>'), ("&amp;", '&'), ("&quot;", '"')];

fn entity(s: &str) -> Option<(char, usize)> {
    ENTITIES.iter().find(|(e, _)| s.starts_with(e)).map(|(e, c)| (*c, e.len()))
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut i = 0;
    while let Some(c) = s[i..].chars().next() {
        match entity(&s[i..]) {
            Some((c, n)) => {
                out.push(c);
                i += n;
            }
            None => {
                out.push(c);
                i += c.len_utf8();
            }
        }
    }
    out
}

/// The tag at the start of `s`, if it is one (on one line).
fn tag(s: &str) -> Option<Tag> {
    let b = s.as_bytes();
    if b.first() != Some(&b'<') {
        return None;
    }
    let mut i = 1;
    let close = b.get(i) == Some(&b'/');
    if close {
        i += 1;
    }
    let name_end = i + s[i..].bytes().take_while(|c| c.is_ascii_alphanumeric()).count();
    if name_end == i {
        return None;
    }
    let name = s[i..name_end].to_ascii_lowercase();
    i = name_end;
    let mut attrs = vec![];
    loop {
        let ws = s[i..].bytes().take_while(|c| *c == b' ' || *c == b'\t').count();
        i += ws;
        match b.get(i)? {
            b'>' => return Some(Tag { close, name, attrs, len: i + 1 }),
            b'/' if b.get(i + 1) == Some(&b'>') && !close => return Some(Tag { close, name, attrs, len: i + 2 }),
            c if c.is_ascii_alphabetic() && ws > 0 && !close => {
                let n_end = i + s[i..].bytes().take_while(|c| c.is_ascii_alphanumeric() || *c == b'-' || *c == b'_').count();
                let attr = s[i..n_end].to_ascii_lowercase();
                i = n_end;
                if b.get(i) == Some(&b'=') && b.get(i + 1) == Some(&b'"') {
                    let v_end = i + 2 + s[i + 2..].find(['"', '\n'])?;
                    if b[v_end] != b'"' {
                        return None;
                    }
                    attrs.push((attr, Some(unescape(&s[i + 2..v_end]))));
                    i = v_end + 1;
                } else {
                    attrs.push((attr, None));
                }
            }
            _ => return None,
        }
    }
}

/// The level of a title tag (`h1`…`h6`).
fn heading(name: &str) -> Option<u8> {
    let l: u8 = name.strip_prefix('h')?.parse().ok()?;
    (1..=6).contains(&l).then_some(l)
}

/// Whether a line closes a block of code.
fn is_pre_end(line: &str) -> bool {
    line.trim_end() == "</pre>"
}

/// Whether a line opens a block of code, and whether its code is closed
/// (`<pre closed>`).
fn pre_start(line: &str) -> Option<bool> {
    match line.trim_end() {
        "<pre>" => Some(false),
        "<pre closed>" => Some(true),
        _ => None,
    }
}

/// Where the code starting at `start` ends: its closing `</code>` (string
/// and prose literals are skipped).
fn code_end(src: &str, start: usize) -> Option<usize> {
    let b = src.as_bytes();
    let mut j = start;
    while j < b.len() {
        match b[j] {
            b'<' if src[j..].starts_with("</code>") => return Some(j),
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

/// Parses code that is the part of `src` starting at byte `base`, with
/// errors located in `src`.
fn code<T>(src: &str, base: usize, seg: &str, f: impl FnOnce(&str) -> Result<T, ParseError>) -> Result<T, ParseError> {
    f(seg).map_err(|e| ParseError::at(src, base + e.offset, e.message))
}

struct DocParser<'s, 'g> {
    src: &'s str,
    i: usize,
    g: &'g mut Graph,
}

/// Where inline content stops (not consumed), besides the end of its line
/// and the closing tag of the span it is in.
#[derive(Clone, Copy, PartialEq)]
enum Stop {
    Line,
    /// In a list item: at `</li>`, `<li>`, `<ul>` and `<ol>`.
    Item,
}

impl DocParser<'_, '_> {
    fn rest(&self) -> &str {
        &self.src[self.i..]
    }

    fn tag(&self) -> Option<Tag> {
        tag(self.rest())
    }

    fn err(&self, msg: &str) -> ParseError {
        ParseError::at(self.src, self.i, msg)
    }

    /// Skips spaces and line breaks (between the tags of a list).
    fn skip_space(&mut self) {
        self.i += self.rest().bytes().take_while(|c| c.is_ascii_whitespace()).count();
    }

    /// Code in the text, at `<code>`: an expression.
    fn inline_code(&mut self, open: usize) -> Result<NodeId, ParseError> {
        let start = self.i + open;
        let end = code_end(self.src, start).ok_or_else(|| self.err("unterminated code (missing `</code>`)"))?;
        let seg = &self.src[start..end];
        self.i = end + "</code>".len();
        let g = &mut *self.g;
        code(self.src, start, seg, |s| crate::parse_expr(g, s))
    }

    /// Inline content from `self.i` up to the end of the line (not
    /// consumed) or, inside a span (`stack` holds the tags of the open
    /// spans), up to its closing tag (consumed). `None`: the span is not
    /// closed on this line.
    fn inline(&mut self, stack: &mut Vec<String>, stop: Stop) -> Result<Option<Vec<Piece>>, ParseError> {
        let base = stack.len();
        let mut out = vec![];
        let mut text = String::new();
        let flush = |text: &mut String, out: &mut Vec<Piece>| {
            if !text.is_empty() {
                out.push(Piece::Text(std::mem::take(text)));
            }
        };
        while let Some(c) = self.rest().chars().next() {
            if c == '\n' {
                break;
            }
            if c == '&'
                && let Some((e, n)) = entity(self.rest())
            {
                text.push(e);
                self.i += n;
                continue;
            }
            if c == EMBED || c == '\r' {
                self.i += c.len_utf8();
                continue;
            }
            if let Some(t) = self.tag().filter(|_| c == '<') {
                // The closing tag of the span (or title) this is the content of.
                if base > 0 && t.close && stack.last() == Some(&t.name) {
                    self.i += t.len;
                    flush(&mut text, &mut out);
                    return Ok(Some(out));
                }
                if stop == Stop::Item && base == 0 && (t.is(true, "li") || t.is(false, "li") || t.is(false, "ul") || t.is(false, "ol")) {
                    break;
                }
                if !t.close && t.name == "code" {
                    let node = self.inline_code(t.len)?;
                    flush(&mut text, &mut out);
                    out.push(Piece::Code(node));
                    continue;
                }
                let span = match t.name.as_str() {
                    _ if t.close => None,
                    "b" => Some(Markup::Bold),
                    "i" => Some(Markup::Italic),
                    "a" => t.attr("href").flatten().filter(|h| !h.trim().is_empty()).map(|h| Markup::Link(LinkTarget::new(h))),
                    _ => None,
                };
                if let Some(m) = span.filter(|_| !stack.contains(&t.name)) {
                    let save = self.i;
                    self.i += t.len;
                    stack.push(t.name.clone());
                    let inner = self.inline(stack, stop)?;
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
        if base > 0 {
            return Ok(None);
        }
        flush(&mut text, &mut out);
        Ok(Some(out))
    }

    /// The content of a title, after its opening tag, up to its closing tag.
    fn heading_line(&mut self, name: &str) -> Result<Option<Vec<Piece>>, ParseError> {
        let mut stack = vec![name.to_string()];
        let pieces = self.inline(&mut stack, Stop::Line)?;
        Ok(pieces)
    }

    /// A list, after its opening tag, up to its closing tag (consumed): a
    /// line of `t` per item, nested lists one level deeper. `first`: the
    /// current line of `t` has no item yet.
    fn list(&mut self, t: &mut RichText, ordered: bool, mut n: u32, depth: u8, first: &mut bool) -> Result<(), ParseError> {
        loop {
            self.skip_space();
            let Some(tag) = self.tag() else {
                return Err(self.err(if self.i >= self.src.len() { "unterminated list" } else { "expected `<li>` in a list" }));
            };
            if tag.close && (tag.name == "ul" || tag.name == "ol") {
                self.i += tag.len;
                return Ok(());
            }
            if !tag.close && (tag.name == "ul" || tag.name == "ol") {
                self.i += tag.len;
                let start = tag.attr("start").flatten().and_then(|s| s.parse().ok()).unwrap_or(1);
                self.list(t, tag.name == "ol", start, depth.saturating_add(1), first)?;
                continue;
            }
            if !tag.is(false, "li") {
                return Err(self.err("expected `<li>` in a list"));
            }
            self.i += tag.len;
            if let Some(v) = tag.attr("value").flatten().and_then(|s| s.parse().ok()) {
                n = v;
            }
            if !std::mem::take(first) {
                t.text.push('\n');
            }
            let mut kind = if ordered { Markup::Numbered { indent: depth, n } } else { Markup::Bullet { indent: depth } };
            if let Some(input) = self.tag().filter(|x| x.is(false, "input") && x.attr("type").flatten() == Some("checkbox")) {
                self.i += input.len;
                if self.rest().starts_with(' ') {
                    self.i += 1;
                }
                kind = Markup::Check { indent: depth, done: input.attr("checked").is_some() };
            }
            n += 1;
            let start = t.text.len();
            let pieces = self.inline(&mut vec![], Stop::Item)?.unwrap_or_default();
            append(t, pieces);
            add_line(t, start, kind);
            // Nested lists, then the end of the item.
            loop {
                self.skip_space();
                match self.tag() {
                    Some(x) if x.is(true, "li") => {
                        self.i += x.len;
                        break;
                    }
                    Some(x) if x.is(false, "ul") || x.is(false, "ol") => {
                        self.i += x.len;
                        let start = x.attr("start").flatten().and_then(|s| s.parse().ok()).unwrap_or(1);
                        self.list(t, x.name == "ol", start, depth.saturating_add(1), first)?;
                    }
                    // An item not closed ends where the next one (or the list) does.
                    Some(x) if x.is(false, "li") || x.is(true, "ul") || x.is(true, "ol") => break,
                    _ => return Err(self.err("expected `</li>` (an item is one line, its nested lists after it)")),
                }
            }
        }
    }
}

/// Adds the mark of a line (lines before spans).
fn add_line(t: &mut RichText, start: usize, kind: Markup) {
    let at = t.marks.iter().position(|x| !x.is_line()).unwrap_or(t.marks.len());
    t.marks.insert(at, Mark::span(start, t.text.len(), kind));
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

/// Parses a document: its items (cells) are the text between blocks of
/// code ([`Node::TextItem`]), and the code.
pub fn parse_document_items(g: &mut Graph, src: &str) -> Result<Vec<NodeId>, ParseError> {
    parse_document_parts(g, src).map(|(items, _)| items)
}

/// Parses a document: its items, and those of them whose code is closed
/// (in a `<pre closed>` block).
pub fn parse_document_parts(g: &mut Graph, src: &str) -> Result<(Vec<NodeId>, Vec<NodeId>), ParseError> {
    let mut p = DocParser { src, i: 0, g };
    let mut items = vec![];
    let mut closed = vec![];
    let mut cur: Option<RichText> = None;
    let flush = |cur: &mut Option<RichText>, items: &mut Vec<NodeId>, g: &mut Graph| {
        if let Some(t) = cur.take().filter(|t| !t.text.is_empty() || !t.marks.is_empty()) {
            items.push(g.add(Node::TextItem(t)));
        }
    };
    let len = src.len();
    let line_end = |from: usize| src[from..].find('\n').map_or(len, |k| from + k);
    // A line of the current text ended: the next one starts after a line break.
    let mut pending = false;
    loop {
        let end = line_end(p.i);
        if let Some(is_closed) = pre_start(&src[p.i..end]) {
            // The line breaks around a block of code are the block's.
            flush(&mut cur, &mut items, p.g);
            pending = false;
            let body = (end + 1).min(len);
            let mut j = body;
            let close = loop {
                if j >= len {
                    return Err(ParseError::at(src, p.i, "unterminated code block (missing a line with </pre>)"));
                }
                let e = line_end(j);
                if is_pre_end(&src[j..e]) {
                    break (j, e);
                }
                j = e + 1;
            };
            let g = &mut *p.g;
            let block = code(src, body, &src[body..close.0], |s| crate::parse_items(g, s))?;
            if is_closed {
                closed.extend(&block);
            }
            items.extend(block);
            if close.1 + 1 >= len {
                break;
            }
            p.i = close.1 + 1;
            continue;
        }
        let t = cur.get_or_insert_with(RichText::default);
        if pending {
            t.text.push('\n');
        }
        let start = t.text.len();
        let save = p.i;
        let mut done = false;
        if let Some(tag) = p.tag().filter(|t| !t.close) {
            if let Some(level) = heading(&tag.name) {
                p.i += tag.len;
                match p.heading_line(&tag.name)? {
                    Some(pieces) => {
                        append(t, pieces);
                        // What follows the title on its line is part of it.
                        let rest = p.inline(&mut vec![], Stop::Line)?.unwrap_or_default();
                        append(t, rest);
                        add_line(t, start, Markup::Heading(level));
                        done = true;
                    }
                    None => p.i = save,
                }
            } else if tag.name == "ul" || tag.name == "ol" {
                p.i += tag.len;
                let n = tag.attr("start").flatten().and_then(|s| s.parse().ok()).unwrap_or(1);
                p.list(t, tag.name == "ol", n, 0, &mut true)?;
                done = true;
            }
        }
        if !done {
            let pieces = p.inline(&mut vec![], Stop::Line)?.unwrap_or_default();
            append(t, pieces);
        }
        if p.i >= len {
            break;
        }
        if src[p.i..].starts_with('\n') {
            p.i += 1;
        }
        pending = true;
    }
    flush(&mut cur, &mut items, p.g);
    Ok((items, closed))
}

// ------------------------------------------------------------------ printing

/// Appends a character of text, escaped when it would be read as markup.
fn push_char(out: &mut String, c: char, rest: &str) {
    match c {
        '<' => out.push_str("&lt;"),
        '>' => out.push_str("&gt;"),
        '&' if entity(&format!("&{rest}")).is_some() => out.push_str("&amp;"),
        c => out.push(c),
    }
}

fn escape_attr(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.char_indices() {
        match c {
            '"' => out.push_str("&quot;"),
            c => push_char(&mut out, c, &s[i + c.len_utf8()..]),
        }
    }
    out
}

/// The tag opening (or closing) a span.
fn span_tag(m: Markup, open: bool) -> String {
    let name = match m {
        Markup::Italic => "i",
        Markup::Link(_) => "a",
        _ => "b",
    };
    match m {
        Markup::Link(t) if open => format!("<a href=\"{}\">", escape_attr(&t.target())),
        _ if open => format!("<{name}>"),
        _ => format!("</{name}>"),
    }
}

/// Bytes `from..to` of a line of rich text, with its spans and code.
fn print_inline(g: &Graph, t: &RichText, from: usize, to: usize, out: &mut String) {
    let mut o = from;
    loop {
        // Tags of the spans that end and start here (empty ones are not written).
        let seq = t.boundaries(o);
        let mut j = 0;
        while j < seq.len() {
            let m = t.marks[seq[j].mark];
            if m.start == m.end {
                j += 2;
                continue;
            }
            out.push_str(&span_tag(m.kind, seq[j].open));
            j += 1;
        }
        if o >= to {
            break;
        }
        let c = t.text[o..].chars().next().unwrap_or(' ');
        if c == EMBED {
            out.push_str("<code>");
            if let Some(&e) = t.embed_at(o).and_then(|k| t.embeds.get(k)) {
                out.push_str(&printer::print_node(g, e));
            }
            out.push_str("</code>");
        } else {
            push_char(out, c, &t.text[o + c.len_utf8()..]);
        }
        o += c.len_utf8();
    }
}

/// A list's lines (`(start, end, markup)`), as nested lists.
fn print_list(g: &Graph, t: &RichText, lines: &[(usize, usize, Markup)], out: &mut String) {
    struct Level {
        ordered: bool,
        next: u32,
        /// The open item: its line in `rows`, and whether it holds a list.
        item: Option<(usize, bool)>,
    }
    let mut rows: Vec<String> = vec![];
    let mut levels: Vec<Level> = vec![];
    let pad = |k: usize| "  ".repeat(k);
    let close_item = |levels: &mut Vec<Level>, rows: &mut Vec<String>| {
        let k = levels.len() - 1;
        if let Some((row, nested)) = levels[k].item.take() {
            if nested {
                rows.push(format!("{}</li>", pad(k)));
            } else {
                rows[row].push_str("</li>");
            }
        }
    };
    let close_list = |levels: &mut Vec<Level>, rows: &mut Vec<String>| {
        close_item(levels, rows);
        let l = levels.pop().expect("an open list");
        rows.push(format!("{}</{}>", pad(levels.len()), if l.ordered { "ol" } else { "ul" }));
    };
    for &(start, end, m) in lines {
        let (indent, ordered, n) = match m {
            Markup::Numbered { indent, n } => (indent, true, n),
            Markup::Bullet { indent } | Markup::Check { indent, .. } => (indent, false, 0),
            _ => continue,
        };
        let depth = indent as usize + 1;
        while levels.len() > depth {
            close_list(&mut levels, &mut rows);
        }
        if levels.len() == depth && levels[depth - 1].ordered != ordered {
            close_list(&mut levels, &mut rows);
        }
        if levels.len() == depth {
            close_item(&mut levels, &mut rows);
        }
        while levels.len() < depth {
            let k = levels.len();
            if let Some(parent) = levels.last_mut().and_then(|l| l.item.as_mut()) {
                parent.1 = true;
            }
            let here = k + 1 == depth;
            let ordered = here && ordered;
            let start_n = if ordered { n } else { 1 };
            let attr = if ordered && start_n != 1 { format!(" start=\"{start_n}\"") } else { String::new() };
            rows.push(format!("{}<{}{attr}>", pad(k), if ordered { "ol" } else { "ul" }));
            levels.push(Level { ordered, next: start_n, item: None });
        }
        let k = depth - 1;
        let level = &mut levels[k];
        let mut row = pad(k);
        if ordered && n != level.next {
            row.push_str(&format!("<li value=\"{n}\">"));
        } else {
            row.push_str("<li>");
        }
        level.next = n + 1;
        if let Markup::Check { done, .. } = m {
            row.push_str(if done { "<input type=\"checkbox\" checked/> " } else { "<input type=\"checkbox\"/> " });
        }
        print_inline(g, t, start, end, &mut row);
        rows.push(row);
        level.item = Some((rows.len() - 1, false));
    }
    while !levels.is_empty() {
        close_list(&mut levels, &mut rows);
    }
    out.push_str(&rows.join("\n"));
}

/// Prints rich text with its markup (`g` gives the code of its embeds).
pub fn print_rich(g: &Graph, t: &RichText) -> String {
    let mut out = String::new();
    // Its lines: where each starts and ends, and its markup.
    let mut lines = vec![];
    let mut o = 0;
    loop {
        let end = t.line_end(o);
        let m = t.marks.iter().find(|m| m.is_line() && m.start == o).map(|m| m.kind);
        lines.push((o, end, m));
        if end >= t.text.len() {
            break;
        }
        o = end + 1;
    }
    let is_list = |m: Option<Markup>| matches!(m, Some(Markup::Bullet { .. } | Markup::Numbered { .. } | Markup::Check { .. }));
    let mut k = 0;
    while k < lines.len() {
        if k > 0 {
            out.push('\n');
        }
        let (start, end, m) = lines[k];
        if is_list(m) {
            let run: Vec<(usize, usize, Markup)> =
                lines[k..].iter().take_while(|l| is_list(l.2)).map(|&(s, e, m)| (s, e, m.expect("a list line"))).collect();
            k += run.len();
            print_list(g, t, &run, &mut out);
            continue;
        }
        match m {
            Some(Markup::Heading(l)) => {
                out.push_str(&format!("<h{l}>"));
                print_inline(g, t, start, end, &mut out);
                out.push_str(&format!("</h{l}>"));
            }
            _ => print_inline(g, t, start, end, &mut out),
        }
        k += 1;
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

/// Prints the items of a document: text, and code in blocks (consecutive
/// code items share one).
pub fn print_document_items(g: &Graph, items: &[NodeId]) -> String {
    print_document_parts(g, items, &[])
}

/// Prints the items of a document, those in `closed` in `<pre closed>`
/// blocks (consecutive code items that are both open or both closed share
/// a block).
pub fn print_document_parts(g: &Graph, items: &[NodeId], closed: &[NodeId]) -> String {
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
        let is_closed = closed.contains(&items[k]);
        let mut block = String::from(if is_closed { "<pre closed>\n" } else { "<pre>\n" });
        while k < items.len() && !matches!(g.get(items[k]), Node::TextItem(_)) && closed.contains(&items[k]) == is_closed {
            block.push_str(&printer::print_item(g, items[k]));
            block.push('\n');
            k += 1;
        }
        block.push_str("</pre>");
        parts.push(block);
        last_code = true;
    }
    let mut out = parts.join("\n");
    if last_code {
        out.push('\n');
    }
    out
}

/// The attributes of the metadata tag (`<meta creation="…"/>`) a document
/// starts with, and the length of its line.
pub fn split_meta(src: &str) -> Option<(Vec<(String, String)>, usize)> {
    let line_end = src.find('\n').map_or(src.len(), |k| k + 1);
    let t = tag(src).filter(|t| t.is(false, "meta") && src[t.len..line_end].trim().is_empty())?;
    Some((t.attrs.into_iter().map(|(k, v)| (k, v.unwrap_or_default())).collect(), line_end))
}

/// The metadata tag of a document (with its line break), or nothing.
pub fn print_meta(meta: &[(String, String)]) -> String {
    if meta.is_empty() {
        return String::new();
    }
    let attrs: String = meta.iter().map(|(k, v)| format!(" {k}=\"{}\"", escape_attr(v))).collect();
    format!("<meta{attrs}/>\n")
}
