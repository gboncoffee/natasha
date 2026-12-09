//! Formatting written as markup in the text of a document.

use std::sync::{Arc, Mutex};

/// A short string (a link target, a language, an anchor name), interned:
/// equal strings are the same value, so that markup stays a plain value.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name(u32);

static NAMES: Mutex<Vec<Arc<str>>> = Mutex::new(Vec::new());

impl Name {
    pub fn new(s: &str) -> Name {
        let mut all = NAMES.lock().unwrap();
        match all.iter().position(|t| &**t == s) {
            Some(i) => Name(i as u32),
            None => {
                all.push(s.into());
                Name(all.len() as u32 - 1)
            }
        }
    }

    pub fn get(self) -> Arc<str> {
        NAMES.lock().unwrap()[self.0 as usize].clone()
    }
}

impl std::fmt::Debug for Name {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", &*self.get())
    }
}

impl std::fmt::Display for Name {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.get())
    }
}

/// Formatting of a range of the text. `Bold`, `Italic`, `Code`, `Link` and
/// `Image` are spans inside a line; the others make a whole line (its
/// content, without the line break).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Markup {
    /// `*...*`.
    Bold,
    /// `/.../`.
    Italic,
    /// `` `...` ``: code in the text, verbatim (no other span inside it).
    Code,
    /// `[...](target)`: a link to a place (see `docs::Target`).
    Link(Name),
    /// `![...](path)`: an image, the picture in the file at a path
    /// (relative to the document's directory; see `docs::image_path`), with
    /// its tags (see `tags`; empty: none); its text describes it, plain (no
    /// other span inside it).
    Image(Name, Name),
    /// `#`, `##`, ... (level 1 to 6) at the start of a line; with its tags
    /// (see `tags`), separated by spaces (empty: none).
    Heading(u8, Name),
    /// `- ` at the start of a line, after `indent` levels of two spaces.
    Bullet { indent: u8 },
    /// `n. ` at the start of a line.
    Numbered { indent: u8, n: u32 },
    /// `- [ ] ` or `- [X] ` at the start of a line.
    Check { indent: u8, done: bool },
    /// A line of a block of code, verbatim, in a language, written to a
    /// file when tangled (see `tangle`), with its tags (see `tags`); each
    /// empty when not given. Consecutive lines of the same language, file
    /// and tags are one block.
    Pre { lang: Name, tangle: Name, tags: Name },
    /// A line of a verse: text broken in lines as written, each on the
    /// left; `quote`: in a quote (see `Quote`). Consecutive lines (with the
    /// same `quote`) are one verse.
    Verse { quote: bool },
    /// A line of a quote: a paragraph, quoted. Consecutive lines in a quote
    /// (`Quote`, or a verse with `quote`) are one quote, of paragraphs and
    /// verses.
    Quote,
}

impl Markup {
    /// Whether it makes a whole line (rather than a span of text).
    pub fn is_line(self) -> bool {
        !matches!(self, Markup::Bold | Markup::Italic | Markup::Code | Markup::Link(_) | Markup::Image(..))
    }

    /// Whether its text is code (verbatim: no markup inside it).
    pub fn is_code(self) -> bool {
        matches!(self, Markup::Code | Markup::Pre { .. })
    }

    /// Whether its lines make a block of several lines (a block of code, a
    /// verse, a quote): a line break goes on in it, empty lines too.
    pub fn is_block(self) -> bool {
        matches!(self, Markup::Pre { .. } | Markup::Verse { .. } | Markup::Quote)
    }

    /// Whether it makes a line of a verse (in a quote or not).
    pub fn is_verse(self) -> bool {
        matches!(self, Markup::Verse { .. })
    }

    /// Whether it makes a line of a quote (a paragraph of it, or a line of
    /// a verse in it).
    pub fn in_quote(self) -> bool {
        matches!(self, Markup::Quote | Markup::Verse { quote: true })
    }

    /// What its line is once its own formatting is removed: a line of a
    /// verse in a quote is a paragraph of the quote; any other, a plain
    /// line.
    pub fn outer(self) -> Option<Markup> {
        matches!(self, Markup::Verse { quote: true }).then_some(Markup::Quote)
    }


    /// Its tags: those of a title, a block of code or an image (see
    /// `tags`); `None` for markup that has none.
    pub fn tags(self) -> Option<Name> {
        match self {
            Markup::Heading(_, tags) | Markup::Pre { tags, .. } | Markup::Image(_, tags) => Some(tags),
            _ => None,
        }
    }

    /// The same markup with the tags `tags` (when it can have tags).
    pub fn with_tags(self, tags: Name) -> Markup {
        match self {
            Markup::Heading(l, _) => Markup::Heading(l, tags),
            Markup::Image(src, _) => Markup::Image(src, tags),
            Markup::Pre { lang, tangle, .. } => Markup::Pre { lang, tangle, tags },
            m => m,
        }
    }

    /// Whether it makes a line of a list.
    pub fn is_list(self) -> bool {
        matches!(self, Markup::Bullet { .. } | Markup::Numbered { .. } | Markup::Check { .. })
    }

    /// The marker that opens a span (`*`, `/`, `` ` ``, `[`, `![`), or what starts a line.
    pub fn marker(self) -> String {
        let pad = |indent: u8| "  ".repeat(indent as usize);
        match self {
            Markup::Bold => "*".into(),
            Markup::Italic => "/".into(),
            Markup::Code => "`".into(),
            Markup::Link(_) => "[".into(),
            Markup::Image(..) => "![".into(),
            Markup::Heading(l, _) => format!("{} ", "#".repeat(l.clamp(1, 6) as usize)),
            Markup::Bullet { indent } => format!("{}- ", pad(indent)),
            Markup::Numbered { indent, n } => format!("{}{n}. ", pad(indent)),
            Markup::Check { indent, done } => format!("{}- [{}] ", pad(indent), if done { 'X' } else { ' ' }),
            Markup::Pre { .. } | Markup::Verse { .. } | Markup::Quote => String::new(),
        }
    }

    /// The marker that closes a span (`*`, `/`, `` ` ``, `](target)`, `](path)`).
    pub fn close_marker(self) -> String {
        match self {
            Markup::Link(t) | Markup::Image(t, _) => format!("]({t})"),
            other => other.marker(),
        }
    }
}
