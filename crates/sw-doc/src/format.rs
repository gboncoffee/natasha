//! The document format: text with markup written like HTML. Everything
//! outside a tag is text, as it is (spaces and line breaks too); only `<`
//! and `>` are escaped, as `&lt;` and `&gt;` (`&amp;` stands for `&` where it
//! would read as one of them, `&quot;` for `"` in an attribute).
//!
//! - `<b>bold</b>`, `<i>italic</i>` and `<a href="target">a link</a>`:
//!   spans inside a line (nestable, with no link inside a link);
//! - `<code>text</code>`: code in the text, verbatim;
//! - `<img src="cat.png" alt="A cat"/>`: an image, a span whose text is its
//!   `alt` (its `src` when it has none), `tags="favicon"` its tags (see
//!   `tags`);
//! - `<a id="name"></a>`: an anchor, a named place of the text;
//! - `<h1>Title</h1>` to `<h6>`: a title, a whole line (`tags="sidebar"`:
//!   its tags, see `tags`);
//! - lists, a line per item: `<ul>` and `<ol>` (`start="3"`) holding `<li>`
//!   items (`value="5"` renumbers one), lists nested inside an item, and
//!   checklist items starting with `<input type="checkbox"/>` (`checked`
//!   when done). Spaces and line breaks between the tags of a list are not
//!   text;
//! - `<pre>` (or `<pre lang="rust">`, `<pre lang="rust" tangle="src/lib.rs">`)
//!   and `</pre>`, each alone on a line, around a block of code: its lines,
//!   verbatim (escaped like text); `tangle` is the file it is written to
//!   (see `tangle`), `tags` its tags (see `tags`);
//! - `<verse>` and `</verse>`, each alone on a line, around a verse: its
//!   lines, text with spans, empty ones too;
//! - `<quote>` and `</quote>`, each alone on a line, around a quote: its
//!   lines, paragraphs (text with spans, empty ones too) and verses.
//!
//! A title, a list item and a block of code can be folded: `folded` on its
//! tag (`<h2 folded>`, `<li folded>`, `<pre lang="sh" folded>`) hides what
//! it holds (see `folds`); a line holding nothing is not written folded.
//!
//! A tag that is not one of these, or a span not closed on its line, is
//! text. A document may start with a metadata line, `<meta name="value"/>`.

use std::fmt;

use crate::markup::{Markup, Name};
use crate::text::{Anchor, Mark, RichText};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub offset: usize,
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl ParseError {
    fn at(src: &str, offset: usize, message: impl Into<String>) -> Self {
        let before = &src[..offset.min(src.len())];
        let line = before.matches('\n').count() + 1;
        let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
        ParseError { offset, line, column, message: message.into() }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.line, self.column, self.message)
    }
}

impl std::error::Error for ParseError {}

/// Inline content, as parsed.
enum Piece {
    Text(String),
    Span(Markup, Vec<Piece>),
    Anchor(Name),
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

/// Whether a line opens a block of code, and its markup: its language and
/// the file it is tangled to (`<pre>`, `<pre lang="rust" tangle="a.rs">`;
/// `<pre closed>` was code shown closed).
fn pre_start(line: &str) -> Option<(Markup, bool)> {
    let line = line.trim_end();
    let t = tag(line).filter(|t| t.is(false, "pre") && t.len == line.len())?;
    let attr = |name: &str| Name::new(t.attr(name).flatten().unwrap_or("").trim());
    Some((Markup::Pre { lang: attr("lang"), tangle: attr("tangle"), tags: tags_of(&t) }, t.attr("folded").is_some()))
}

/// The tags of a tag's `tags` attribute (see `tags`), as written.
fn tags_of(t: &Tag) -> Name {
    Name::new(&crate::tags::normalize(t.attr("tags").flatten().unwrap_or("")))
}

/// Whether a line is a tag alone (`<verse>`, `</verse>`).
fn is_tag_line(line: &str, close: bool, name: &str) -> bool {
    let line = line.trim_end();
    tag(line).is_some_and(|t| t.is(close, name) && t.len == line.len())
}

struct DocParser<'s> {
    src: &'s str,
    i: usize,
}

/// Where inline content stops (not consumed), besides the end of its line
/// and the closing tag of the span it is in.
#[derive(Clone, Copy, PartialEq)]
enum Stop {
    Line,
    /// In a list item: at `</li>`, `<li>`, `<ul>` and `<ol>`.
    Item,
}

