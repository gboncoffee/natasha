//! What the text of a document means: its titles (an outline), the places
//! it names (anchors), its tasks (checklist items), its links and its code.
//! Everything is found from the markup, in one pass over the marks.

use crate::markup::Markup;
use crate::text::RichText;

/// Where each line of a text starts, to turn byte offsets into lines and
/// columns and back.
pub struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    pub fn new(text: &str) -> LineIndex {
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
        LineIndex { starts }
    }

    /// The line (from 1) of a byte offset.
    pub fn line(&self, offset: usize) -> usize {
        self.starts.partition_point(|&s| s <= offset)
    }

    /// The line (from 1) and character (from 1) of a byte offset.
    pub fn line_col(&self, text: &str, offset: usize) -> (usize, usize) {
        let line = self.line(offset);
        let start = self.starts[line - 1];
        (line, text[start..offset.min(text.len())].chars().count() + 1)
    }

    /// The byte offset of a line (from 1) and a character of it (from 1),
    /// clamped to the line; `None` past the last line.
    pub fn offset(&self, text: &str, line: usize, col: Option<usize>) -> Option<usize> {
        let start = *self.starts.get(line.checked_sub(1)?)?;
        let end = text[start..].find('\n').map_or(text.len(), |k| start + k);
        let col = col.unwrap_or(1).saturating_sub(1);
        Some(text[start..end].char_indices().nth(col).map_or(end, |(i, _)| start + i))
    }

    pub fn count(&self) -> usize {
        self.starts.len()
    }
}

/// A title of the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    pub level: u8,
    pub text: String,
    /// Byte offset of its start.
    pub offset: usize,
    /// Its line (from 1).
    pub line: usize,
    /// The anchor it gives (`## Next steps` → `next-steps`), unique in the text.
    pub slug: String,
}

/// A checklist item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    pub text: String,
    pub done: bool,
    pub indent: u8,
    pub offset: usize,
    pub line: usize,
    /// The titles it is under, outermost first.
    pub section: Vec<String>,
}

/// A link of the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub text: String,
    pub target: String,
    pub offset: usize,
    pub line: usize,
}

/// A block of code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeBlock {
    /// Its language (empty when it has none).
    pub lang: String,
    /// The file it is tangled to, as written (empty when it names none).
    pub tangle: String,
    pub text: String,
    /// Its first line (from 1), and how many lines it has.
    pub line: usize,
    pub lines: usize,
}

/// The slug of a title: lowercase letters and digits, words joined by `-`.
pub fn slug(title: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in title.chars() {
        if c.is_alphanumeric() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.extend(c.to_lowercase());
        } else if c != '\'' && c != '\u{2019}' {
            dash = true;
        }
    }
    out
}

/// The titles of the text, in order.
pub fn outline(t: &RichText) -> Vec<Heading> {
    let lines = LineIndex::new(&t.text);
    let mut seen: Vec<String> = vec![];
    let mut out = vec![];
    for m in t.marks.iter().filter(|m| m.is_line()) {
        let Markup::Heading(level) = m.kind else { continue };
        let text = t.text[m.start..m.end].trim().to_string();
        let base = match slug(&text) {
            s if s.is_empty() => "section".to_string(),
            s => s,
        };
        let mut slug = base.clone();
        let mut n = 1;
        while seen.contains(&slug) {
            slug = format!("{base}-{n}");
            n += 1;
        }
        seen.push(slug.clone());
        out.push(Heading { level, text, offset: m.start, line: lines.line(m.start), slug });
    }
    out
}

/// The title of the section holding a page's sidebar when exported (see
/// `export`).
pub const SIDEBAR: &str = "@sidebar";
/// The title of the section holding a page's footer when exported (see
/// `export`).
pub const FOOTER: &str = "@footer";
/// The title of the section holding the picture of a page's icon when
/// exported (see `export`).
pub const FAVICON: &str = "@favicon";

/// The text of the paragraph right before a block of code whose text is
/// written as it is when exported (raw HTML, say; see `export`).
pub const RAW: &str = "@raw";

/// The text of a paragraph that keeps the time a document was created off
/// its page when exported (see `export`).
pub const NO_DATE: &str = "@no_date";

/// Whether the text has a paragraph (a plain line) whose text is `text`.
pub fn has_paragraph(t: &RichText, text: &str) -> bool {
    t.lines().any(|(s, e)| t.line_kind(s).is_none() && t.text[s..e].trim() == text)
}

/// A section of the text: a title and what follows it, up to the next title
/// of its level or a higher one (or the end).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Section {
    /// The start of its title's line.
    pub start: usize,
    /// The end of its title's line, where its body starts.
    pub body: usize,
    /// Where it ends: the start of the next title of its level or a higher
    /// one, or the end of the text.
    pub end: usize,
}

