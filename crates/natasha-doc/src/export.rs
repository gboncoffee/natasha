//! A document rendered as Markdown or as HTML (alone; see `site` for a
//! document and those it links to).
//!
//! In the text, every line is a paragraph (an empty one is left out).
//! Titles, list items, verses, blocks of code and quotes (of paragraphs and
//! verses) are blocks of their own. What is tagged `hidden` (see `tags`) is
//! left out: a title with its section, a block of code, an image.

use crate::markup::Markup;
use crate::semantics::{self, Section};
use crate::tags;
use crate::text::RichText;
use crate::verse;

/// A run of lines of the same kind of block.
enum Block {
    /// Lines of text, each a paragraph (byte ranges).
    Text(Vec<(usize, usize)>),
    Heading(u8, usize, usize),
    List(Vec<(Markup, usize, usize)>),
    /// The lines of a verse.
    Verse(Vec<(usize, usize)>),
    /// Lines of code of the same markup (language and file), and its language.
    Code(Markup, String, Vec<(usize, usize)>),
    /// The lines of a quote: its paragraphs (`Text`) and verses.
    Quote(Vec<Block>),
}

/// Whether markup is tagged `hidden` (see `tags::HIDDEN`): what it formats
/// is not exported.
fn is_hidden(m: Markup) -> bool {
    m.tags().is_some_and(|tags| tags::has(&tags.get(), tags::HIDDEN))
}

/// The lines of the text that are not exported: those of the sections of
/// its titles tagged `hidden`, and those of its blocks of code tagged so.
struct Hidden(Vec<Section>);

impl Hidden {
    fn of(t: &RichText) -> Hidden {
        Hidden(semantics::sections(t, tags::HIDDEN))
    }

    /// Whether the line starting at `s` is not exported.
    fn line(&self, t: &RichText, s: usize) -> bool {
        self.0.iter().any(|x| inside(s, x)) || t.line_kind(s).is_some_and(is_hidden)
    }
}

/// The blocks of the lines that `keep` keeps (by their starts): a line left
/// out ends the block it was in.
fn blocks_where(t: &RichText, keep: &dyn Fn(usize) -> bool) -> Vec<Block> {
    let mut out: Vec<Block> = vec![];
    // A line was left out since the last block was started.
    let mut cut = false;
    for (s, e) in t.lines() {
        if !keep(s) {
            cut = true;
            continue;
        }
        let last = if std::mem::take(&mut cut) { None } else { out.last_mut() };
        match t.line_kind(s) {
            Some(m) if m.in_quote() => {
                if !matches!(last, Some(Block::Quote(_))) {
                    out.push(Block::Quote(vec![]));
                }
                let Some(Block::Quote(inner)) = out.last_mut() else { unreachable!("a quote was just pushed") };
                match (m, inner.last_mut()) {
                    (Markup::Quote, Some(Block::Text(lines))) => lines.push((s, e)),
                    (Markup::Quote, _) => inner.push(Block::Text(vec![(s, e)])),
                    (_, Some(Block::Verse(lines))) => lines.push((s, e)),
                    _ => inner.push(Block::Verse(vec![(s, e)])),
                }
            }
            None => match last {
                Some(Block::Text(lines)) => lines.push((s, e)),
                _ => out.push(Block::Text(vec![(s, e)])),
            },
            Some(Markup::Heading(l, _)) => out.push(Block::Heading(l, s, e)),
            Some(Markup::Verse { .. }) => match last {
                Some(Block::Verse(lines)) => lines.push((s, e)),
                _ => out.push(Block::Verse(vec![(s, e)])),
            },
            Some(pre @ Markup::Pre { lang, .. }) => match last {
                Some(Block::Code(k, _, lines)) if *k == pre => lines.push((s, e)),
                _ => out.push(Block::Code(pre, lang.get().to_string(), vec![(s, e)])),
            },
            Some(m) => match last {
                Some(Block::List(items)) => items.push((m, s, e)),
                _ => out.push(Block::List(vec![(m, s, e)])),
            },
        }
    }
    out
}

/// The text of a block of code tagged `raw` (see `tags::RAW`): exported as
/// it is, not as code.
fn raw(t: &RichText, m: Markup, lines: &[(usize, usize)]) -> Option<String> {
    let tags = m.tags()?.get();
    tags::has(&tags, tags::RAW).then(|| lines.iter().map(|&(s, e)| &t.text[s..e]).collect::<Vec<_>>().join("\n"))
}

