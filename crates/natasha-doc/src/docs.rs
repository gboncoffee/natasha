//! The user's documents, in `~/nat`. The program always starts at
//! `~/nat/first.nat` (called `first`); an *anonymous* document is named after the time
//! it was created (`~/nat/20261206-143005.nat`) until it is given a name
//! (`~/nat/notes.nat`, called `notes`). Documents elsewhere are known when
//! `first` links to them, and, while one of them is edited, those it links
//! to (see `index::documents`); they are named by their paths
//! (`~/src/calc/index.nat`).
//!
//! A *link target* names a document and a place in it:
//!
//! * `notes`: the start of `notes`;
//! * `notes#ideas`: the anchor `ideas` of `notes` (`<a id="ideas"></a>`,
//!   or a title whose slug is `ideas`, see `semantics::slug`);
//! * `notes@12`: the start of its line 12 (counting from 1);
//! * `notes@12.5`: character 5 of its line 12 (counting from 1).
//!
//! Without a document (`#ideas`, `@3.5`) it is the document of the link.
//! Paths (`./x`, `/a/b.nat`, `~/x.nat`) name documents too.

use std::path::{Path, PathBuf};

use crate::files;

/// The directory documents live in: `$NATASHA_HOME` when set, otherwise `$HOME`.
pub fn home() -> PathBuf {
    std::env::var_os("NATASHA_HOME")
        .or_else(|| std::env::var_os("HOME"))
        .map_or_else(|| PathBuf::from("."), PathBuf::from)
}

/// The document the program starts at, `first`.
pub fn first() -> PathBuf {
    docs_dir().join("first.nat")
}

/// Where the documents live.
pub fn docs_dir() -> PathBuf {
    home().join("nat")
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

/// A new name for an anonymous document: the current time, in `~/nat`
/// (never one given before, even if not saved yet).
pub fn anonymous_name() -> PathBuf {
    stamped(&docs_dir())
}

/// A new name for the document of the output of a block of shell run (see
/// `shell`): the current time, in `~/nat/shell` (`shell/20261209-143005`).
pub fn shell_name() -> PathBuf {
    stamped(&docs_dir().join("shell"))
}

/// A new name of a document in `dir`: the current time, never one given
/// before (even if not saved yet), numbered when one is.
fn stamped(dir: &Path) -> PathBuf {
    static GIVEN: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(vec![]);
    let mut given = GIVEN.lock().unwrap();
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let mut path = dir.join(format!("{stamp}.nat"));
    let mut n = 2;
    while files::exists(&path) || given.contains(&path) {
        path = dir.join(format!("{stamp}-{n}.nat"));
        n += 1;
    }
    given.push(path.clone());
    path
}

/// Whether a link target is a URL, a place out of Natasha
/// (`https://example.com/a#b`, `mailto:me@example.com`): a scheme, then
/// `//` (or `mailto:`, `tel:`).
pub fn is_url(target: &str) -> bool {
    let target = target.trim();
    let Some((scheme, rest)) = target.split_once(':') else { return false };
    let mut chars = scheme.chars();
    let scheme_ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c));
    scheme_ok && (rest.starts_with("//") || matches!(scheme.to_ascii_lowercase().as_str(), "mailto" | "tel"))
}

/// Whether `name` (as written in a link) is a path rather than a name of a
/// document of `~/nat`.
pub(crate) fn is_path(name: &str) -> bool {
    name.starts_with('/') || name.starts_with("./") || name.starts_with("../") || name.starts_with("~/")
}

/// The file of a document named `name`: a plain name is in `~/nat` (`.nat`
/// added), a path is resolved against `base` (the directory of the document
/// naming it), `.nat` added when it has no extension and is no file.
pub fn doc_path(name: &str, base: Option<&Path>) -> PathBuf {
    let path = match name.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None if is_path(name) => files::resolve(base, name),
        None => {
            let file = if name.ends_with(".nat") { name.to_string() } else { format!("{name}.nat") };
            return docs_dir().join(file);
        }
    };
    // A path without an extension names a document (`./notes` is `./notes.nat`).
    if path.extension().is_none() && !files::exists(&path) {
        let mut file = path.into_os_string();
        file.push(".nat");
        return file.into();
    }
    path
}

/// `path` relative to `dir`, when it is in it (links followed).
fn relative_to(path: &Path, dir: &Path) -> Option<String> {
    let rel = files::normalize(path).strip_prefix(dir).ok().map(Path::to_path_buf).or_else(|| {
        let canon = std::fs::canonicalize(path).ok()?;
        canon.strip_prefix(std::fs::canonicalize(dir).ok()?).ok().map(Path::to_path_buf)
    })?;
    rel.to_str().filter(|r| !r.is_empty()).map(str::to_string)
}

