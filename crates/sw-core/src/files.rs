//! Files read during evaluation. A file read by a cell is one of its inputs,
//! like a dependency: when the file changes, the cell is evaluated again.
//!
//! Files whose path starts with `mem:` (`mem:notes`, `mem:out/ls.log`) are
//! *anonymous*: they live in memory, shared by the whole program (every
//! window, commands writing to them), and are never saved to disk. They are
//! files like any other otherwise: read, written, loaded or edited as
//! documents.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;

use rustc_hash::FxHasher;

/// The anonymous files: their bytes and how many times they were written.
static MEMORY: LazyLock<Mutex<HashMap<PathBuf, (Vec<u8>, u64)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Whether a path is that of an anonymous file.
pub fn is_memory(path: &Path) -> bool {
    path.to_str().is_some_and(|p| p.starts_with("mem:"))
}

/// Whether a file exists (an anonymous one once it was written).
pub fn exists(path: &Path) -> bool {
    if is_memory(path) { MEMORY.lock().unwrap().contains_key(path) } else { path.exists() }
}

/// Writes a whole file.
pub fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if is_memory(path) {
        let mut m = MEMORY.lock().unwrap();
        let e = m.entry(path.to_path_buf()).or_default();
        e.0 = bytes.to_vec();
        e.1 += 1;
        return Ok(());
    }
    std::fs::write(path, bytes)
}

/// Adds bytes at the end of a file.
pub fn append(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if is_memory(path) {
        let mut m = MEMORY.lock().unwrap();
        let e = m.entry(path.to_path_buf()).or_default();
        e.0.extend_from_slice(bytes);
        e.1 += 1;
        return Ok(());
    }
    use std::io::Write;
    std::fs::OpenOptions::new().append(true).create(true).open(path)?.write_all(bytes)
}

/// Reads a whole file.
pub fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    if is_memory(path) {
        let m = MEMORY.lock().unwrap();
        return m.get(path).map(|e| e.0.clone()).ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound));
    }
    std::fs::read(path)
}

/// Cheap summary of a file's state, compared before reading it again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Stamp {
    pub len: u64,
    pub modified: Option<SystemTime>,
    /// Writes of an anonymous file.
    pub version: u64,
}

impl Stamp {
    pub fn of(path: &Path) -> Option<Stamp> {
        if is_memory(path) {
            let m = MEMORY.lock().unwrap();
            let (bytes, version) = m.get(path)?;
            return Some(Stamp { len: bytes.len() as u64, modified: None, version: *version });
        }
        let m = std::fs::metadata(path).ok()?;
        Some(Stamp { len: m.len(), modified: m.modified().ok(), version: 0 })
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
    if is_memory(p) {
        return p.to_path_buf();
    }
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