/// Whether bytes `from..to` of a line show nothing once exported: only
/// spaces, besides its hidden images.
fn blank(t: &RichText, from: usize, to: usize) -> bool {
    let mut o = from;
    let mut images: Vec<(usize, usize)> =
        t.marks.iter().filter(|m| !m.is_line() && is_hidden(m.kind) && m.start >= from && m.end <= to).map(|m| (m.start, m.end)).collect();
    images.sort();
    for (s, e) in images.into_iter().chain([(to, to)]) {
        if s > o && !t.text[o..s].trim().is_empty() {
            return false;
        }
        o = o.max(e);
    }
    true
}

/// The paragraphs of lines of text: those that are not empty.
fn paragraphs<'a>(t: &'a RichText, lines: &'a [(usize, usize)]) -> impl Iterator<Item = (usize, usize)> + 'a {
    lines.iter().copied().filter(|&(s, e)| !blank(t, s, e))
}

/// Bytes `from..to` of a line with its spans, written by `open`/`close`
/// for each span and `text` for each run of text; a hidden image is left
/// out.
fn inline(
    t: &RichText,
    from: usize,
    to: usize,
    open: &dyn Fn(Markup, &str) -> String,
    close: &dyn Fn(Markup, &str) -> String,
    text: &dyn Fn(&str, bool) -> String,
    anchor: &dyn Fn(&str) -> String,
) -> String {
    let mut out = String::new();
    let mut o = from;
    let mut code = 0;
    let mut anchors = t.anchors.iter().skip_while(|a| a.offset < from).peekable();
    loop {
        // Anchors in a hidden image go with it.
        while anchors.next_if(|a| a.offset < o).is_some() {}
        while let Some(a) = anchors.next_if(|a| a.offset == o) {
            out.push_str(&anchor(&a.name.get()));
        }
        // The end of a hidden image starting here.
        let mut skip = None;
        for k in t.boundaries(o) {
            let m = t.marks[k.mark];
            if m.start == m.end {
                continue;
            }
            if is_hidden(m.kind) {
                if k.open {
                    skip = Some(m.end);
                }
                continue;
            }
            let content = &t.text[m.start..m.end];
            if k.open {
                out.push_str(&open(m.kind, content));
                code += usize::from(m.kind == Markup::Code);
            } else {
                out.push_str(&close(m.kind, content));
                code -= usize::from(m.kind == Markup::Code);
            }
        }
        if o >= to {
            break;
        }
        if let Some(end) = skip {
            o = end;
            continue;
        }
        let next = t.next_span_edge(o).min(to);
        let next = t.anchors.iter().map(|a| a.offset).filter(|&a| a > o && a < next).min().unwrap_or(next);
        out.push_str(&text(&t.text[o..next], code > 0));
        o = next;
    }
    out
}

// ------------------------------------------------------------------ Markdown

fn md_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if "\\*_`[]<>".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A fence of backticks longer than any run of them in `s`.
fn fence(s: &str, min: usize) -> String {
    let longest = s.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    "`".repeat(min.max(longest + 1))
}

fn md_line(t: &RichText, from: usize, to: usize) -> String {
    let open = |m: Markup, content: &str| match m {
        Markup::Bold => "**".into(),
        Markup::Italic => "*".into(),
        Markup::Link(_) => "[".into(),
        Markup::Image(..) => "![".into(),
        Markup::Code => {
            let f = fence(content, 1);
            if content.starts_with('`') { format!("{f} ") } else { f }
        }
        _ => String::new(),
    };
    let close = |m: Markup, content: &str| match m {
        Markup::Bold => "**".into(),
        Markup::Italic => "*".into(),
        Markup::Link(target) | Markup::Image(target, _) => format!("]({})", target.get()),
        Markup::Code => {
            let f = fence(content, 1);
            if content.ends_with('`') { format!(" {f}") } else { f }
        }
        _ => String::new(),
    };
    let text = |s: &str, code: bool| if code { s.to_string() } else { md_escape(s) };
    let anchor = |name: &str| format!("<a id=\"{name}\"></a>");
    inline(t, from, to, &open, &close, &text, &anchor)
}

/// The text as Markdown (but for what is hidden).
pub fn to_markdown(t: &RichText) -> String {
    let hidden = Hidden::of(t);
    let mut s = md_blocks(t, blocks_where(t, &|s| !hidden.line(t, s))).join("\n\n");
    s.push('\n');
    s
}

