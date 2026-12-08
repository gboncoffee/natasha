//! A document rendered as Markdown or as HTML.
//!
//! In the text, every line is a paragraph (an empty one is left out).
//! Titles, list items, verses and blocks of code are blocks of their own.

use crate::markup::Markup;
use crate::semantics;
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
}

fn blocks(t: &RichText) -> Vec<Block> {
    let mut out: Vec<Block> = vec![];
    for (s, e) in t.lines() {
        match t.line_kind(s) {
            None => match out.last_mut() {
                Some(Block::Text(lines)) => lines.push((s, e)),
                _ => out.push(Block::Text(vec![(s, e)])),
            },
            Some(Markup::Heading(l)) => out.push(Block::Heading(l, s, e)),
            Some(Markup::Verse) => match out.last_mut() {
                Some(Block::Verse(lines)) => lines.push((s, e)),
                _ => out.push(Block::Verse(vec![(s, e)])),
            },
            Some(pre @ Markup::Pre { lang, .. }) => match out.last_mut() {
                Some(Block::Code(k, _, lines)) if *k == pre => lines.push((s, e)),
                _ => out.push(Block::Code(pre, lang.get().to_string(), vec![(s, e)])),
            },
            Some(m) => match out.last_mut() {
                Some(Block::List(items)) => items.push((m, s, e)),
                _ => out.push(Block::List(vec![(m, s, e)])),
            },
        }
    }
    out
}

/// The paragraphs of lines of text: those that are not empty.
fn paragraphs<'a>(t: &'a RichText, lines: &'a [(usize, usize)]) -> impl Iterator<Item = (usize, usize)> + 'a {
    lines.iter().copied().filter(|&(s, e)| !t.text[s..e].trim().is_empty())
}

/// Bytes `from..to` of a line with its spans, written by `open`/`close`
/// for each span and `text` for each run of text.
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
        while let Some(a) = anchors.next_if(|a| a.offset == o) {
            out.push_str(&anchor(&a.name.get()));
        }
        for k in t.boundaries(o) {
            let m = t.marks[k.mark];
            if m.start == m.end {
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
        Markup::Image(_) => "![".into(),
        Markup::Code => {
            let f = fence(content, 1);
            if content.starts_with('`') { format!("{f} ") } else { f }
        }
        _ => String::new(),
    };
    let close = |m: Markup, content: &str| match m {
        Markup::Bold => "**".into(),
        Markup::Italic => "*".into(),
        Markup::Link(target) | Markup::Image(target) => format!("]({})", target.get()),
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

/// The text as Markdown.
pub fn to_markdown(t: &RichText) -> String {
    let mut out: Vec<String> = vec![];
    for b in blocks(t) {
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
            Block::Code(_, lang, lines) => {
                let body: Vec<&str> = lines.iter().map(|&(s, e)| &t.text[s..e]).collect();
                let body = body.join("\n");
                let f = fence(&body, 3);
                out.push(format!("{f}{lang}\n{body}\n{f}"));
            }
        }
    }
    let mut s = out.join("\n\n");
    s.push('\n');
    s
}

// ---------------------------------------------------------------------- HTML

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Where a link goes in exported HTML: documents become `.html` files next
/// to each other; a line of a document is its start.
fn href(target: &str) -> String {
    match crate::docs::Target::parse(target) {
        Ok(t) => {
            let doc = t.doc.map(|d| format!("{}.html", d.strip_suffix(".sw").unwrap_or(&d))).unwrap_or_default();
            match t.loc {
                crate::docs::Location::Anchor(a) => format!("{doc}#{a}"),
                _ => doc,
            }
        }
        Err(_) => target.to_string(),
    }
}

fn html_line(t: &RichText, from: usize, to: usize) -> String {
    let open = |m: Markup, _: &str| match m {
        Markup::Bold => "<strong>".into(),
        Markup::Italic => "<em>".into(),
        Markup::Code => "<code>".into(),
        Markup::Link(target) => format!("<a href=\"{}\">", html_escape(&href(&target.get()))),
        // Its text is its `alt`.
        Markup::Image(src) => format!("<img src=\"{}\" alt=\"", html_escape(&src.get())),
        _ => String::new(),
    };
    let close = |m: Markup, _: &str| match m {
        Markup::Bold => "</strong>".into(),
        Markup::Italic => "</em>".into(),
        Markup::Code => "</code>".into(),
        Markup::Link(_) => "</a>".into(),
        Markup::Image(_) => "\">".into(),
        _ => String::new(),
    };
    let text = |s: &str, _: bool| html_escape(s);
    let anchor = |name: &str| format!("<a id=\"{}\"></a>", html_escape(name));
    inline(t, from, to, &open, &close, &text, &anchor)
}

/// List items as nested `<ul>`/`<ol>` lists.
fn html_list(t: &RichText, items: &[(Markup, usize, usize)], out: &mut String) {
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
        out.push_str(&html_line(t, s, e));
    }
    while !open.is_empty() {
        close(&mut open, out);
    }
}

const STYLE: &str = "body{max-width:42em;margin:2em auto;padding:0 1em;font-family:'Liberation Sans',sans-serif;line-height:1.5;color:#222}\
code,pre{font-family:'Liberation Mono',monospace}\
code{background:#f2f2f2;padding:0 .2em}\
pre{background:#f2f2f2;padding:.8em;overflow:auto}\
li{list-style-position:outside}\
p,li,h1,h2,h3,h4,h5,h6{text-align:justify}\
.verse{text-align:left;white-space:pre-wrap;margin-left:2em}";

/// The text as a page of HTML, titled `title`.
pub fn to_html(t: &RichText, title: &str) -> String {
    let mut body = String::new();
    let headings = semantics::outline(t);
    let mut h = headings.iter();
    for b in blocks(t) {
        match b {
            Block::Text(lines) => {
                for (s, e) in paragraphs(t, &lines) {
                    body.push_str(&format!("<p>{}</p>\n", html_line(t, s, e)));
                }
            }
            Block::Heading(l, s, e) => {
                let id = h.next().map(|h| h.slug.clone()).unwrap_or_default();
                body.push_str(&format!("<h{l} id=\"{}\">{}</h{l}>\n", html_escape(&id), html_line(t, s, e)));
            }
            Block::Verse(lines) => {
                let rows: Vec<String> = lines.iter().map(|&(s, e)| verse::plain(&html_line(t, s, e))).collect();
                body.push_str(&format!("<p class=\"verse\">{}</p>\n", rows.join("\n")));
            }
            Block::List(items) => {
                html_list(t, &items, &mut body);
                body.push('\n');
            }
            Block::Code(_, lang, lines) => {
                let code: Vec<&str> = lines.iter().map(|&(s, e)| &t.text[s..e]).collect();
                let class = if lang.is_empty() { String::new() } else { format!(" class=\"language-{}\"", html_escape(&lang)) };
                body.push_str(&format!("<pre><code{class}>{}</code></pre>\n", html_escape(&code.join("\n"))));
            }
        }
    }
    format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<title>{}</title>\n<style>{STYLE}</style>\n</head>\n<body>\n{body}</body>\n</html>\n",
        html_escape(title)
    )
}
