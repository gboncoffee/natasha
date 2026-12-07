//! Files, by name. A document, a module or a file read by a cell is named
//! by a path, and the name decides where it lives: like Emacs' TRAMP, a
//! name starting with `protocol:` is handled by the backend of that
//! protocol, and any other name is a file on disk.
//!
//! * `mem:notes`, `mem:run/ls.log`: *anonymous* files, in memory, shared by
//!   the whole program (every window, commands writing to them), never
//!   written to disk;
//! * `file:/etc/hosts`: a file on disk, explicitly;
//! * anything else: a file on disk.
//!
//! More backends can be added with [`register`]. Names with a protocol are
//! absolute: a relative name (`./x`) read from a document named
//! `mem:a/doc.sw` is `mem:a/x`.
//!
//! A file read by a cell is one of its inputs, like a dependency: when the
//! file changes, the cell is evaluated again.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, RwLock};
use std::time::SystemTime;

use rustc_hash::FxHasher;

/// Cheap summary of a file's state, compared before reading it again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Stamp {
    pub len: u64,
    pub modified: Option<SystemTime>,
    /// For backends without modification times: a counter of writes.
    pub version: u64,
}

impl Stamp {
    pub fn of(path: &Path) -> Option<Stamp> {
        let (b, p) = backend(path);
        b.stamp(&p)
    }
}

/// Where the files of a protocol live. Paths given to a backend are the
/// whole names, protocol included.
pub trait Backend: Send + Sync {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;
    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;
    /// Adds bytes at the end of the file (creating it).
    fn append(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;
    /// `None` when the file does not exist.
    fn stamp(&self, path: &Path) -> Option<Stamp>;
    /// Removes a file (by default, files of the backend cannot be removed).
    fn remove(&self, _path: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// Files on disk (`file:` names, and names without a protocol).
struct Disk;

fn on_disk(path: &Path) -> &Path {
    path.to_str().and_then(|p| p.strip_prefix("file:")).map_or(path, Path::new)
}

impl Backend for Disk {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(on_disk(path))
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let path = on_disk(path);
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, bytes)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(on_disk(path))
    }

    fn append(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        use std::io::Write;
        std::fs::OpenOptions::new().append(true).create(true).open(on_disk(path))?.write_all(bytes)
    }

    fn stamp(&self, path: &Path) -> Option<Stamp> {
        let m = std::fs::metadata(on_disk(path)).ok()?;
        Some(Stamp { len: m.len(), modified: m.modified().ok(), version: 0 })
    }
}

/// Anonymous files (`mem:` names): their bytes and how many times they were written.
#[derive(Default)]
struct Memory(Mutex<HashMap<PathBuf, (Vec<u8>, u64)>>);

impl Backend for Memory {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let m = self.0.lock().unwrap();
        m.get(path).map(|e| e.0.clone()).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut m = self.0.lock().unwrap();
        let e = m.entry(path.to_path_buf()).or_default();
        e.0 = bytes.to_vec();
        e.1 += 1;
        Ok(())
    }

    fn append(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut m = self.0.lock().unwrap();
        let e = m.entry(path.to_path_buf()).or_default();
        e.0.extend_from_slice(bytes);
        e.1 += 1;
        Ok(())
    }

    fn stamp(&self, path: &Path) -> Option<Stamp> {
        let m = self.0.lock().unwrap();
        let (bytes, version) = m.get(path)?;
        Some(Stamp { len: bytes.len() as u64, modified: None, version: *version })
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        let mut m = self.0.lock().unwrap();
        m.remove(path).map(|_| ()).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    }
}

type Backends = HashMap<String, Arc<dyn Backend>>;

static BACKENDS: LazyLock<RwLock<Backends>> = LazyLock::new(|| {
    let mut b: Backends = HashMap::new();
    b.insert("mem".into(), Arc::new(Memory::default()));
    b.insert("file".into(), Arc::new(Disk));
    RwLock::new(b)
});

/// Makes names starting with `protocol:` files of `backend`.
pub fn register(protocol: &str, backend: Arc<dyn Backend>) {
    BACKENDS.write().unwrap().insert(protocol.to_string(), backend);
}

/// The protocol of a name, if it has one with a backend.
pub fn protocol(path: &Path) -> Option<String> {
    let s = path.to_str()?;
    let (proto, _) = s.split_once(':')?;
    let valid = !proto.is_empty() && proto.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    (valid && BACKENDS.read().unwrap().contains_key(proto)).then(|| proto.to_string())
}

/// The backend of a name, and the name as the backend knows it (normalized).
fn backend(path: &Path) -> (Arc<dyn Backend>, PathBuf) {
    match protocol(path) {
        Some(p) => (BACKENDS.read().unwrap()[&p].clone(), normalize(path)),
        None => (Arc::new(Disk), path.to_path_buf()),
    }
}

/// Whether a name is that of an anonymous file (in memory).
pub fn is_memory(path: &Path) -> bool {
    protocol(path).as_deref() == Some("mem")
}

/// Removes `.` and resolves `..` in a name with a protocol (they have no
/// file system to do it).
pub fn normalize(path: &Path) -> PathBuf {
    if protocol(path).is_none() {
        return path.to_path_buf();
    }
    let mut out: Vec<&std::ffi::OsStr> = vec![];
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir if out.len() > 1 => {
                out.pop();
            }
            Component::ParentDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    let mut p = PathBuf::new();
    out.iter().for_each(|c| p.push(c));
    p
}

/// Whether a file exists.
pub fn exists(path: &Path) -> bool {
    Stamp::of(path).is_some()
}

/// Writes a whole file.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let (b, p) = backend(path);
    b.write(&p, bytes)
}

/// Adds bytes at the end of a file.
pub fn append(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let (b, p) = backend(path);
    b.append(&p, bytes)
}

/// Removes a file.
pub fn remove(path: &Path) -> io::Result<()> {
    let (b, p) = backend(path);
    b.remove(&p)
}

/// Reads a whole file.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    let (b, p) = backend(path);
    b.read(&p)
}

/// The directory of a document named `name`, where its relative names are.
pub fn dir_of(name: &Path) -> Option<PathBuf> {
    if protocol(name).is_some() {
        return name.parent().map(Path::to_path_buf);
    }
    std::fs::canonicalize(name).ok().unwrap_or_else(|| name.to_path_buf()).parent().map(Path::to_path_buf)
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
    if protocol(p).is_some() {
        return normalize(p);
    }
    match base {
        Some(b) if p.is_relative() => normalize(&b.join(p)),
        _ => p.to_path_buf(),
    }
}

/// Reads a whole file as UTF-8 text.
pub fn read_text(path: &Path) -> Result<String, String> {
    let bytes = read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    String::from_utf8(bytes).map_err(|e| format!("{}: not valid UTF-8 ({e})", path.display()))
}
