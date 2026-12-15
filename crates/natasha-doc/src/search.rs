//! Searching: a query (text as typed, or a regular expression; matching
//! case or not; whole words or not) found in a text, and in many files at
//! once.
//!
//! What a document says is searched, its text (`RichText::text`), not its
//! markup: a match is where the document shows it, and its line is a line of
//! the text, as links count them (`notes@12`). The scansion of a verse
//! (`verse::SEPARATOR`, `verse::STRESS`) is not in the way: `armas` is found
//! in `ar‧mas`.
//!
//! The files searched (a [`Scope`]) are the documents known, those of
//! `~/nat` and those linked to from them (see `index::documents`), or a
//! directory and the directories in it: its documents and its files of text,
//! but for what is hidden or ignored (`.gitignore`, as `git` and `rg` do).

use std::ops::Range;
use std::path::{Path, PathBuf};

use regex::{Regex, RegexBuilder};

use crate::files::{self, Kind, Stamp};
use crate::semantics::LineIndex;
use crate::verse::{SEPARATOR, STRESS};
use crate::{Document, docs, index};

/// What is searched for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Query {
    pub text: String,
    /// Capitals and small letters are told apart (`Aa`).
    pub case: bool,
    /// Only whole words match (`ab`).
    pub word: bool,
    /// The text is a regular expression (`.*`), as the `regex` crate reads
    /// it; a replacement names its groups (`$1`, `${name}`).
    pub regex: bool,
}

impl Query {
    pub fn new(text: impl Into<String>) -> Query {
        Query { text: text.into(), ..Query::default() }
    }

    /// What finds it, or why the query does not read (a regular expression
    /// that is not one). An empty query finds nothing.
    pub fn matcher(&self) -> Result<Matcher, String> {
        let pattern = if self.regex { self.text.clone() } else { regex::escape(&self.text) };
        let re = RegexBuilder::new(&pattern).case_insensitive(!self.case).multi_line(true).build().map_err(|e| match e {
            regex::Error::Syntax(s) => s.lines().last().unwrap_or("not a regular expression").trim_start_matches("error: ").to_string(),
            e => e.to_string(),
        })?;
        Ok(Matcher { re, word: self.word, regex: self.regex, empty: self.text.is_empty() })
    }

    /// The query as said to people: `“foo”`, with what is not by default
    /// (`“fo+” (regex, case, words)`).
    pub fn describe(&self) -> String {
        let options: Vec<&str> = [(self.regex, "regex"), (self.case, "case"), (self.word, "words")].into_iter().filter(|o| o.0).map(|o| o.1).collect();
        if options.is_empty() { format!("\u{201C}{}\u{201D}", self.text) } else { format!("\u{201C}{}\u{201D} ({})", self.text, options.join(", ")) }
    }
}

/// Finds a [`Query`] in texts.
#[derive(Clone, Debug)]
pub struct Matcher {
    re: Regex,
    word: bool,
    regex: bool,
    empty: bool,
}

impl Matcher {
    /// The places of a text the query matches (byte ranges, in order, none
    /// empty).
    pub fn find_all(&self, text: &str) -> Vec<Range<usize>> {
        self.found(text, None).into_iter().map(|(r, _)| r).collect()
    }

    /// The places of a text the query matches, each with what replaces it:
    /// `template`, its groups (`$1`, `${name}`) filled in when the query is a
    /// regular expression.
    pub fn replace_all(&self, text: &str, template: &str) -> Vec<(Range<usize>, String)> {
        self.found(text, Some(template))
    }

    /// What replaces the match at `range` of `text` (one of [`find_all`]'s).
    ///
    /// [`find_all`]: Matcher::find_all
    pub fn replacement(&self, text: &str, range: Range<usize>, template: &str) -> String {
        if !self.regex {
            return template.to_string();
        }
        self.replace_all(text, template).into_iter().find(|(r, _)| *r == range).map_or_else(|| template.to_string(), |(_, s)| s)
    }