/// Blocks as Markdown, each a paragraph of it (several lines, for some).
fn md_blocks(t: &RichText, blocks: Vec<Block>) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut blocks = blocks.into_iter().peekable();
    while let Some(b) = blocks.next() {
        match b {
            Block::Text(lines) => {
                out.extend(paragraphs(t, &lines).map(|(s, e)| md_line(t, s, e)));
            }
            Block::Heading(l, s, e) => out.push(format!("{} {}", "#".repeat(l as usize), md_line(t, s, e))),
            // Its stanzas (between empty lines) are paragraphs, their lines broken.
            Block::Verse(lines) => {
                for stanza in lines.split(|&(s, e)| t.text[s..e].trim().is_empty()).filter(|l| !l.is_empty()) {
                    let rows: Vec<String> = stanza.iter().map(|&(s, e)| verse::plain(&md_line(t, s, e))).collect();
                    out.push(rows.join("\\\n"));
                }
            }
            Block::List(items) => {
                let rows: Vec<String> = items
                    .iter()
                    .map(|&(m, s, e)| {
                        let (indent, marker) = match m {
                            Markup::Bullet { indent } => (indent, "-".to_string()),
                            Markup::Numbered { indent, n } => (indent, format!("{n}.")),
                            Markup::Check { indent, done } => (indent, format!("- [{}]", if done { 'x' } else { ' ' })),
                            _ => (0, "-".into()),
                        };
                        format!("{}{marker} {}", "  ".repeat(indent as usize), md_line(t, s, e))
                    })
                    .collect();
                out.push(rows.join("\n"));
            }
            Block::Code(m, lang, lines) => match raw(t, m, &lines) {
                Some(r) => out.push(r),
                None => {
                    let body: Vec<&str> = lines.iter().map(|&(s, e)| &t.text[s..e]).collect();
                    let body = body.join("\n");
                    let f = fence(&body, 3);
                    out.push(format!("{f}{lang}\n{body}\n{f}"));
                }
            },
            // Its paragraphs and verses, each line after `>`.
            Block::Quote(inner) => {
                let inner = md_blocks(t, inner).join("\n\n");
                let rows: Vec<String> = inner.split('\n').map(|l| if l.is_empty() { ">".into() } else { format!("> {l}") }).collect();
                out.push(rows.join("\n"));
            }
        }
    }
    out
}

// ---------------------------------------------------------------------- HTML
//
// A page is the text but for its special sections, those of the titles
// tagged `sidebar` and `footer` (see `tags`): the body of the first is the
// page's sidebar, of the second its footer. The picture of its image tagged
// `favicon` is its icon. What is hidden is in none of them.

pub(crate) fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// How the links and images of a page are written.
pub trait Links {
    /// Where a link to `target` goes (`None`: its text is written alone).
    fn href(&self, target: &str) -> Option<String>;
    /// Where the picture of an image whose path is `src` is.
    fn src(&self, src: &str) -> String;
    /// Whether a link to `target` goes to the page itself (to any place of
    /// it), as links of a sidebar do.
    fn current(&self, _target: &str) -> bool {
        false
    }
}

/// The links of a page exported alone: documents become `.html` files next
/// to each other, a line of a document is its start, and other files and
/// images are where they are written.
pub struct Alone;

/// Where the page of a document named `doc` in a link is (`notes`,
/// `./notes.nat`: `notes.html`); a path to another file is that file.
fn page_of(doc: &str) -> String {
    let ext = std::path::Path::new(doc).extension().and_then(|x| x.to_str());
    match ext {
        Some(x) if x != "nat" && crate::docs::is_path(doc) => doc.to_string(),
        _ => format!("{}.html", doc.strip_suffix(".nat").unwrap_or(doc)),
    }
}

impl Links for Alone {
    fn href(&self, target: &str) -> Option<String> {
        if crate::docs::is_url(target) {
            return Some(target.trim().to_string());
        }
        Some(match crate::docs::Target::parse(target) {
            Ok(t) => {
                let doc = t.doc.map(|d| page_of(&d)).unwrap_or_default();
                match t.loc {
                    crate::docs::Location::Anchor(a) => format!("{doc}#{a}"),
                    _ => doc,
                }
            }
            Err(_) => target.to_string(),
        })
    }

