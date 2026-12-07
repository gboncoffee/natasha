//! Files on disk.

use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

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

/// Removes a file.
pub fn remove(path: &Path) -> io::Result<()> {
    std::fs::remove_file(path)
}

/// The directory of a document named `name`, where its relative names are.
pub fn dir_of(name: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(name).ok().unwrap_or_else(|| name.to_path_buf()).parent().map(Path::to_path_buf)
}

/// Resolves `path` against `base` (the directory of the document naming it).
pub fn resolve(base: Option<&Path>, path: &str) -> PathBuf {
    let p = Path::new(path);
    let joined = match base {
        Some(b) if p.is_relative() => b.join(p),
        _ => p.to_path_buf(),
    };
    // Without `.` components (`/a/./b` is `/a/b`).
    joined.components().filter(|c| *c != std::path::Component::CurDir).collect()
}

/// A path without `.` components, each `..` taking the component before it
/// away (`/a/./b/../c` is `/a/c`), as written: links are not followed.
pub fn normalize(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => match out.components().next_back() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => out.push(".."),
            },
            c => out.push(c),
        }
    }
    out
}

/// Reads a whole file as UTF-8 text.
pub fn read_text(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    String::from_utf8(bytes).map_err(|e| format!("{}: not valid UTF-8 ({e})", path.display()))
}
