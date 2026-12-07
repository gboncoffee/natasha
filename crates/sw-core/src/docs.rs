//! The user's documents, all in `~/sw`. The program always starts at
//! `~/sw/first.sw` (called `first`); an *anonymous* document is named after the time
//! it was created (`~/sw/20261206-143005.sw`) until it is given a name
//! (`~/sw/notes.sw`, called `notes`).
//!
//! A *link target* names a document and a place in it:
//!
//! * `notes`: the start of `notes`;
//! * `notes#ideas`: the anchor `ideas` (`anchor("ideas")`) of `notes`;
//! * `notes@3`: its cell 3 (counting from 0: a block's code or a text);
//! * `notes@3.120`: character 120 of the text of its cell 3.
//!
//! Without a document (`#ideas`, `@3.5`) it is the document of the link.
//! Paths (`./x`, `/a/b.sw`, `~/x.sw`) name documents too.

use std::path::{Path, PathBuf};

use crate::files;

/// The directory documents live in: `$SW_HOME` when set, otherwise `$HOME`.
pub fn home() -> PathBuf {
    std::env::var_os("SW_HOME")
        .or_else(|| std::env::var_os("HOME"))
        .map_or_else(|| PathBuf::from("."), PathBuf::from)
}

/// The document the program starts at, `first`.
pub fn first() -> PathBuf {
    docs_dir().join("first.sw")
}

/// Where the documents live.
pub fn docs_dir() -> PathBuf {
    home().join("sw")
}

/// The current local time, as written in metadata (RFC 3339, to the second).
pub fn now() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

/// A time of metadata, shorter, for people (`2026-12-06 14:30`).
pub fn short_time(t: &str) -> String {
    match chrono::DateTime::parse_from_rfc3339(t) {
        Ok(d) => d.format("%Y-%m-%d %H:%M").to_string(),
        Err(_) => t.to_string(),
    }
}

/// A new name for an anonymous document: the current time, in `~/sw`
/// (never one given before, even if not saved yet).
pub fn anonymous_name() -> PathBuf {
    static GIVEN: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(vec![]);
    let mut given = GIVEN.lock().unwrap();
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let dir = docs_dir();
    let mut path = dir.join(format!("{stamp}.sw"));
    let mut n = 2;
    while files::exists(&path) || given.contains(&path) {
        path = dir.join(format!("{stamp}-{n}.sw"));
        n += 1;
    }
    given.push(path.clone());
    path
}

/// Whether `name` (as written in a link) is a path rather than a name of a
/// document of `~/sw`.
fn is_path(name: &str) -> bool {
    name.starts_with('/') || name.starts_with("./") || name.starts_with("../") || name.starts_with("~/")
}

/// The file of a document named `name`: a plain name is in `~/sw` (`.sw` added), a path is resolved against `base` (the
/// directory of the document naming it).
pub fn doc_path(name: &str, base: Option<&Path>) -> PathBuf {
    if let Some(rest) = name.strip_prefix("~/") {
        return home().join(rest);
    }
    if is_path(name) {
        return files::resolve(base, name);
    }
    let file = if name.ends_with(".sw") { name.to_string() } else { format!("{name}.sw") };
    docs_dir().join(file)
}

/// The file of the document `name` that `open_document` opens: paths are
/// `doc_path`'s, relative ones against `cwd` (`.sw` added to a path
/// without an extension); a plain name (`notes`, `projects/today`) is looked
/// for in `~/sw`, then in `cwd` (the working directory), then in the library
/// directory (`std/list`), and found in none it is a new document of `~/sw`.
pub fn find_document(name: &str, cwd: Option<&Path>) -> PathBuf {
    let own = doc_path(name, cwd);
    if name.starts_with("~/") || is_path(name) {
        // As `import` does, `.sw` is added when the name does not end with it
        // (`./notes/today` is `./notes/today.sw`), unless it names a file.
        if own.extension().is_some() || files::exists(&own) {
            return own;
        }
        let mut sw = own.into_os_string();
        sw.push(".sw");
        return sw.into();
    }
    let file = if name.ends_with(".sw") { name.to_string() } else { format!("{name}.sw") };
    let here = cwd.map(|d| files::resolve(Some(d), &file));
    let lib = crate::module::lib_dir().join(&file);
    [Some(own.clone()), here, Some(lib)].into_iter().flatten().find(|p| files::exists(p)).unwrap_or(own)
}