    fn found(&self, text: &str, template: Option<&str>) -> Vec<(Range<usize>, String)> {
        if self.empty {
            return vec![];
        }
        // The scansion of verses aside: matched without it, then placed in
        // the text.
        let stripped = stripped(text);
        let (hay, map) = match &stripped {
            Some((s, m)) => (s.as_str(), Some(m)),
            None => (text, None),
        };
        let place = |r: Range<usize>| match map {
            Some(map) => map[r.start]..map[r.end - 1] + 1,
            None => r,
        };
        let mut out = vec![];
        match template {
            Some(t) if self.regex => {
                for caps in self.re.captures_iter(hay) {
                    let m = caps.get(0).expect("the whole match");
                    if m.is_empty() || (self.word && !whole_word(hay, m.range())) {
                        continue;
                    }
                    let mut with = String::new();
                    caps.expand(t, &mut with);
                    out.push((place(m.range()), with));
                }
            }
            _ => {
                for m in self.re.find_iter(hay) {
                    if m.is_empty() || (self.word && !whole_word(hay, m.range())) {
                        continue;
                    }
                    out.push((place(m.range()), template.unwrap_or("").to_string()));
                }
            }
        }
        out
    }
}

/// Whether bytes `r` of `text` are whole words: no letter, digit nor `_`
/// right before nor right after them.
fn whole_word(text: &str, r: Range<usize>) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    !text[..r.start].chars().next_back().is_some_and(word) && !text[r.end..].chars().next().is_some_and(word)
}

/// A text without the scansion of its verses, and where each of its bytes
/// is in the text (one more: its end); `None` when it has none.
fn stripped(text: &str) -> Option<(String, Vec<usize>)> {
    if !text.contains([SEPARATOR, STRESS]) {
        return None;
    }
    let mut s = String::with_capacity(text.len());
    let mut map = Vec::with_capacity(text.len() + 1);
    for (i, c) in text.char_indices() {
        if c == SEPARATOR || c == STRESS {
            continue;
        }
        map.extend(i..i + c.len_utf8());
        s.push(c);
    }
    map.push(text.len());
    Some((s, map))
}

/// The files a search goes through.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    /// The documents known: those of `~/nat` (its subdirectories too) and
    /// those outside it linked to from them (see `index::documents`).
    Documents,
    /// A directory and those in it: its documents and its files of text, but
    /// for those hidden or ignored.
    Directory(PathBuf),
}

impl Scope {
    /// Where a window searches: the documents known, for a file in `~/nat`
    /// (or a document with no file yet), else the directory of its file (a
    /// directory listed, itself).
    pub fn of(path: Option<&Path>, is_dir: bool) -> Scope {
        let Some(path) = path else { return Scope::Documents };
        let dir = if is_dir { path.to_path_buf() } else { path.parent().map_or_else(|| PathBuf::from("."), Path::to_path_buf) };
        if index::inside(&docs::docs_dir(), &dir) { Scope::Documents } else { Scope::Directory(files::normalize(&dir)) }
    }

    /// As said to people: `~/nat`, `~/src/calc`.
    pub fn describe(&self) -> String {
        match self {
            Scope::Documents => "~/nat".into(),
            Scope::Directory(d) => docs::short_name(d),
        }
    }

    /// The files it holds, in the order of their paths.
    pub fn files(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = match self {
            Scope::Documents => {
                let mut seen = std::collections::HashSet::new();
                index::documents(None, None).into_iter().filter(|p| p.is_file() && seen.insert(files::normalize(p))).collect()
            }
            Scope::Directory(dir) => ignore::WalkBuilder::new(dir)
                .require_git(false)
                .build()
                .flatten()
                .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
                .map(ignore::DirEntry::into_path)
                .collect(),
        };
        out.sort();
        out
    }
}

/// The text of a file as it is searched, and whether it is a document:
/// a document's text (not its markup); a file of text's, without a byte
/// order mark and with its lines ended by `\n` (as it is edited). `None`
/// for anything else, or what does not read.
pub fn text_of(path: &Path) -> Option<(String, bool)> {
    match files::kind(path) {
        Kind::Document => Document::open(path).ok().map(|d| (d.text.text, true)),
        Kind::Text if std::fs::metadata(path).is_ok_and(|m| m.len() <= MAX_FILE) => {
            let text = files::read_text(path).ok()?;
            let text = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
            Some((text.replace("\r\n", "\n"), false))
        }
        _ => None,
    }
}

/// The largest file of text searched (bytes).
pub const MAX_FILE: u64 = 2 << 20;

/// How many lines a search finds at most (a window of more is slow to edit).
pub const LIMIT: usize = 1000;

/// A line where the query matches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// Its number, from 1.
    pub line: usize,
    /// Its text.
    pub text: String,
    /// Where the query matches in it (bytes of `text`; a match going on
    /// past the line, up to its end).
    pub matches: Vec<Range<usize>>,
}