    fn src(&self, src: &str) -> String {
        src.to_string()
    }
}

fn html_line(t: &RichText, from: usize, to: usize, links: &dyn Links) -> String {
    let open = |m: Markup, _: &str| match m {
        Markup::Bold => "<strong>".into(),
        Markup::Italic => "<em>".into(),
        Markup::Code => "<code>".into(),
        Markup::Link(target) => match links.href(&target.get()) {
            Some(href) if links.current(&target.get()) => format!("<a href=\"{}\" aria-current=\"page\">", html_escape(&href)),
            Some(href) => format!("<a href=\"{}\">", html_escape(&href)),
            None => String::new(),
        },
        // Its text is its `alt`.
        Markup::Image(src, _) => format!("<img src=\"{}\" alt=\"", html_escape(&links.src(&src.get()))),
        _ => String::new(),
    };
    let close = |m: Markup, _: &str| match m {
        Markup::Bold => "</strong>".into(),
        Markup::Italic => "</em>".into(),
        Markup::Code => "</code>".into(),
        Markup::Link(target) if links.href(&target.get()).is_some() => "</a>".into(),
        Markup::Image(..) => "\">".into(),
        _ => String::new(),
    };
    let text = |s: &str, _: bool| html_escape(s);
    let anchor = |name: &str| format!("<a id=\"{}\"></a>", html_escape(name));
    inline(t, from, to, &open, &close, &text, &anchor)
}

/// List items as nested `<ul>`/`<ol>` lists.
fn html_list(t: &RichText, items: &[(Markup, usize, usize)], links: &dyn Links, out: &mut String) {
    // The open lists: whether each is ordered.
    let mut open: Vec<bool> = vec![];
    let close = |open: &mut Vec<bool>, out: &mut String| {
        let ordered = open.pop().expect("an open list");
        out.push_str(&format!("</li></{}>", if ordered { "ol" } else { "ul" }));
    };
    for &(m, s, e) in items {
        let (indent, ordered, n) = match m {
            Markup::Numbered { indent, n } => (indent, true, n),
            Markup::Bullet { indent } | Markup::Check { indent, .. } => (indent, false, 1),
            _ => (0, false, 1),
        };
        let depth = indent as usize + 1;
        while open.len() > depth {
            close(&mut open, out);
        }
        if open.len() == depth && open[depth - 1] != ordered {
            close(&mut open, out);
        }
        if open.len() == depth {
            out.push_str("</li>\n");
        }
        while open.len() < depth {
            let here = open.len() + 1 == depth;
            let ordered = here && ordered;
            if ordered && n != 1 {
                out.push_str(&format!("\n<ol start=\"{n}\">"));
            } else {
                out.push_str(if ordered { "\n<ol>" } else { "\n<ul>" });
            }
            open.push(ordered);
            if !here {
                out.push_str("<li>");
            }
        }
        out.push_str("<li>");
        if let Markup::Check { done, .. } = m {
            out.push_str(if done { "<input type=\"checkbox\" checked disabled> " } else { "<input type=\"checkbox\" disabled> " });
        }
        out.push_str(&html_line(t, s, e, links));
    }
    while !open.is_empty() {
        close(&mut open, out);
    }
}

/// The lines that `keep` keeps (by their starts), as HTML. With `dirs`, a
/// paragraph right before a list (on the line before its first item) names
/// it: they are a *directory*, the list shown under its name when its name
/// is clicked (and from the start when it links to the page itself).
fn html_blocks(t: &RichText, keep: &dyn Fn(usize) -> bool, links: &dyn Links, dirs: bool) -> String {
    html_of(t, blocks_where(t, keep), &semantics::outline(t), links, dirs)
}

