//! Files read during evaluation. A file read by a cell is one of its inputs,
//! like a dependency: when the file changes on disk, the cell is evaluated
//! again.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rustc_hash::FxHasher;

/// Cheap summary of a file's state, compared before reading it again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Stamp {
    pub len: u64,
    pub modified: Option<SystemTime>,
}

impl Stamp {
    pub fn of(path: &Path) -> Option<Stamp> {
        let m = std::fs::metadata(path).ok()?;
        Some(Stamp { len: m.len(), modified: m.modified().ok() })
    }
}

/// A file read during an evaluation, and what was found.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FileRead {
    pub path: PathBuf,
    pub stamp: Option<Stamp>,
    /// Hash of what reading returned (contents or error).
    pub result: u64,
}

impl FileRead {
    /// Whether reading the file again would give a different result.
    pub fn changed(&self) -> bool {
        let stamp = Stamp::of(&self.path);
        if stamp == self.stamp {
            return false;
        }
        hash_result(&read_text(&self.path)) != self.result
    }
}

pub fn hash_result(r: &Result<String, String>) -> u64 {
    let mut h = FxHasher::default();
    r.hash(&mut h);
    h.finish()
}

/// Resolves `path` against `base` (the directory of the module reading it).
pub fn resolve(base: Option<&Path>, path: &str) -> PathBuf {
    let p = Path::new(path);
    match base {
        Some(b) if p.is_relative() => b.join(p),
        _ => p.to_path_buf(),
    }
}

/// Reads a whole file as UTF-8 text.
pub fn read_text(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    String::from_utf8(bytes).map_err(|e| format!("{}: not valid UTF-8 ({e})", path.display()))
}