/// The lines of a file where the query matches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileHits {
    pub path: PathBuf,
    /// Whether it is a document (its text searched, not its markup).
    pub document: bool,
    /// The file when it was searched.
    pub stamp: Option<Stamp>,
    pub lines: Vec<Hit>,
}

/// What a search found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub files: Vec<FileHits>,
    /// How many files were searched.
    pub searched: usize,
    /// Whether it stopped at its limit of lines.
    pub truncated: bool,
}

impl Found {
    pub fn lines(&self) -> usize {
        self.files.iter().map(|f| f.lines.len()).sum()
    }
}

/// The lines of a text where `m` matches, in order.
pub fn hits(m: &Matcher, text: &str) -> Vec<Hit> {
    let index = LineIndex::new(text);
    let mut out: Vec<Hit> = vec![];
    for r in m.find_all(text) {
        let line = index.line(r.start);
        let start = index.offset(text, line, None).unwrap_or(0);
        let end = text[start..].find('\n').map_or(text.len(), |k| start + k);
        let local = r.start - start..r.end.min(end).max(r.start) - start;
        match out.last_mut() {
            Some(h) if h.line == line => h.matches.push(local),
            _ => out.push(Hit { line, text: text[start..end].to_string(), matches: vec![local] }),
        }
    }
    out
}

/// Searches the files of a scope, up to `limit` lines.
pub fn search(scope: &Scope, m: &Matcher, limit: usize) -> Found {
    let mut found = Found::default();
    for path in scope.files() {
        let Some((text, document)) = text_of(&path) else { continue };
        found.searched += 1;
        let mut lines = hits(m, &text);
        if lines.is_empty() {
            continue;
        }
        let room = limit.saturating_sub(found.lines());
        if lines.len() > room {
            lines.truncate(room);
            found.truncated = true;
        }
        if !lines.is_empty() {
            found.files.push(FileHits { stamp: Stamp::of(&path), path, document, lines });
        }
        if found.truncated {
            break;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(text: &str) -> Query {
        Query::new(text)
    }

    #[test]
    fn plain_queries_match_as_typed_without_case() {
        let m = q("a.b").matcher().unwrap();
        assert_eq!(m.find_all("A.B axb a.b"), vec![0..3, 8..11]);
        let m = Query { case: true, ..q("Foo") }.matcher().unwrap();
        assert_eq!(m.find_all("foo Foo"), vec![4..7]);
        assert!(q("").matcher().unwrap().find_all("abc").is_empty());
    }

    #[test]
    fn whole_words_have_no_letters_around() {
        let m = Query { word: true, ..q("cat") }.matcher().unwrap();
        assert_eq!(m.find_all("cat concat cat_ (cat) gato"), vec![0..3, 17..20]);
    }

    #[test]
    fn regular_expressions_fill_replacements_with_their_groups() {
        let m = Query { regex: true, ..q(r"(\w+)@(\w+)") }.matcher().unwrap();
        assert_eq!(m.replace_all("a@b, c@d", "$2@$1"), vec![(0..3, "b@a".to_string()), (5..8, "d@c".to_string())]);
        assert_eq!(m.replacement("a@b, c@d", 5..8, "${2}"), "d");
        let m = q("$1").matcher().unwrap();
        assert_eq!(m.replace_all("x $1", "$0"), vec![(2..4, "$0".to_string())]);
        assert!(Query { regex: true, ..q("(") }.matcher().is_err());
        let m = Query { regex: true, ..q("^b") }.matcher().unwrap();
        assert_eq!(m.find_all("a\nb"), vec![2..3]);
    }

    #[test]
    fn the_scansion_of_verses_is_not_in_the_way() {
        let text = "\u{02C8}As\u{2027}\u{02C8} ar\u{2027}mas";
        let m = q("armas").matcher().unwrap();
        let found = m.find_all(text);
        assert_eq!(found.len(), 1);
        assert_eq!(&text[found[0].clone()], "ar\u{2027}mas");
    }

    #[test]
    fn hits_are_lines() {
        let m = q("o").matcher().unwrap();
        let h = hits(&m, "foo\nbar\nbaz o");
        assert_eq!(h, vec![Hit { line: 1, text: "foo".into(), matches: vec![1..2, 2..3] }, Hit { line: 3, text: "baz o".into(), matches: vec![4..5] }]);
    }
}