/// Blocks as HTML (see `html_blocks`), their titles with the slugs of
/// `headings`.
fn html_of(t: &RichText, blocks: Vec<Block>, headings: &[semantics::Heading], links: &dyn Links, dirs: bool) -> String {
    let mut body = String::new();
    let mut blocks = blocks.into_iter().peekable();
    while let Some(b) = blocks.next() {
        match b {
            Block::Text(lines) => {
                let dir = match (lines.last(), blocks.peek()) {
                    (Some(&(s, e)), Some(Block::List(items))) if dirs && e + 1 == items[0].1 && !t.text[s..e].trim().is_empty() => Some((s, e)),
                    _ => None,
                };
                let named = lines.len() - usize::from(dir.is_some());
                for (s, e) in paragraphs(t, &lines[..named]) {
                    body.push_str(&format!("<p>{}</p>\n", html_line(t, s, e, links)));
                }
                if let Some((s, e)) = dir
                    && let Some(Block::List(items)) = blocks.next()
                {
                    let (from, to) = (items[0].1, items[items.len() - 1].2);
                    let here = t.marks.iter().any(|m| {
                        m.start >= from && m.end <= to && m.start < m.end && matches!(m.kind, Markup::Link(target) if links.current(&target.get()))
                    });
                    body.push_str(&format!("<details{}><summary>{}</summary>", if here { " open" } else { "" }, html_line(t, s, e, links)));
                    html_list(t, &items, links, &mut body);
                    body.push_str("</details>\n");
                }
            }
            Block::Heading(l, s, e) => {
                let id = headings.iter().find(|h| h.offset == s).map(|h| h.slug.as_str()).unwrap_or_default();
                body.push_str(&format!("<h{l} id=\"{}\">{}</h{l}>\n", html_escape(id), html_line(t, s, e, links)));
            }
            Block::Verse(lines) => {
                let rows: Vec<String> = lines.iter().map(|&(s, e)| verse::plain(&html_line(t, s, e, links))).collect();
                body.push_str(&format!("<p class=\"verse\">{}</p>\n", rows.join("\n")));
            }
            Block::List(items) => {
                html_list(t, &items, links, &mut body);
                body.push('\n');
            }
            Block::Code(m, lang, lines) => match raw(t, m, &lines) {
                Some(r) => {
                    body.push_str(&r);
                    body.push('\n');
                }
                None => {
                    let code: Vec<&str> = lines.iter().map(|&(s, e)| &t.text[s..e]).collect();
                    let class = if lang.is_empty() { String::new() } else { format!(" class=\"language-{}\"", html_escape(&lang)) };
                    body.push_str(&format!("<pre><code{class}>{}</code></pre>\n", html_escape(&code.join("\n"))));
                }
            },
            Block::Quote(inner) => {
                body.push_str(&format!("<blockquote>\n{}</blockquote>\n", html_of(t, inner, headings, links, false)));
            }
        }
    }
    body
}

/// The special sections of the text (the sidebar's, the footer's).
fn special(t: &RichText) -> Vec<Section> {
    [tags::SIDEBAR, tags::FOOTER].into_iter().filter_map(|tag| semantics::section(t, tag)).collect()
}

fn inside(s: usize, section: &Section) -> bool {
    section.start <= s && s < section.end
}

/// The text of the page: all of it but its special sections and what is
/// hidden, as HTML.
pub fn body(t: &RichText, links: &dyn Links) -> String {
    let special = special(t);
    let hidden = Hidden::of(t);
    html_blocks(t, &|s| !special.iter().any(|x| inside(s, x)) && !hidden.line(t, s), links, false)
}

/// The body of the section whose title has the tag `tag` (without another
/// special section inside it, nor what is hidden), as HTML, its lists named
/// by the paragraphs right before them directories (see `html_blocks`). A
/// special section the section is inside of (a footer titled `<h6>` under a
/// sidebar titled `<h1>`) leaves it whole. `None` when no title has the
/// tag, or when that title is hidden.
fn part(t: &RichText, tag: &str, links: &dyn Links) -> Option<String> {
    let sec = semantics::section(t, tag)?;
    let hidden = Hidden::of(t);
    if hidden.line(t, sec.start) {
        return None;
    }
    let others: Vec<Section> = special(t).into_iter().filter(|x| *x != sec && inside(x.start, &sec)).collect();
    Some(html_blocks(t, &|s| s > sec.start && s < sec.end && !others.iter().any(|x| inside(s, x)) && !hidden.line(t, s), links, true))
}

/// The page's sidebar: the body of the section of its title tagged
/// `sidebar` (see `part`).
pub fn sidebar(t: &RichText, links: &dyn Links) -> Option<String> {
    part(t, tags::SIDEBAR, links)
}

/// The page's footer: the body of the section of its title tagged
/// `footer`, written as a sidebar is (see `part`).
pub fn footer(t: &RichText, links: &dyn Links) -> Option<String> {
    part(t, tags::FOOTER, links)
}

