//! Tangling, as in literate programming: the blocks of code of documents
//! written to the files they belong to.
//!
//! A block names its file with `<pre tangle="src/lib.rs">` (`tangle="no"`:
//! none). The metadata of its document gives defaults:
//!
//! ```html
//! <meta tangle-dir="~/src/calc" tangle="src/main.rs" lang="rust"/>
//! ```
//!
//! * `lang`: the language of the blocks that name none;
//! * `tangle`: the file of the blocks that name none, when they are in the
//!   document's language (all of them, when it names no language);
//! * `tangle-dir`: the directory relative files are in (relative to the
//!   document's own directory); without it, the document's directory;
//! * `tangle-on-save="yes"`: saving the document tangles it.
//!
//! `~/x` is in the home directory (`docs::home`), and `~` is it. A file is made of every
//! block going to it, of every document that may share it (see
//! [`neighbours`]): ordered by the documents' files, then as they are in
//! each document, a blank line between two blocks, and written as the
//! `.editorconfig` files over it say (see [`editorconfig`]).

use std::path::{Path, PathBuf};

use crate::docs;
use crate::document::Document;
use crate::editorconfig::{self, Config};
use crate::files;
use crate::format::Metadata;
use crate::semantics;

/// The metadata giving the file of blocks that name none.
pub const TANGLE: &str = "tangle";
/// The metadata giving the language of blocks that name none.
pub const LANG: &str = "lang";
/// The metadata giving the directory relative files are in.
pub const DIR: &str = "tangle-dir";
/// The metadata that, when `yes`, makes saving a document tangle it.
pub const ON_SAVE: &str = "tangle-on-save";
/// The file of a block that goes to none.
pub const NO: &str = "no";

/// A value of the metadata (empty when not given).
fn get<'a>(meta: &'a Metadata, key: &str) -> &'a str {
    meta.iter().find(|(k, _)| k == key).map_or("", |(_, v)| v.trim())
}

/// A block's language and the file it is tangled to, as written (`None`:
/// it is not), from its own `lang` and `tangle` and the defaults of its
/// document's metadata.
pub fn effective(meta: &Metadata, lang: &str, tangle: &str) -> (String, Option<String>) {
    let default_lang = get(meta, LANG);
    let lang = match lang.trim() {
        "" => default_lang,
        l => l,
    };
    let target = match tangle.trim() {
        "" => (default_lang.is_empty() || lang == default_lang).then(|| get(meta, TANGLE)),
        t => Some(t),
    };
    (lang.to_string(), target.filter(|t| !t.is_empty() && *t != NO).map(str::to_string))
}

/// A path as written in metadata: `~/x` in the home directory (`~`, the
/// home directory), an absolute one as it is, a relative one in `base`.
fn expand(written: &str, base: Option<&Path>) -> Result<PathBuf, String> {
    let path = match written.strip_prefix("~/") {
        Some(rest) => docs::home().join(rest),
        None if written == "~" => docs::home(),
        None if Path::new(written).is_absolute() => PathBuf::from(written),
        None => base.ok_or_else(|| format!("{written} is relative, and the document has no file yet"))?.join(written),
    };
    Ok(files::normalize(&path))
}

/// The directory relative files of a document are in, and its blocks of
/// shell run in (see `shell`): its `tangle-dir`, or else its own directory
/// (`None`: it has no file yet, and no `tangle-dir` from the root or the
/// home directory).
pub fn dir(path: Option<&Path>, meta: &Metadata) -> Result<Option<PathBuf>, String> {
    let dir = path.and_then(files::dir_of);
    match get(meta, DIR) {
        "" => Ok(dir),
        d => expand(d, dir.as_deref()).map(Some),
    }
}

/// The file a block of code is tangled to (`None`: it is not, or its file
/// cannot be found: its document has no file yet), from its own `lang` and
/// `tangle` and the metadata of its document, whose file is `path`.
pub fn target(path: Option<&Path>, meta: &Metadata, lang: &str, tangle: &str) -> Option<PathBuf> {
    let (_, target) = effective(meta, lang, tangle);
    expand(&target?, dir(path, meta).ok()?.as_deref()).ok()
}

/// A block of code going to a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// The file it goes to.
    pub file: PathBuf,
    pub lang: String,
    pub text: String,
    /// Its first line in its document (from 1).
    pub line: usize,
}

