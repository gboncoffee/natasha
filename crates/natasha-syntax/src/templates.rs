//! Templates: what a word typed in code expands to (`if` to `if cond {
//! body }`), with holes to fill, in the languages that have them (see
//! `langs`).
//!
//! A template's body is its text with:
//!
//! * `${name}`, a hole: `name` is its text until it is filled;
//! * `${=name}`, the hole what is wrapped in the template goes into (when it
//!   has none, the first hole);
//! * a tab, a level of indentation (as the file of the code says);
//! * a line break, which keeps the indentation of the line the template is
//!   expanded on.

use std::ops::Range;

use crate::{Lang, langs};

/// What a word expands to in code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Template {
    /// The word (`if`).
    pub name: &'static str,
    /// What it makes, in short (`if cond { … }`).
    pub doc: &'static str,
    pub body: &'static str,
}

/// A template expanded: its text, and its holes in it (byte ranges, with
/// their names, which are their texts).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expanded {
    pub text: String,
    pub holes: Vec<(Range<usize>, &'static str)>,
    /// Where what was wrapped went, if anything was.
    pub wrapped: Option<Range<usize>>,
}

/// The templates of a language (none, for most).
pub fn templates(lang: Lang) -> &'static [Template] {
    langs::semantics(lang).map_or(&[], |s| s.templates)
}

/// `text` moved from one indentation to another: its lines after the
/// first, which start with `from`, start with `to` instead (empty ones
/// stay empty; one indented less loses what indentation it has).
pub fn rebase(text: &str, from: &str, to: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
            if !line.trim().is_empty() {
                out.push_str(to);
                out.push_str(line.strip_prefix(from).unwrap_or_else(|| line.trim_start_matches([' ', '\t'])));
            }
        } else {
            out.push_str(line);
        }
    }
    out
}

/// The pieces of a template's body: text, and holes (their names, and
/// whether they take what is wrapped).
enum Piece<'a> {
    Text(&'a str),
    Hole(&'a str, bool),
}

fn pieces(body: &str) -> Result<Vec<Piece<'_>>, String> {
    let mut out = vec![];
    let mut rest = body;
    while let Some(i) = rest.find("${") {
        if i > 0 {
            out.push(Piece::Text(&rest[..i]));
        }
        let after = &rest[i + 2..];
        let end = after.find('}').ok_or_else(|| format!("a hole not closed in {body:?}"))?;
        let (name, wrap) = match after[..end].strip_prefix('=') {
            Some(n) => (n, true),
            None => (&after[..end], false),
        };
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            return Err(format!("a hole without a name of a word in {body:?}"));
        }
        out.push(Piece::Hole(name, wrap));
        rest = &after[end + 1..];
    }
    if !rest.is_empty() {
        out.push(Piece::Text(rest));
    }
    if out.iter().filter(|p| matches!(p, Piece::Hole(_, true))).count() > 1 {
        return Err(format!("more than one hole for what is wrapped in {body:?}"));
    }
    Ok(out)
}

impl Template {
    /// Whether its body is well written (why not, when it is not).
    pub fn check(&self) -> Result<(), String> {
        pieces(self.body).map(|_| ())
    }

    /// Its text, a level of indentation being `unit` and its lines after
    /// the first indented with `indent` (that of the line it is expanded
    /// on). `wrapped`: text to put in its hole for it (see the module's
    /// documentation), and the indentation of the line it was on, which
    /// its lines after the first are moved from.
    pub fn expand(&self, unit: &str, indent: &str, wrapped: Option<(&str, &str)>) -> Expanded {
        let pieces: &[Piece<'static>] = &pieces(self.body).unwrap_or_default();
        let target = pieces
            .iter()
            .position(|p| matches!(p, Piece::Hole(_, true)))
            .or_else(|| pieces.iter().position(|p| matches!(p, Piece::Hole(..))));
        let mut out = Expanded { text: String::new(), holes: vec![], wrapped: None };
        for (i, p) in pieces.iter().enumerate() {
            match *p {
                Piece::Text(t) => {
                    for c in t.chars() {
                        match c {
                            '\n' => {
                                out.text.push('\n');
                                out.text.push_str(indent);
                            }
                            '\t' => out.text.push_str(unit),
                            c => out.text.push(c),
                        }
                    }
                }
                Piece::Hole(name, _) => {
                    let start = out.text.len();
                    match wrapped.filter(|_| Some(i) == target) {
                        Some((w, from)) => {
                            let here = crate::tree::indentation(&out.text, start).to_string();
                            out.text.push_str(&rebase(w, from, &here));
                            out.wrapped = Some(start..out.text.len());
                        }
                        None => {
                            out.text.push_str(name);
                            out.holes.push((start..out.text.len(), name));
                        }
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IF: Template = Template { name: "if", doc: "", body: "if ${cond} {\n\t${=body}\n}" };

    #[test]
    fn expanded_with_its_holes() {
        let e = IF.expand("    ", "  ", None);
        assert_eq!(e.text, "if cond {\n      body\n  }");
        assert_eq!(e.holes, vec![(3..7, "cond"), (16..20, "body")]);
        assert_eq!(e.wrapped, None);
    }

    #[test]
    fn wrapping_fills_its_hole_moving_the_lines() {
        let e = IF.expand("    ", "", Some(("a();\n    b();\n\n    c();", "    ")));
        assert_eq!(e.text, "if cond {\n    a();\n    b();\n\n    c();\n}");
        assert_eq!(e.holes, vec![(3..7, "cond")]);
        assert_eq!(e.wrapped.map(|r| &e.text[r]), Some("a();\n    b();\n\n    c();"));
        // Without a hole for it, the first.
        let t = Template { name: "some", doc: "", body: "Some(${value})" };
        assert_eq!(t.expand("", "", Some(("x", ""))).text, "Some(x)");
    }

    #[test]
    fn bodies_are_checked() {
        assert!(IF.check().is_ok());
        assert!(Template { name: "x", doc: "", body: "${a" }.check().is_err());
        assert!(Template { name: "x", doc: "", body: "${=a} ${=b}" }.check().is_err());
        assert!(Template { name: "x", doc: "", body: "${}" }.check().is_err());
    }

    #[test]
    fn every_template_is_well_written() {
        for lang in Lang::all() {
            let ts = templates(lang);
            for (i, t) in ts.iter().enumerate() {
                assert!(t.check().is_ok(), "{}: {}: {:?}", lang.name(), t.name, t.check());
                assert!(!ts[..i].iter().any(|u| u.name == t.name), "{}: {} twice", lang.name(), t.name);
                assert!(t.name.chars().all(|c| c.is_alphanumeric() || c == '_'), "{}: {}", lang.name(), t.name);
            }
        }
        for lang in [Lang::Rust, Lang::Go, Lang::C, Lang::SystemVerilog] {
            assert!(!templates(lang).is_empty(), "{}", lang.name());
        }
    }
}