/// The page's icon: the picture of its first image tagged `favicon`
/// (shown on the page too, unless it is hidden).
pub fn favicon(t: &RichText, links: &dyn Links) -> Option<String> {
    t.marks.iter().filter(|m| m.start < m.end).find_map(|m| match m.kind {
        Markup::Image(src, tags) if tags::has(&tags.get(), tags::FAVICON) => Some(links.src(&src.get())),
        _ => None,
    })
}

/// When the document was created, as its page says it at its top
/// (`08 December, 2026 Anno Domini - 21:01`, in the time zone it was
/// written in); `None` without its `creation`, or when the document is
/// tagged `no_date` (see `tags`).
pub fn date(doc: &crate::Document) -> Option<String> {
    if doc.meta(tags::META).is_some_and(|t| tags::has(t, tags::NO_DATE)) {
        return None;
    }
    let created = doc.meta("creation")?;
    let time = chrono::DateTime::parse_from_rfc3339(created).ok()?;
    Some(format!(
        "<p id=\"date\"><time datetime=\"{}\">{}</time></p>\n",
        html_escape(created),
        time.format("%d %B, %Y <i>Anno Domini</i> - %H:%M")
    ))
}

/// The title of the page: the text of its first title out of its special
/// sections and not hidden, if it has one.
pub fn title(t: &RichText) -> Option<String> {
    let special = special(t);
    let hidden = Hidden::of(t);
    semantics::outline(t)
        .into_iter()
        .filter(|h| !special.iter().any(|x| inside(h.offset, x)) && !hidden.line(t, h.offset))
        .map(|h| h.text)
        .find(|t| !t.is_empty())
}

/// The colors of the dark theme (those of the light one are in [`STYLE`]).
macro_rules! dark {
    () => {
        "color-scheme:dark;--bg:#000000;--fg:#eaeaea;--link:#7aa6da;--visited:#c397d8;--code:#b9ca4a;--dim:#c4c4c4;--codebg:#161616"
    };
}

/// The style of a page: light (Tomorrow) or dark (Tomorrow Night Bright) as
/// the browser prefers, unless the reader chose one (`data-theme`, see
/// [`SCRIPT`]).
const STYLE: &str = concat!(
    ":root{color-scheme:light;--bg:#ffffff;--fg:#4d4d4c;--link:#4271ae;--visited:#8959a8;--code:#718c00;--dim:#6e6e6d;--codebg:#f4f4f4}",
    "@media (prefers-color-scheme:dark){:root:not([data-theme=\"light\"]){",
    dark!(),
    "}}:root[data-theme=\"dark\"]{",
    dark!(),
    "}",
    "html{background:var(--bg);color:var(--fg)}",
    "body{margin:0;font-family:'Liberation Sans',sans-serif;line-height:1.5}",
    "a{color:var(--link);text-decoration:none}a:visited{color:var(--visited)}",
    "main{max-width:42em;margin:2em auto;padding:0 1em}",
    "code,pre{font-family:'Liberation Mono',monospace}",
    "code{color:var(--code);background:var(--codebg);padding:0 .2em}",
    "pre{background:var(--codebg);padding:.8em;overflow:auto}pre code{padding:0}",
    "img{max-width:100%}",
    "li{list-style-position:outside}",
    "p,li,h1,h2,h3,h4,h5,h6{text-align:justify}",
    ".verse{text-align:left;white-space:pre-wrap;margin-left:2em}",
    "blockquote{margin:1em 0 1em 1em;padding-left:1em;border-left:3px solid var(--dim)}",
    "body.sidebar{display:grid;grid-template-columns:15em minmax(0,1fr);grid-template-rows:1fr auto;min-height:100vh}",
    "body.sidebar #sidebar{grid-column:1;grid-row:1/3}",
    "body.sidebar main,body.sidebar footer{grid-column:2;width:100%;box-sizing:border-box}",
    "#sidebar{padding:1em;border-right:1px solid var(--dim)}",
    "#sidebar p,#sidebar li,#sidebar h1,#sidebar h2,#sidebar h3,#sidebar h4,#sidebar h5,#sidebar h6{text-align:left}",
    "#sidebar ul,#sidebar ol{list-style:none;padding-left:0}",
    "#sidebar li{margin-bottom:.6em}",
    "#sidebar li ul,#sidebar li ol,#sidebar details>ul,#sidebar details>ol{margin-top:.6em;padding-left:1em}",
    "#sidebar summary{color:var(--link);cursor:pointer;list-style:none}",
    "#sidebar summary::-webkit-details-marker{display:none}",
    "#sidebar summary::before{content:\"\u{203a} \"}#sidebar details[open]>summary::before{content:\"\u{2304} \"}",
    "#sidebar a[aria-current]{color:var(--fg);font-weight:bold}",
    "#themetoggle{background:none;border:none;padding:0;margin-top:2em;font:inherit;color:var(--link);cursor:pointer}",
    "footer{max-width:42em;margin:0 auto;padding:0 1em 2em;text-align:center}",
    "footer p,footer li{text-align:center}",
    "footer ul,footer ol{list-style:none;padding-left:0}",
    "#date{text-align:center}",
    "@media (max-width:800px){body.sidebar{display:block}#sidebar{border-right:none;border-bottom:1px solid var(--dim)}}",
);

