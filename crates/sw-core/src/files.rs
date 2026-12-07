//! Files, by name: a document, a module or a file read by a cell is named
//! by a path on disk.
//!
//! A file read by a cell is one of its inputs, like a dependency: when the
//! file changes, the cell is evaluated again.

use std::hash::{Hash, Hasher};
use std::io;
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

/// Whether a file exists.
pub fn exists(path: &Path) -> bool {
    Stamp::of(path).is_some()
}

/// Writes a whole file (creating its directory).
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, bytes)
}

/// Adds bytes at the end of a file (creating it).
pub fn append(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    std::fs::OpenOptions::new().append(true).create(true).open(path)?.write_all(bytes)
}

/// Removes a file.
pub fn remove(path: &Path) -> io::Result<()> {
    std::fs::remove_file(path)
}

/// Reads a whole file.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    std::fs::read(path)
}

/// The directory of a document named `name`, where its relative names are.
pub fn dir_of(name: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(name).ok().unwrap_or_else(|| name.to_path_buf()).parent().map(Path::to_path_buf)
}

/// A directory of this user for files that need not last (the output of
/// commands run in a window): `sw-<user>` in the system's temporary directory.
pub fn temp_dir() -> PathBuf {
    let user = std::env::var("USER").unwrap_or_default();
    let name = if user.is_empty() { "sw".to_string() } else { format!("sw-{user}") };
    std::env::temp_dir().join(name)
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
    let bytes = read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    String::from_utf8(bytes).map_err(|e| format!("{}: not valid UTF-8 ({e})", path.display()))
}