/// How a document's file is named in links and shown: a name of `~/sw`
/// (`notes`, `first`), or its path.
pub fn short_name(path: &Path) -> String {
    let dir = docs_dir();
    let rel = path.strip_prefix(&dir).ok().map(Path::to_path_buf).or_else(|| {
        let canon = std::fs::canonicalize(path).ok()?;
        canon.strip_prefix(std::fs::canonicalize(&dir).ok()?).ok().map(Path::to_path_buf)
    });
    match rel.and_then(|r| r.to_str().map(str::to_string)) {
        Some(r) => r.strip_suffix(".sw").unwrap_or(&r).to_string(),
        None => path.display().to_string(),
    }
}

/// Whether a document's file is one of `~/sw` (anonymous or named).
pub fn in_docs_dir(path: &Path) -> bool {
    !is_path(&short_name(path))
}

/// A place in a document.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Location {
    Start,
    /// An anchor, by name (`anchor("name")`).
    Anchor(String),
    /// A cell, by index, and a character of its text.
    Cell(usize, Option<usize>),
}

/// A link target: a document (`None`: the one of the link) and a place in it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Target {
    pub doc: Option<String>,
    pub loc: Location,
}

impl Target {
    pub fn parse(s: &str) -> Result<Target, String> {
        let s = s.trim();
        let split = s.find(['#', '@']).unwrap_or(s.len());
        let (doc, place) = s.split_at(split);
        let doc = (!doc.is_empty()).then(|| doc.to_string());
        let bad = || format!("not a link target: `{s}` (document#anchor, document@cell or document@cell.character)");
        let loc = if let Some(name) = place.strip_prefix('#') {
            if name.is_empty() {
                return Err(bad());
            }
            Location::Anchor(name.to_string())
        } else if let Some(at) = place.strip_prefix('@') {
            let (cell, ch) = match at.split_once('.') {
                Some((c, o)) => (c, Some(o.parse().map_err(|_| bad())?)),
                None => (at, None),
            };
            Location::Cell(cell.parse().map_err(|_| bad())?, ch)
        } else {
            Location::Start
        };
        if doc.is_none() && loc == Location::Start {
            return Err(bad());
        }
        Ok(Target { doc, loc })
    }
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.doc.as_deref().unwrap_or(""))?;
        match &self.loc {
            Location::Start => Ok(()),
            Location::Anchor(a) => write!(f, "#{a}"),
            Location::Cell(c, None) => write!(f, "@{c}"),
            Location::Cell(c, Some(o)) => write!(f, "@{c}.{o}"),
        }
    }
}

/// The action of following a link to `target`, from a document in `base`.
pub fn goto(target: &str, base: Option<&Path>) -> Result<crate::Action, String> {
    let t = Target::parse(target)?;
    let doc = t.doc.map(|d| doc_path(&d, base).into());
    Ok(crate::Action::Goto(doc, t.loc))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets() {
        let t = |s: &str| Target::parse(s).unwrap();
        assert_eq!(t("notes"), Target { doc: Some("notes".into()), loc: Location::Start });
        assert_eq!(t("notes#ideas"), Target { doc: Some("notes".into()), loc: Location::Anchor("ideas".into()) });
        assert_eq!(t("@3.5"), Target { doc: None, loc: Location::Cell(3, Some(5)) });
        assert_eq!(t("/a/b.sw@2"), Target { doc: Some("/a/b.sw".into()), loc: Location::Cell(2, None) });
        assert_eq!(t("#x"), Target { doc: None, loc: Location::Anchor("x".into()) });
        for s in ["", "#", "a@x", "a@1.y"] {
            assert!(Target::parse(s).is_err(), "{s}");
        }
        for s in ["notes", "notes#ideas", "@3.5", "x@2"] {
            assert_eq!(t(s).to_string(), s);
        }
    }

    #[test]
    fn names() {
        let home = home();
        assert_eq!(doc_path("first", None), home.join("sw/first.sw"));
        assert_eq!(doc_path("notes", None), home.join("sw/notes.sw"));
        assert_eq!(doc_path("a/b.sw", None), home.join("sw/a/b.sw"));
        assert_eq!(doc_path("./x.sw", Some(Path::new("/d"))), PathBuf::from("/d/x.sw"));
        assert_eq!(short_name(&home.join("sw/notes.sw")), "notes");
        assert_eq!(short_name(&home.join("sw/first.sw")), "first");
        assert_eq!(short_name(Path::new("/elsewhere/x.sw")), "/elsewhere/x.sw");
        assert!(in_docs_dir(&home.join("sw/notes.sw")) && !in_docs_dir(&home.join("first.sw")));
        assert_eq!(first(), home.join("sw/first.sw"));
    }
}