/// The theme the reader chose (kept by the browser), set before the page
/// shows, and the button choosing the other one (`#themetoggle`, hidden
/// without scripts: the browser's preference is then the theme).
const SCRIPT: &str = r#"(function () {
    var root = document.documentElement;
    var chosen = null;
    try { chosen = localStorage.getItem("theme"); } catch (e) {}
    if (chosen === "light" || chosen === "dark")
        root.setAttribute("data-theme", chosen);
    var prefers = window.matchMedia("(prefers-color-scheme: dark)");
    function dark() {
        var t = root.getAttribute("data-theme");
        return t ? t === "dark" : prefers.matches;
    }
    document.addEventListener("DOMContentLoaded", function () {
        var button = document.getElementById("themetoggle");
        if (!button)
            return;
        function label() {
            button.textContent = dark() ? "Toggle light mode" : "Toggle dark mode";
        }
        label();
        button.hidden = false;
        button.addEventListener("click", function () {
            var next = dark() ? "light" : "dark";
            root.setAttribute("data-theme", next);
            try { localStorage.setItem("theme", next); } catch (e) {}
            label();
        });
        prefers.addEventListener("change", label);
    });
})();
"#;

/// The button choosing the theme (see [`SCRIPT`]).
const TOGGLE: &str = "<button id=\"themetoggle\" type=\"button\" hidden>Toggle dark mode</button>\n";

/// A page of HTML.
pub struct Page {
    /// Its title, as text.
    pub title: String,
    /// Where its icon is.
    pub icon: Option<String>,
    /// Its sidebar, as HTML.
    pub sidebar: Option<String>,
    /// Its footer, as HTML.
    pub footer: Option<String>,
    /// When its document was created, as HTML (see [`date`]).
    pub date: Option<String>,
    /// Its text, as HTML.
    pub body: String,
}

impl Page {
    /// The page of the text `t`, titled `title`.
    pub fn of(t: &RichText, title: &str, links: &dyn Links) -> Page {
        Page {
            title: title.to_string(),
            icon: favicon(t, links),
            sidebar: sidebar(t, links),
            footer: footer(t, links),
            date: None,
            body: body(t, links),
        }
    }

    pub fn html(&self) -> String {
        let icon = self.icon.as_ref().map(|i| format!("<link rel=\"icon\" href=\"{}\">\n", html_escape(i))).unwrap_or_default();
        // The button choosing the theme ends the sidebar, or the footer
        // (one with only it, without either).
        let (class, sidebar, toggle) = match &self.sidebar {
            Some(s) => (" class=\"sidebar\"", format!("<nav id=\"sidebar\">\n{s}{TOGGLE}</nav>\n"), ""),
            None => ("", String::new(), TOGGLE),
        };
        let footer = match (&self.footer, toggle) {
            (None, "") => String::new(),
            (f, toggle) => format!("<footer>\n{}{toggle}</footer>\n", f.as_deref().unwrap_or_default()),
        };
        format!(
            "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{}</title>\n{icon}<style>{STYLE}</style>\n<script>\n{SCRIPT}</script>\n</head>\n<body{class}>\n{sidebar}<main>\n{}{}</main>\n{footer}</body>\n</html>\n",
            html_escape(&self.title),
            self.date.as_deref().unwrap_or_default(),
            self.body
        )
    }
}

/// The text as a page of HTML, titled `title`, exported alone (see [`Alone`]).
pub fn to_html(t: &RichText, title: &str) -> String {
    Page::of(t, title, &Alone).html()
}