/// The first section whose title's text is `title`.
pub fn section(t: &RichText, title: &str) -> Option<Section> {
    let mut headings = t.marks.iter().filter(|m| m.is_line()).filter_map(|m| match m.kind {
        Markup::Heading(level) => Some((level, m.start, m.end)),
        _ => None,
    });
    let (level, start, body) = headings.find(|&(_, s, e)| t.text[s..e].trim() == title)?;
    let end = headings.find(|&(l, _, _)| l <= level).map_or(t.text.len(), |(_, s, _)| s);
    Some(Section { start, body, end })
}

/// The places the text names: its anchors, then the slugs of its titles
/// (an anchor wins over a title of the same name), with their offsets.
pub fn anchors(t: &RichText) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = t.anchors.iter().map(|a| (a.name.get().to_string(), a.offset)).collect();
    for h in outline(t) {
        if !out.iter().any(|(n, _)| *n == h.slug) {
            out.push((h.slug, h.offset));
        }
    }
    out
}

/// Where the anchor `name` is.
pub fn anchor_offset(t: &RichText, name: &str) -> Option<usize> {
    anchors(t).into_iter().find(|(n, _)| n == name).map(|(_, o)| o)
}

/// The checklist items of the text, in order.
pub fn tasks(t: &RichText) -> Vec<Task> {
    let lines = LineIndex::new(&t.text);
    let mut section: Vec<(u8, String)> = vec![];
    let mut out = vec![];
    for m in t.marks.iter().filter(|m| m.is_line()) {
        match m.kind {
            Markup::Heading(level) => {
                section.retain(|(l, _)| *l < level);
                section.push((level, t.text[m.start..m.end].trim().to_string()));
            }
            Markup::Check { indent, done } => out.push(Task {
                text: t.text[m.start..m.end].trim().to_string(),
                done,
                indent,
                offset: m.start,
                line: lines.line(m.start),
                section: section.iter().map(|(_, s)| s.clone()).collect(),
            }),
            _ => {}
        }
    }
    out
}

/// The links of the text, in order.
pub fn links(t: &RichText) -> Vec<Link> {
    let lines = LineIndex::new(&t.text);
    let mut out: Vec<Link> = t
        .marks
        .iter()
        .filter_map(|m| match m.kind {
            Markup::Link(target) if m.start < m.end => Some(Link {
                text: t.text[m.start..m.end].to_string(),
                target: target.get().trim().to_string(),
                offset: m.start,
                line: lines.line(m.start),
            }),
            _ => None,
        })
        .collect();
    out.sort_by_key(|l| l.offset);
    out
}

/// The blocks of code of the text, in order.
pub fn code_blocks(t: &RichText) -> Vec<CodeBlock> {
    let lines = LineIndex::new(&t.text);
    let mut out: Vec<CodeBlock> = vec![];
    // The end and the markup of the line of code before.
    let mut prev: Option<(usize, Markup)> = None;
    for m in t.marks.iter().filter(|m| m.is_line()) {
        let Markup::Pre { lang, tangle } = m.kind else {
            prev = None;
            continue;
        };
        let line = &t.text[m.start..m.end];
        match out.last_mut() {
            Some(b) if prev.is_some_and(|(e, k)| e + 1 == m.start && k == m.kind) => {
                b.text.push('\n');
                b.text.push_str(line);
                b.lines += 1;
            }
            _ => out.push(CodeBlock {
                lang: lang.get().to_string(),
                tangle: tangle.get().to_string(),
                text: line.to_string(),
                line: lines.line(m.start),
                lines: 1,
            }),
        }
        prev = Some((m.end, m.kind));
    }
    out
}

/// How many words the text has (code not counted).
pub fn words(t: &RichText) -> usize {
    let lines: Vec<(usize, usize)> = t.lines().collect();
    lines
        .iter()
        .filter(|(s, _)| !t.line_kind(*s).is_some_and(Markup::is_code))
        .map(|&(s, e)| t.text[s..e].split_whitespace().count())
        .sum()
}

/// Counts of what the text holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub words: usize,
    pub headings: usize,
    pub tasks: usize,
    pub done: usize,
    pub links: usize,
    pub code_blocks: usize,
}

pub fn summary(t: &RichText) -> Summary {
    let tasks = tasks(t);
    Summary {
        words: words(t),
        headings: outline(t).len(),
        done: tasks.iter().filter(|x| x.done).count(),
        tasks: tasks.len(),
        links: links(t).len(),
        code_blocks: code_blocks(t).len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slug("Next steps"), "next-steps");
        assert_eq!(slug("  Ações & Ideias!  "), "ações-ideias");
        assert_eq!(slug("It's done"), "its-done");
        assert_eq!(slug("--"), "");
    }

    #[test]
    fn lines_and_columns() {
        let text = "ab\nçd\n";
        let l = LineIndex::new(text);
        assert_eq!(l.line(0), 1);
        assert_eq!(l.line(3), 2);
        assert_eq!(l.line_col(text, 5), (2, 2));
        assert_eq!(l.offset(text, 2, Some(2)), Some(5));
        assert_eq!(l.offset(text, 2, Some(9)), Some(6));
        assert_eq!(l.offset(text, 3, None), Some(7));
        assert_eq!(l.offset(text, 4, None), None);
    }
}