/// The blocks of a document that go to files, in order. `path` is the
/// document's file (`None`: it has none yet).
pub fn blocks(path: Option<&Path>, doc: &Document) -> Result<Vec<Block>, String> {
    let base = dir(path, &doc.meta);
    let mut out = vec![];
    for b in semantics::code_blocks(&doc.text) {
        let (lang, Some(target)) = effective(&doc.meta, &b.lang, &b.tangle) else { continue };
        let file = base.clone().and_then(|base| expand(&target, base.as_deref())).map_err(|e| format!("line {}: {e}", b.line))?;
        out.push(Block { file, lang, text: b.text, line: b.line });
    }
    Ok(out)
}

/// What names a file, to tell whether two paths are the same file: its
/// directory with links followed, when it exists.
fn key(p: &Path) -> PathBuf {
    match (p.parent().and_then(|d| std::fs::canonicalize(d).ok()), p.file_name()) {
        (Some(dir), Some(name)) => dir.join(name),
        _ => p.to_path_buf(),
    }
}

/// How a document is named in messages.
fn name(path: Option<&Path>) -> String {
    path.map_or_else(|| "(no file)".to_string(), docs::short_name)
}

/// A file made of blocks of code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub path: PathBuf,
    /// Its content: its blocks, a blank line between two of them.
    pub text: String,
    /// Where its blocks are: their documents' files and their lines.
    pub from: Vec<(Option<PathBuf>, usize)>,
    /// What the `.editorconfig` files over it say of it.
    pub config: Config,
}

impl File {
    /// What it holds once written: its text as its `.editorconfig` says
    /// (see [`Config::encode`]).
    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        self.config.encode(&self.text).map_err(|e| format!("{}: {e}", self.path.display()))
    }
}

/// The documents that may share files with the documents at `paths`: those
/// known while each is edited (those of `~/nat`, those `first` links to and,
/// from a document outside `~/nat`, those it links to: see
/// `index::documents`) and those next to them (in the same directories), as
/// their files are. Those that do not read are left out.
pub fn neighbours(paths: &[&Path]) -> Vec<(PathBuf, Document)> {
    let currents: Vec<Option<&Path>> = if paths.is_empty() { vec![None] } else { paths.iter().map(|p| Some(*p)).collect() };
    let mut found: Vec<PathBuf> = currents.into_iter().flat_map(|c| crate::index::documents(c, None)).collect();
    for dir in paths.iter().filter_map(|p| p.parent()) {
        let Ok(rd) = std::fs::read_dir(if dir.as_os_str().is_empty() { Path::new(".") } else { dir }) else { continue };
        found.extend(rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "nat")));
    }
    let mut seen = std::collections::HashSet::new();
    found
        .into_iter()
        .filter(|p| seen.insert(std::fs::canonicalize(p).unwrap_or_else(|_| p.clone())))
        .filter_map(|p| Document::open(&p).ok().map(|d| (p, d)))
        .collect()
}

/// The files the documents `docs` tangle to (`None`: a document without a
/// file yet), each made of the blocks going to it of `docs` and of `others`
/// (see [`neighbours`]; one of `docs` replaces its file's version), ordered
/// by their documents' files.
pub fn files(docs: &[(Option<PathBuf>, Document)], others: &[(PathBuf, Document)]) -> Result<Vec<File>, String> {
    let doc_key = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| files::normalize(p));
    let given: Vec<PathBuf> = docs.iter().filter_map(|(p, _)| p.as_deref().map(doc_key)).collect();
    let mut all: Vec<(Option<&Path>, &Document, bool)> = docs.iter().map(|(p, d)| (p.as_deref(), d, true)).collect();
    all.extend(others.iter().filter(|(p, _)| !given.contains(&doc_key(p))).map(|(p, d)| (Some(p.as_path()), d, false)));
    all.sort_by(|a, b| a.0.cmp(&b.0));
    let documents: Vec<PathBuf> = all.iter().filter_map(|(p, ..)| p.map(doc_key)).collect();
    // Every block, with its document; the files the documents tangled go to.
    let mut blocks_of = vec![];
    let mut wanted: Vec<PathBuf> = vec![];
    for &(path, doc, tangled) in &all {
        let blocks = match blocks(path, doc) {
            Ok(b) => b,
            Err(e) if tangled => return Err(format!("{}: {e}", name(path))),
            Err(_) => continue,
        };
        for b in blocks {
            let k = key(&b.file);
            if tangled && !wanted.contains(&k) {
                if documents.contains(&k) {
                    return Err(format!("{}@{}: {} is a document, not a file to tangle to", name(path), b.line, b.file.display()));
                }
                wanted.push(k.clone());
            }
            blocks_of.push((k, path, b));
        }
    }
    wanted.sort();
    Ok(wanted
        .into_iter()
        .map(|k| {
            let mine: Vec<_> = blocks_of.iter().filter(|(x, ..)| *x == k).collect();
            let texts: Vec<&str> = mine.iter().map(|(_, _, b)| b.text.as_str()).collect();
            let path = mine[0].2.file.clone();
            File {
                config: editorconfig::of(&path),
                path,
                text: format!("{}\n", texts.join("\n\n")),
                from: mine.iter().map(|(_, p, b)| (p.map(Path::to_path_buf), b.line)).collect(),
            }
        })
        .collect())
}