/// How a document's file is named in links and shown: a name of `~/nat`
/// (`notes`, `first`), or its path (`~/src/calc/index.nat` in the home
/// directory; `~/nat/pics/cat.png`, a file of `~/nat` that is no document).
pub fn short_name(path: &Path) -> String {
    // Another file of ~/nat (a picture, a file of text) is named by its path.
    if let Some(r) = relative_to(path, &docs_dir())
        && let Some(name) = r.strip_suffix(".nat")
    {
        return name.to_string();
    }
    match relative_to(path, &home()) {
        Some(r) => format!("~/{r}"),
        None => path.display().to_string(),
    }
}

/// The names of the documents known while the document at `current` is
/// edited, its links being `links` (see `index::documents`), each with the
/// text of its first title (if it has one): the last changed first (those
/// not written yet last).
pub fn names(current: Option<&Path>, links: Option<&[crate::semantics::Link]>) -> Vec<(String, Option<String>)> {
    let paths = crate::index::documents(current, links);
    let changed = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let mut paths: Vec<_> = paths.into_iter().map(|p| (changed(&p), p)).collect();
    paths.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    paths.into_iter().map(|(_, p)| (short_name(&p), title(&p))).collect()
}

/// The text of the first title of the document at `path`, if it has one.
pub fn title(path: &Path) -> Option<String> {
    let doc = crate::Document::open(path).ok()?;
    crate::semantics::outline(&doc.text).into_iter().map(|h| h.text).find(|t| !t.is_empty())
}

/// The extensions of the files of images (see `Markup::Image`).
pub const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp"];

/// The file of an image whose path is `src`, from a document in `base`:
/// `~/x` is in the home directory, a relative path in `base`.
pub fn image_path(src: &str, base: &Path) -> PathBuf {
    match src.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None => files::normalize(&files::resolve(Some(base), src)),
    }
}

/// What a path being completed offers (see [`path_entries`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Entries {
    /// Directories and files.
    All,
    Dirs,
    /// Directories and the files of images.
    Images,
}

/// What a path being typed goes on to: the entries of the directory it
/// names so far (what is before its last `/`: `~/` is the home directory,
/// a relative path is in `base`), and only them, not those of their
/// subdirectories. Returns that directory as typed (what the entries go
/// after) and the names of its entries, of the kind wanted, in alphabetical
/// order, a directory's with a `/`; hidden ones only when the name typed
/// starts with `.`. `~` goes on to `~/`.
pub fn path_entries(typed: &str, base: &Path, want: Entries) -> (String, Vec<String>) {
    if typed == "~" {
        return (String::new(), vec!["~/".into()]);
    }
    let (dir, name) = typed.split_at(typed.rfind('/').map_or(0, |i| i + 1));
    let path = match dir.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None if dir.is_empty() => base.to_path_buf(),
        None => files::resolve(Some(base), dir),
    };
    let hidden = name.starts_with('.');
    let mut names: Vec<String> = std::fs::read_dir(&path)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().into_string().ok()?;
            if n.starts_with('.') && !hidden {
                return None;
            }
            let is_dir = e.path().is_dir();
            let image = || Path::new(&n).extension().and_then(|x| x.to_str()).is_some_and(|x| IMAGE_EXTENSIONS.contains(&x.to_ascii_lowercase().as_str()));
            match want {
                _ if is_dir => Some(format!("{n}/")),
                Entries::All => Some(n),
                Entries::Images if image() => Some(n),
                _ => None,
            }
        })
        .collect();
    names.sort_by_cached_key(|n| (n.to_lowercase(), n.clone()));
    (dir.to_string(), names)
}

/// Whether a document's file is one of `~/nat` (anonymous or named).
pub fn in_docs_dir(path: &Path) -> bool {
    !is_path(&short_name(path))
}

/// A place in a document.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Location {
    Start,
    /// An anchor, by name.
    Anchor(String),
    /// A line (from 1), and a character of it (from 1).
    Line(usize, Option<usize>),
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
        let bad = || format!("not a link target: `{s}` (document#anchor, document@line or document@line.character)");
        let loc = if let Some(name) = place.strip_prefix('#') {
            if name.is_empty() {
                return Err(bad());
            }
            Location::Anchor(name.to_string())
        } else if let Some(at) = place.strip_prefix('@') {
            let (line, ch) = match at.split_once('.') {
                Some((l, c)) => (l, Some(c.parse().ok().filter(|c| *c > 0).ok_or_else(bad)?)),
                None => (at, None),
            };
            Location::Line(line.parse().ok().filter(|l| *l > 0).ok_or_else(bad)?, ch)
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
            Location::Line(l, None) => write!(f, "@{l}"),
            Location::Line(l, Some(c)) => write!(f, "@{l}.{c}"),
        }
    }
}