impl DocParser<'_> {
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

    /// Code in the text, after `<code>` (`open` bytes from here): its
    /// text, up to `</code>` on the same line (consumed). `None`: not closed.
    fn inline_code(&mut self, open: usize) -> Option<String> {
        let start = self.i + open;
        let line_end = self.src[start..].find('\n').map_or(self.src.len(), |k| start + k);
        let end = start + self.src[start..line_end].find("</code>")?;
        self.i = end + "</code>".len();
        Some(unescape(&self.src[start..end]))
    }

    /// Inline content from `self.i` up to the end of the line (not
    /// consumed) or, inside a span (`stack` holds the tags of the open
    /// spans), up to its closing tag (consumed). `None`: the span is not
    /// closed on this line.
    fn inline(&mut self, stack: &mut Vec<String>, stop: Stop) -> Option<Vec<Piece>> {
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
            if c == '\r' {
                self.i += 1;
                continue;
            }
            if let Some(t) = self.tag().filter(|_| c == '<') {
                // The closing tag of the span (or title) this is the content of.
                if base > 0 && t.close && stack.last() == Some(&t.name) {
                    self.i += t.len;
                    flush(&mut text, &mut out);
                    return Some(out);
                }
                if stop == Stop::Item && base == 0 && (t.is(true, "li") || t.is(false, "li") || t.is(false, "ul") || t.is(false, "ol")) {
                    break;
                }
                if t.is(false, "code") {
                    let save = self.i;
                    match self.inline_code(t.len) {
                        Some(code) if !code.is_empty() => {
                            flush(&mut text, &mut out);
                            out.push(Piece::Span(Markup::Code, vec![Piece::Text(code)]));
                            continue;
                        }
                        Some(_) => continue,
                        None => self.i = save,
                    }
                }
                // An image: `<img src="path" alt="text" tags="a b"/>`, its
                // text the `alt` (the path, without one).
                if t.is(false, "img")
                    && let Some(src) = t.attr("src").flatten().filter(|s| !s.trim().is_empty())
                {
                    let alt = t.attr("alt").flatten().filter(|a| !a.is_empty()).unwrap_or(src).to_string();
                    flush(&mut text, &mut out);
                    out.push(Piece::Span(Markup::Image(Name::new(src), tags_of(&t)), vec![Piece::Text(alt)]));
                    self.i += t.len;
                    continue;
                }
                // An anchor: `<a id="name"></a>` (or `<a id="name"/>`).
                if t.is(false, "a")
                    && t.attr("href").is_none()
                    && let Some(id) = t.attr("id").flatten().map(str::trim).filter(|id| !id.is_empty())
                {
                    let after = &self.rest()[t.len..];
                    let close = if self.rest()[..t.len].ends_with("/>") {
                        Some(0)
                    } else {
                        tag(after).filter(|x| x.is(true, "a")).map(|x| x.len)
                    };
                    if let Some(n) = close {
                        flush(&mut text, &mut out);
                        out.push(Piece::Anchor(Name::new(id)));
                        self.i += t.len + n;
                        continue;
                    }
                }
                let span = match t.name.as_str() {
                    _ if t.close => None,
                    "b" => Some(Markup::Bold),
                    "i" => Some(Markup::Italic),
                    "a" => t.attr("href").flatten().filter(|h| !h.trim().is_empty()).map(|h| Markup::Link(Name::new(h))),
                    _ => None,
                };
                if let Some(m) = span.filter(|_| !stack.contains(&t.name)) {
                    let save = self.i;
                    self.i += t.len;
                    stack.push(t.name.clone());
                    let inner = self.inline(stack, stop);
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
            return None;
        }
        flush(&mut text, &mut out);
        Some(out)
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
            let folded = tag.attr("folded").is_some();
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
            let pieces = self.inline(&mut vec![], Stop::Item).unwrap_or_default();
            append(t, pieces);
            add_line(t, start, kind);
            fold_line(t, start, folded);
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

    /// A line of text at the parser's place, up to its end (not consumed),
    /// formatted as `kind`.
    fn text_line(&mut self, t: &mut RichText, kind: Markup, pending: &mut bool) {
        if *pending {
            t.text.push('\n');
        }
        let start = t.text.len();
        let pieces = self.inline(&mut vec![], Stop::Line).unwrap_or_default();
        append(t, pieces);
        add_line(t, start, kind);
        *pending = true;
    }

    /// A verse whose `<verse>` line starts at `open`: its lines, up to its
    /// `</verse>` line, in a quote or not. Returns where that line ends.
    fn verse(&mut self, t: &mut RichText, open: usize, quote: bool, pending: &mut bool) -> Result<usize, ParseError> {
        let src = self.src;
        let line_end = |from: usize| src[from..].find('\n').map_or(src.len(), |k| from + k);
        let kind = Markup::Verse { quote };
        let mut j = (line_end(open) + 1).min(src.len());
        let mut empty = true;
        let close = loop {
            if j >= src.len() {
                return Err(ParseError::at(src, open, "unterminated verse (missing a line with </verse>)"));
            }
            let e = line_end(j);
            if is_tag_line(&src[j..e], true, "verse") {
                break e;
            }
            self.i = j;
            self.text_line(t, kind, pending);
            empty = false;
            j = e + 1;
        };
        if empty {
            empty_line(t, kind, pending);
        }
        Ok(close)
    }
}

/// An empty line formatted as `kind` (an empty verse or quote).
fn empty_line(t: &mut RichText, kind: Markup, pending: &mut bool) {
    if *pending {
        t.text.push('\n');
    }
    let start = t.text.len();
    add_line(t, start, kind);
    *pending = true;
}

/// Folds the line starting at `start` (see `folds`), when `folded`.
fn fold_line(t: &mut RichText, start: usize, folded: bool) {
    if let Some(i) = t.line_mark(start) {
        t.marks[i].folded = folded;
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
            Piece::Anchor(name) => t.anchors.push(Anchor { offset: t.text.len(), name }),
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

/// Parses the text of a document (without its metadata line).
pub fn parse(src: &str) -> Result<RichText, ParseError> {
    let mut p = DocParser { src, i: 0 };
    let mut t = RichText::default();
    let len = src.len();
    let line_end = |from: usize| src[from..].find('\n').map_or(len, |k| from + k);
    // A line of the text ended: the next one starts after a line break.
    let mut pending = false;
    if src.is_empty() {
        return Ok(t);
    }
    loop {
        let end = line_end(p.i);
        if let Some((pre, folded)) = pre_start(&src[p.i..end]) {
            let body = (end + 1).min(len);
            let mut j = body;
            let mut lines = vec![];
            let close = loop {
                if j >= len {
                    return Err(ParseError::at(src, p.i, "unterminated code block (missing a line with </pre>)"));
                }
                let e = line_end(j);
                if is_pre_end(&src[j..e]) {
                    break e;
                }
                lines.push(unescape(src[j..e].strip_suffix('\r').unwrap_or(&src[j..e])));
                j = e + 1;
            };
            if lines.is_empty() {
                lines.push(String::new());
            }
            for (k, l) in lines.into_iter().enumerate() {
                if pending {
                    t.text.push('\n');
                }
                let start = t.text.len();
                t.text.push_str(&l);
                add_line(&mut t, start, pre);
                fold_line(&mut t, start, folded && k == 0);
                pending = true;
            }
            if close + 1 >= len {
                break;
            }
            p.i = close + 1;
            continue;
        }
        if is_tag_line(&src[p.i..end], false, "verse") {
            let close = p.verse(&mut t, p.i, false, &mut pending)?;
            if close + 1 >= len {
                break;
            }
            p.i = close + 1;
            continue;
        }
        if is_tag_line(&src[p.i..end], false, "quote") {
            let open = p.i;
            let mut j = (end + 1).min(len);
            let mut empty = true;
            let close = loop {
                if j >= len {
                    return Err(ParseError::at(src, open, "unterminated quote (missing a line with </quote>)"));
                }
                let e = line_end(j);
                if is_tag_line(&src[j..e], true, "quote") {
                    break e;
                }
                empty = false;
                if is_tag_line(&src[j..e], false, "verse") {
                    j = p.verse(&mut t, j, true, &mut pending)? + 1;
                    continue;
                }
                p.i = j;
                p.text_line(&mut t, Markup::Quote, &mut pending);
                j = e + 1;
            };
            if empty {
                empty_line(&mut t, Markup::Quote, &mut pending);
            }
            if close + 1 >= len {
                break;
            }
            p.i = close + 1;
            continue;
        }
        if pending {
            t.text.push('\n');
        }
        let start = t.text.len();
        let save = p.i;
        let mut done = false;
        if let Some(tag) = p.tag().filter(|t| !t.close) {
            if let Some(level) = heading(&tag.name) {
                p.i += tag.len;
                match p.inline(&mut vec![tag.name.clone()], Stop::Line) {
                    Some(pieces) => {
                        append(&mut t, pieces);
                        // What follows the title on its line is part of it.
                        let rest = p.inline(&mut vec![], Stop::Line).unwrap_or_default();
                        append(&mut t, rest);
                        add_line(&mut t, start, Markup::Heading(level, tags_of(&tag)));
                        fold_line(&mut t, start, tag.attr("folded").is_some());
                        done = true;
                    }
                    None => p.i = save,
                }
            } else if tag.name == "ul" || tag.name == "ol" {
                p.i += tag.len;
                let n = tag.attr("start").flatten().and_then(|s| s.parse().ok()).unwrap_or(1);
                p.list(&mut t, tag.name == "ol", n, 0, &mut true)?;
                done = true;
            }
        }
        if !done {
            let pieces = p.inline(&mut vec![], Stop::Line).unwrap_or_default();
            append(&mut t, pieces);
        }
        if p.i >= len {
            break;
        }
        if src[p.i..].starts_with('\n') {
            p.i += 1;
        }
        pending = true;
    }
    // Stresses typed anywhere in a syllable stress it, from its start.
    crate::verse::settle(&mut t);
    Ok(t)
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

/// Text written as it reads: `<` and `>` escaped (and `&` where it would
/// read as one of them).
pub fn escape(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.char_indices() {
        push_char(&mut out, c, &s[i + c.len_utf8()..]);
    }
    out
}

/// Text written as the value of an attribute: escaped as text, and `"` too.
pub fn escape_attr(s: &str) -> String {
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
        Markup::Code => "code",
        _ => "b",
    };
    match m {
        Markup::Link(t) if open => format!("<a href=\"{}\">", escape_attr(&t.get())),
        _ if open => format!("<{name}>"),
        _ => format!("</{name}>"),
    }
}

/// The tag of an image of the file at `src`, described by `text`, with the
/// tags `tags`.
fn img_tag(src: &str, text: &str, tags: &str) -> String {
    let alt = if text == src { String::new() } else { format!(" alt=\"{}\"", escape_attr(text)) };
    let tags = if tags.is_empty() { String::new() } else { format!(" tags=\"{}\"", escape_attr(tags)) };
    format!("<img src=\"{}\"{alt}{tags}/>", escape_attr(src))
}

/// Bytes `from..to` of a line of rich text, with its spans and anchors.
fn print_inline(t: &RichText, from: usize, to: usize, out: &mut String) {
    let mut o = from;
    let mut anchors = t.anchors.iter().skip_while(|a| a.offset < from).peekable();
    loop {
        // Anchors here (those inside an image, skipped with it, are lost).
        while anchors.next_if(|a| a.offset < o).is_some() {}
        while let Some(a) = anchors.next_if(|a| a.offset == o) {
            out.push_str(&format!("<a id=\"{}\"></a>", escape_attr(&a.name.get())));
        }
        // Tags of the spans that end and start here (empty ones are not
        // written); an image is one tag, its text in it.
        let seq = t.boundaries(o);
        let mut image = None;
        let mut j = 0;
        while j < seq.len() {
            let m = t.marks[seq[j].mark];
            if m.start == m.end {
                j += 2;
                continue;
            }
            match m.kind {
                Markup::Image(src, tags) if seq[j].open => image = Some((src, tags, m.end)),
                Markup::Image(..) => {}
                kind => out.push_str(&span_tag(kind, seq[j].open)),
            }
            j += 1;
        }
        if let Some((src, tags, end)) = image {
            out.push_str(&img_tag(&src.get(), &t.text[o..end], &tags.get()));
            o = end;
            continue;
        }
        if o >= to {
            break;
        }
        let c = t.text[o..].chars().next().unwrap_or(' ');
        push_char(out, c, &t.text[o + c.len_utf8()..]);
        o += c.len_utf8();
    }
}

/// ` folded` when the line starting at `start` is folded, holding others
/// (a line holding nothing is not written folded).
fn folded_attr(start: usize, folds: &[crate::folds::Fold]) -> &'static str {
    if folds.iter().any(|f| f.line == start && f.folded) { " folded" } else { "" }
}

/// A list's lines (`(start, end, markup)`), as nested lists.
fn print_list(t: &RichText, lines: &[(usize, usize, Markup)], folds: &[crate::folds::Fold], out: &mut String) {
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
        let folded = folded_attr(start, folds);
        if ordered && n != level.next {
            row.push_str(&format!("<li value=\"{n}\"{folded}>"));
        } else {
            row.push_str(&format!("<li{folded}>"));
        }
        level.next = n + 1;
        if let Markup::Check { done, .. } = m {
            row.push_str(if done { "<input type=\"checkbox\" checked/> " } else { "<input type=\"checkbox\"/> " });
        }
        print_inline(t, start, end, &mut row);
        rows.push(row);
        level.item = Some((rows.len() - 1, false));
    }
    while !levels.is_empty() {
        close_list(&mut levels, &mut rows);
    }
    out.push_str(&rows.join("\n"));
}

/// Prints the verse starting at line `k` (in a quote or not), its closing
/// tag ending a line, and moves `k` past it.
fn print_verse(t: &RichText, lines: &[(usize, usize, Option<Markup>)], k: &mut usize, quote: bool, out: &mut String) {
    out.push_str("<verse>\n");
    while let Some(&(s, e, Some(Markup::Verse { quote: q }))) = lines.get(*k)
        && q == quote
    {
        print_inline(t, s, e, out);
        out.push('\n');
        *k += 1;
    }
    out.push_str("</verse>\n");
}

/// Prints the text of a document with its markup.
pub fn print(t: &RichText) -> String {
    let mut out = String::new();
    let lines: Vec<(usize, usize, Option<Markup>)> = t.lines().map(|(s, e)| (s, e, t.line_kind(s))).collect();
    let is_list = |m: Option<Markup>| m.is_some_and(Markup::is_list);
    let folds = crate::folds::all(t);
    let mut k = 0;
    // The text ends with a block: its closing tag ends a line.
    let mut last_block = false;
    while k < lines.len() {
        if k > 0 {
            out.push('\n');
        }
        let (start, end, m) = lines[k];
        last_block = false;
        if is_list(m) {
            let run: Vec<(usize, usize, Markup)> =
                lines[k..].iter().take_while(|l| is_list(l.2)).map(|&(s, e, m)| (s, e, m.expect("a list line"))).collect();
            k += run.len();
            print_list(t, &run, &folds, &mut out);
            continue;
        }
        match m {
            Some(pre @ Markup::Pre { lang, tangle, tags }) => {
                out.push_str("<pre");
                for (name, value) in [("lang", lang), ("tangle", tangle), ("tags", tags)] {
                    let value = value.get();
                    if !value.is_empty() {
                        out.push_str(&format!(" {name}=\"{}\"", escape_attr(&value)));
                    }
                }
                out.push_str(folded_attr(start, &folds));
                out.push_str(">\n");
                while let Some(&(s, e, Some(m))) = lines.get(k)
                    && m == pre
                {
                    out.push_str(&escape(&t.text[s..e]));
                    out.push('\n');
                    k += 1;
                }
                out.push_str("</pre>");
                last_block = true;
                continue;
            }
            Some(Markup::Verse { quote: false }) => {
                print_verse(t, &lines, &mut k, false, &mut out);
                out.pop();
                last_block = true;
                continue;
            }
            Some(m) if m.in_quote() => {
                out.push_str("<quote>\n");
                while let Some(&(s, e, Some(m))) = lines.get(k)
                    && m.in_quote()
                {
                    if m.is_verse() {
                        print_verse(t, &lines, &mut k, true, &mut out);
                    } else {
                        print_inline(t, s, e, &mut out);
                        out.push('\n');
                        k += 1;
                    }
                }
                out.push_str("</quote>");
                last_block = true;
                continue;
            }
            Some(Markup::Heading(l, tags)) => {
                let tags = tags.get();
                let folded = folded_attr(start, &folds);
                match &*tags {
                    "" => out.push_str(&format!("<h{l}{folded}>")),
                    tags => out.push_str(&format!("<h{l} tags=\"{}\"{folded}>", escape_attr(tags))),
                }
                print_inline(t, start, end, &mut out);
                out.push_str(&format!("</h{l}>"));
            }
            _ => print_inline(t, start, end, &mut out),
        }
        k += 1;
    }
    if last_block {
        out.push('\n');
    }
    out
}

/// The metadata of a document: the attributes of a `<meta/>` tag alone on
/// its first line (like `<meta creation="2026-12-06T14:30:05-03:00"/>`).
/// They are not part of the document's text.
pub type Metadata = Vec<(String, String)>;

/// Splits a document's source into its metadata and the rest of the source.
pub fn split_metadata(src: &str) -> (Metadata, &str) {
    let line_end = src.find('\n').map_or(src.len(), |k| k + 1);
    match tag(src).filter(|t| t.is(false, "meta") && src[t.len..line_end].trim().is_empty()) {
        Some(t) => (t.attrs.into_iter().map(|(k, v)| (k, v.unwrap_or_default())).collect(), &src[line_end..]),
        None => (vec![], src),
    }
}

/// The metadata line of a document (with its line break), or nothing.
pub fn print_metadata(meta: &Metadata) -> String {
    if meta.is_empty() {
        return String::new();
    }
    let attrs: String = meta.iter().map(|(k, v)| format!(" {k}=\"{}\"", escape_attr(v))).collect();
    format!("<meta{attrs}/>\n")
}