/// What tangling did to a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Written,
    /// It already was as tangled: not written again.
    Unchanged,
}

/// Writes a file (and its directory), unless it already is as it would be.
pub fn write(f: &File) -> Result<Outcome, String> {
    let bytes = f.bytes()?;
    if std::fs::read(&f.path).is_ok_and(|b| b == bytes) {
        return Ok(Outcome::Unchanged);
    }
    files::write(&f.path, &bytes).map_err(|e| format!("cannot write {}: {e}", f.path.display()))?;
    Ok(Outcome::Written)
}

/// Tangles documents: writes the files they tangle to, made of their blocks
/// and of those of the documents that may share them (see [`files`]).
/// Returns each file, with what was done to it.
/// Only documents (`.nat` files) are tangled: another file read as one (a
/// README showing markup) would write what it only shows.
pub fn tangle(docs: &[(Option<PathBuf>, Document)]) -> Result<Vec<(File, Result<Outcome, String>)>, String> {
    let paths: Vec<&Path> = docs.iter().filter_map(|(p, _)| p.as_deref()).collect();
    if let Some(p) = paths.iter().find(|p| p.extension().is_none_or(|x| x != "nat")) {
        return Err(format!("{} is not a document (.nat): not tangling it", p.display()));
    }
    let others = neighbours(&paths);
    let files = files(docs, &others)?;
    Ok(files
        .into_iter()
        .map(|f| {
            let done = write(&f);
            (f, done)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(kv: &[(&str, &str)]) -> Metadata {
        kv.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn defaults_and_overrides() {
        let m = meta(&[("tangle", "main.rs"), ("lang", "rust")]);
        let e = |lang, tangle| effective(&m, lang, tangle);
        assert_eq!(e("", ""), ("rust".into(), Some("main.rs".into())));
        assert_eq!(e("rust", ""), ("rust".into(), Some("main.rs".into())));
        // Another language goes to the default file only if it says so.
        assert_eq!(e("sh", ""), ("sh".into(), None));
        assert_eq!(e("toml", "Cargo.toml"), ("toml".into(), Some("Cargo.toml".into())));
        assert_eq!(e("", "no"), ("rust".into(), None));
        // Without a default language, every block goes to the default file.
        let m = meta(&[("tangle", "out.txt")]);
        assert_eq!(effective(&m, "sh", ""), ("sh".into(), Some("out.txt".into())));
        assert_eq!(effective(&meta(&[]), "sh", ""), ("sh".into(), None));
    }

    #[test]
    fn paths() {
        let base = Some(Path::new("/p"));
        assert_eq!(expand("src/../a.rs", base), Ok(PathBuf::from("/p/a.rs")));
        assert_eq!(expand("/x/./y", None), Ok(PathBuf::from("/x/y")));
        assert_eq!(expand("~/z", None), Ok(docs::home().join("z")));
        assert_eq!(expand("~", None), Ok(docs::home()));
        assert!(expand("a.rs", None).is_err());
        assert_eq!(files::normalize(Path::new("../a/../../b")), PathBuf::from("../../b"));
        assert_eq!(files::normalize(Path::new("/../a")), PathBuf::from("/a"));
    }
}