/// Where a link to `target` goes, from a document in `base`: the file of its
/// document (`None`: the one of the link) and the place in it.
pub fn resolve_target(target: &str, base: Option<&Path>) -> Result<(Option<PathBuf>, Location), String> {
    let t = Target::parse(target)?;
    Ok((t.doc.map(|d| doc_path(&d, base)), t.loc))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets() {
        let t = |s: &str| Target::parse(s).unwrap();
        assert_eq!(t("notes"), Target { doc: Some("notes".into()), loc: Location::Start });
        assert_eq!(t("notes#ideas"), Target { doc: Some("notes".into()), loc: Location::Anchor("ideas".into()) });
        assert_eq!(t("@3.5"), Target { doc: None, loc: Location::Line(3, Some(5)) });
        assert_eq!(t("/a/b.nat@2"), Target { doc: Some("/a/b.nat".into()), loc: Location::Line(2, None) });
        assert_eq!(t("#x"), Target { doc: None, loc: Location::Anchor("x".into()) });
        for s in ["", "#", "a@x", "a@1.y", "a@0", "a@1.0"] {
            assert!(Target::parse(s).is_err(), "{s}");
        }
        for s in ["notes", "notes#ideas", "@3.5", "x@2"] {
            assert_eq!(t(s).to_string(), s);
        }
    }

    #[test]
    fn urls() {
        for s in ["https://example.com", "http://a/b#c", "git+ssh://host/x", " ftp://x ", "mailto:me@example.com", "tel:+5541"] {
            assert!(is_url(s), "{s}");
        }
        for s in ["notes", "notes#a:b", "./x:y", "/a/b", "~/x.nat", "c:/x", "1a://x", "://x", "@3.5"] {
            assert!(!is_url(s), "{s}");
        }
    }

    #[test]
    fn names() {
        let home = home();
        assert_eq!(doc_path("first", None), home.join("nat/first.nat"));
        assert_eq!(doc_path("notes", None), home.join("nat/notes.nat"));
        assert_eq!(doc_path("a/b.nat", None), home.join("nat/a/b.nat"));
        assert_eq!(doc_path("./x.nat", Some(Path::new("/d"))), PathBuf::from("/d/x.nat"));
        assert_eq!(short_name(&home.join("nat/notes.nat")), "notes");
        assert_eq!(short_name(&home.join("nat/first.nat")), "first");
        assert_eq!(short_name(Path::new("/elsewhere/x.nat")), "/elsewhere/x.nat");
        assert_eq!(short_name(&home.join("nat/pics/cat.png")), "~/nat/pics/cat.png");
        assert_eq!(doc_path(&short_name(&home.join("nat/a.txt")), None), home.join("nat/a.txt"));
        assert_eq!(short_name(&home.join("src/calc/index.nat")), "~/src/calc/index.nat");
        assert_eq!(doc_path(&short_name(&home.join("src/calc/index.nat")), None), home.join("src/calc/index.nat"));
        assert!(in_docs_dir(&home.join("nat/notes.nat")) && !in_docs_dir(&home.join("first.nat")));
        assert_eq!(first(), home.join("nat/first.nat"));
    }

    #[test]
    fn paths_go_on_one_directory_at_a_time() {
        let base = std::env::temp_dir().join(format!("natasha-paths-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        for f in ["Pictures/cat.png", "Pictures/deep/dog.png", "Public/x", "notes.txt", ".hidden", "b.JPG"] {
            files::write(&base.join(f), b"x").unwrap();
        }
        let entries = |typed: &str, want| path_entries(typed, &base, want);
        let all = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        // The entries of the directory typed, not those under them.
        assert_eq!(entries("Pic", Entries::All), (String::new(), all(&["b.JPG", "notes.txt", "Pictures/", "Public/"])));
        assert_eq!(entries("Pictures/", Entries::All), ("Pictures/".into(), all(&["cat.png", "deep/"])));
        assert_eq!(entries("./Pictures/ca", Entries::All).1, all(&["cat.png", "deep/"]));
        // Hidden ones once a dot is typed.
        assert!(entries(".h", Entries::All).1.contains(&".hidden".to_string()));
        // Only directories, or directories and images.
        assert_eq!(entries("", Entries::Dirs).1, all(&["Pictures/", "Public/"]));
        assert_eq!(entries("", Entries::Images).1, all(&["b.JPG", "Pictures/", "Public/"]));
        // Absolute, and in the home directory.
        let abs = format!("{}/Pic", base.display());
        assert_eq!(entries(&abs, Entries::Dirs), (format!("{}/", base.display()), all(&["Pictures/", "Public/"])));
        assert_eq!(entries("~", Entries::All), (String::new(), all(&["~/"])));
        assert_eq!(entries("~/", Entries::All).0, "~/");
        assert!(entries("nowhere/x", Entries::All).1.is_empty());
    }
}
