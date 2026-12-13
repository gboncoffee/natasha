//! Folds: a title holds its section (the lines after it, up to the next
//! title of its level or a higher one), a list item the items nested in it
//! (the items after it set in further), and the first line of a block of
//! code the block's other lines. While the line is *folded*, what it holds
//! is hidden.
//!
//! Whether a line is folded is the document's: its mark says so
//! (`Mark::folded`), written as `folded` on its tag (`<h2 folded>`,
//! `<li folded>`, `<pre folded>`).

use crate::Markup;
use crate::text::RichText;

/// A line that holds others, which it can fold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fold {
    /// Where the line starts.
    pub line: usize,
    /// What it holds: bytes `from..to` of the text, from the line break
    /// ending the line to the end of the last line held (before its line
    /// break).
    pub from: usize,
    pub to: usize,
    /// Its lines are those of a block of code (the place after the block
    /// is not held: it shows after the line).
    pub block: bool,
    pub folded: bool,
}

impl Fold {
    /// Whether it hides a place of the text, folded: one of the lines it
    /// holds (the place after a block of code, at `to`, when `after`, is
    /// the block's own and shows).
    pub fn hides(&self, offset: usize, after: bool) -> bool {
        self.folded && self.from < offset && (offset < self.to || (offset == self.to && !(after && self.block)))
    }
}

/// The lines of a text that hold others, in order (see the module's
/// documentation): folded or not.
pub fn all(t: &RichText) -> Vec<Fold> {
    let lines: Vec<(usize, usize, Option<Markup>, bool)> = t
        .lines()
        .map(|(s, e)| match t.line_mark(s) {
            Some(i) => (s, e, Some(t.marks[i].kind), t.marks[i].folded),
            None => (s, e, None, false),
        })
        .collect();
    let mut out = vec![];
    for (k, &(start, end, kind, folded)) in lines.iter().enumerate() {
        let Some(kind) = kind else { continue };
        // Whether line `j`, after this one, is held by it.
        let held: Box<dyn Fn(&(usize, usize, Option<Markup>, bool)) -> bool> = match kind {
            Markup::Heading(level, _) => Box::new(move |l| !matches!(l.2, Some(Markup::Heading(n, _)) if n <= level)),
            Markup::Bullet { indent } | Markup::Numbered { indent, .. } | Markup::Check { indent, .. } => {
                Box::new(move |l| l.2.is_some_and(|m| m.is_list() && list_indent(m) > indent))
            }
            // The first line of a block of code holds the others.
            Markup::Pre { .. } if k == 0 || lines[k - 1].2 != Some(kind) => Box::new(move |l| l.2 == Some(kind)),
            _ => continue,
        };
        let n = lines[k + 1..].iter().take_while(|l| held(l)).count();
        if n > 0 {
            let to = lines[k + n].1;
            out.push(Fold { line: start, from: end, to, block: matches!(kind, Markup::Pre { .. }), folded });
        }
    }
    out
}

/// The folds of a text that are folded and show (in no other folded one).
pub fn folded(t: &RichText) -> Vec<Fold> {
    let mut out: Vec<Fold> = vec![];
    for f in all(t).into_iter().filter(|f| f.folded) {
        if out.last().is_none_or(|o| f.line > o.to) {
            out.push(f);
        }
    }
    out
}

fn list_indent(m: Markup) -> u8 {
    match m {
        Markup::Bullet { indent } | Markup::Numbered { indent, .. } | Markup::Check { indent, .. } => indent,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::parse;

    fn folds(src: &str) -> Vec<(String, String)> {
        let t = parse(src).unwrap();
        all(&t).into_iter().map(|f| (t.text[f.line..f.from].to_string(), t.text[f.from..f.to].to_string())).collect()
    }

    #[test]
    fn titles_items_and_blocks_hold_what_is_under_them() {
        let src = "<h1>A</h1>\nintro\n<h2>B</h2>\nbody\n<ul>\n<li>x\n  <ul>\n  <li>y</li>\n  </ul>\n</li>\n<li>z</li>\n</ul>\n<pre>\n1\n2\n</pre>\n<h2>C</h2>\n<h1>D</h1>";
        let got = folds(src);
        let want = [
            ("A", "\nintro\nB\nbody\nx\ny\nz\n1\n2\nC"),
            ("B", "\nbody\nx\ny\nz\n1\n2"),
            ("x", "\ny"),
            ("1", "\n2"),
        ];
        assert_eq!(got.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect::<Vec<_>>(), want);
        // Nothing held, no fold: an item without nested ones, a block of one
        // line, a title right before another of its level.
        assert!(folds("<ul>\n<li>a</li>\n</ul>\n<pre>\nx\n</pre>\n<h2>T</h2>\n<h1>U</h1>").is_empty());
    }

    #[test]
    fn folded_lines_are_written_so() {
        let src = "<h1 folded>A</h1>\nintro\n<ul>\n<li folded>x\n  <ul>\n  <li>y</li>\n  </ul>\n</li>\n</ul>\n<pre lang=\"sh\" folded>\n1\n2\n</pre>\n";
        let t = parse(src).unwrap();
        assert_eq!(crate::format::print(&t), src);
        let f = folded(&t);
        assert_eq!(f.len(), 1, "those inside a folded one do not show");
        assert!(all(&t).iter().all(|f| f.folded));
        // Placed after the block, it shows; in it, not.
        let block = all(&t)[2];
        assert!(block.hides(block.to, false) && !block.hides(block.to, true) && !block.hides(block.from, false));
        // A line holding nothing is not written folded.
        assert_eq!(crate::format::print(&parse("<h1 folded>A</h1>").unwrap()), "<h1>A</h1>");
    }
}
