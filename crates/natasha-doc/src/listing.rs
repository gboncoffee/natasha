//! Directories as `ls -lF` lists them: their entries, each with what it is
//! (and, a symbolic link, what it points to), its permissions, its size and
//! when it changed. Directories come first, then the rest, each in the
//! order of their names (not telling capitals apart); hidden entries (whose
//! names start with `.`) only when asked for.

use std::collections::HashMap;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What an entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Dir,
    File,
    Link,
    Fifo,
    Socket,
    Block,
    Char,
}

const IFMT: u32 = 0o170000;
const IFDIR: u32 = 0o040000;
const IFREG: u32 = 0o100000;
const IFLNK: u32 = 0o120000;
const IFIFO: u32 = 0o010000;
const IFSOCK: u32 = 0o140000;
const IFBLK: u32 = 0o060000;
const IFCHR: u32 = 0o020000;

impl Kind {
    /// What a mode (as `stat` gives it) says a file is.
    pub fn of_mode(mode: u32) -> Kind {
        match mode & IFMT {
            IFDIR => Kind::Dir,
            IFLNK => Kind::Link,
            IFIFO => Kind::Fifo,
            IFSOCK => Kind::Socket,
            IFBLK => Kind::Block,
            IFCHR => Kind::Char,
            _ => Kind::File,
        }
    }
}

/// Where a symbolic link points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// What it points to, as written in it.
    pub target: String,
    /// The mode of what it points to (`None`: nothing, it is broken).
    pub mode: Option<u32>,
}

/// An entry of a directory, as `lstat` sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub kind: Kind,
    /// Its type and permissions.
    pub mode: u32,
    /// How many names it has (hard links).
    pub nlink: u64,
    /// Its size in bytes (a link's: that of what it says).
    pub size: u64,
    pub modified: Option<SystemTime>,
    /// A directory: how many entries a listing of it shows (`None`: it
    /// cannot be read).
    pub entries: Option<usize>,
    pub link: Option<Link>,
}

/// How many entries directories have, kept while they do not change (a
/// directory changes when an entry comes or goes).
#[derive(Debug, Default)]
pub struct Counts {
    known: HashMap<(PathBuf, bool), (Option<SystemTime>, Option<usize>)>,
}

impl Counts {
    /// How many entries the directory at `dir`, last changed at `modified`,
    /// has (hidden ones too, with `hidden`).
    fn of(&mut self, dir: &Path, modified: Option<SystemTime>, hidden: bool) -> Option<usize> {
        let key = (dir.to_path_buf(), hidden);
        if let Some(&(m, n)) = self.known.get(&key)
            && m == modified
            && modified.is_some()
        {
            return n;
        }
        let n = std::fs::read_dir(dir).ok().map(|d| d.flatten().filter(|e| hidden || !is_hidden(&e.file_name().to_string_lossy())).count());
        self.known.insert(key, (modified, n));
        n
    }
}

/// Whether an entry is hidden: its name starts with `.`.
pub fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
}

impl Entry {
    /// The entry at `path`, as `lstat` sees it (a directory: its entries
    /// counted as a listing of it, `hidden` or not, shows them).
    pub fn read(path: &Path, hidden: bool, counts: &mut Counts) -> io::Result<Entry> {
        let m = std::fs::symlink_metadata(path)?;
        let mode = m.mode();
        let kind = Kind::of_mode(mode);
        let modified = m.modified().ok();
        let link = match kind {
            Kind::Link => Some(Link {
                target: std::fs::read_link(path).map(|t| t.to_string_lossy().into_owned()).unwrap_or_default(),
                mode: std::fs::metadata(path).ok().map(|t| t.mode()),
            }),
            _ => None,
        };
        let entries = match kind {
            Kind::Dir => counts.of(path, modified, hidden),
            _ => None,
        };
        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        Ok(Entry { path: path.to_path_buf(), name, kind, mode, nlink: m.nlink(), size: m.size(), modified, entries, link })
    }

    /// Whether it is a directory, or a link to one: what shows entries.
    pub fn is_dir(&self) -> bool {
        self.kind == Kind::Dir || self.link.as_ref().and_then(|l| l.mode).is_some_and(|m| Kind::of_mode(m) == Kind::Dir)
    }

    /// What `ls -lF` puts after its name: `/` (a directory), `*` (a file
    /// anyone can run), `|` (a fifo) or `=` (a socket). A link has none:
    /// what it points to has (see [`Entry::target_suffix`]).
    pub fn suffix(&self) -> &'static str {
        indicator(self.mode)
    }

    /// What `ls -lF` puts after what a link points to (nothing, when it is
    /// broken or no link).
    pub fn target_suffix(&self) -> &'static str {
        self.link.as_ref().and_then(|l| l.mode).map_or("", indicator)
    }

    /// Its permissions, in octal and as `ls -l` writes them:
    /// `0755 drwxr-xr-x`.
    pub fn permissions(&self) -> String {
        format!("{:04o} {}", self.mode & 0o7777, mode_string(self.mode))
    }

    /// Its size for people: as `ls -lh` writes it (`512`, `1.1K`, `12K`,
    /// `1.5M`); a directory's, how many entries it has (`12 entries`).
    pub fn size_text(&self) -> String {
        match (self.kind, self.entries) {
            (Kind::Dir, Some(1)) => "1 entry".into(),
            (Kind::Dir, Some(n)) => format!("{n} entries"),
            (Kind::Dir, None) => "?".into(),
            _ => human_size(self.size),
        }
    }

    /// When it changed, in local time (`2026-12-11 14:30`).
    pub fn modified_text(&self) -> String {
        match self.modified {
            Some(t) => chrono::DateTime::<chrono::Local>::from(t).format("%Y-%m-%d %H:%M").to_string(),
            None => "?".into(),
        }
    }
}

/// What `ls -F` puts after the name of a file of a mode.
fn indicator(mode: u32) -> &'static str {
    match mode & IFMT {
        IFDIR => "/",
        IFREG if mode & 0o111 != 0 => "*",
        IFIFO => "|",
        IFSOCK => "=",
        _ => "",
    }
}

/// A mode as `ls -l` writes it: its type, then who can read, write and run
/// it (`drwxr-xr-x`, `-rwsr-xr-x`, `drwxrwxrwt`).
pub fn mode_string(mode: u32) -> String {
    let kind = match mode & IFMT {
        IFDIR => 'd',
        IFLNK => 'l',
        IFIFO => 'p',
        IFSOCK => 's',
        IFBLK => 'b',
        IFCHR => 'c',
        _ => '-',
    };
    let mut s = String::from(kind);
    // Each of user, group and others, with the bit that changes how it runs.
    for (shift, special, set, unset) in [(6, 0o4000, 's', 'S'), (3, 0o2000, 's', 'S'), (0, 0o1000, 't', 'T')] {
        let bits = (mode >> shift) & 0o7;
        s.push(if bits & 4 != 0 { 'r' } else { '-' });
        s.push(if bits & 2 != 0 { 'w' } else { '-' });
        s.push(match (bits & 1 != 0, mode & special != 0) {
            (true, true) => set,
            (false, true) => unset,
            (true, false) => 'x',
            (false, false) => '-',
        });
    }
    s
}

/// A size in bytes as `ls -h` writes it: in units of 1024, rounded up, with
/// a decimal below 10 (`512`, `1.0K`, `1.1K`, `12K`, `1.5M`).
pub fn human_size(n: u64) -> String {
    const UNITS: [&str; 6] = ["K", "M", "G", "T", "P", "E"];
    if n < 1024 {
        return n.to_string();
    }
    let mut v = n as f64 / 1024.0;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if v < 10.0 {
        let r = (v * 10.0).ceil() / 10.0;
        if r < 10.0 {
            return format!("{r:.1}{}", UNITS[u]);
        }
        return format!("{}{}", r as u64, UNITS[u]);
    }
    let r = v.ceil();
    if r >= 1024.0 && u < UNITS.len() - 1 {
        return format!("1.0{}", UNITS[u + 1]);
    }
    format!("{}{}", r as u64, UNITS[u])
}

/// The entries of the directory at `dir` (hidden ones only with `hidden`):
/// directories (and links to them) first, then the rest, each in the order
/// of their names, not telling capitals apart. Entries gone while it is
/// read are left out.
pub fn list(dir: &Path, hidden: bool, counts: &mut Counts) -> io::Result<Vec<Entry>> {
    let mut entries: Vec<Entry> = std::fs::read_dir(dir)?
        .flatten()
        .filter(|e| hidden || !is_hidden(&e.file_name().to_string_lossy()))
        .filter_map(|e| Entry::read(&e.path(), hidden, counts).ok())
        .collect();
    entries.sort_by_cached_key(|e| (!e.is_dir(), e.name.to_lowercase(), e.name.clone()));
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("natasha-listing-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn chmod(p: &Path, mode: u32) {
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn entries_are_listed_as_ls_lists_them() {
        let d = dir("list");
        std::fs::create_dir(d.join("src")).unwrap();
        std::fs::create_dir(d.join("Docs")).unwrap();
        std::fs::write(d.join("src/a.rs"), "a").unwrap();
        std::fs::write(d.join("src/.hidden"), "").unwrap();
        std::fs::write(d.join("b.txt"), "hello").unwrap();
        std::fs::write(d.join("A.md"), "").unwrap();
        std::fs::write(d.join("run.sh"), "#!/bin/sh").unwrap();
        chmod(&d.join("run.sh"), 0o755);
        std::fs::write(d.join(".env"), "").unwrap();
        std::os::unix::fs::symlink("src", d.join("to-src")).unwrap();
        std::os::unix::fs::symlink("nowhere", d.join("broken")).unwrap();
        let mut counts = Counts::default();
        let names = |hidden: bool, counts: &mut Counts| list(&d, hidden, counts).unwrap().into_iter().map(|e| e.name).collect::<Vec<_>>();
        // Directories (and links to them) first, then the rest; hidden ones
        // only when asked for.
        assert_eq!(names(false, &mut counts), ["Docs", "src", "to-src", "A.md", "b.txt", "broken", "run.sh"]);
        assert_eq!(names(true, &mut counts)[3..5], [".env", "A.md"]);
        let entries = list(&d, false, &mut counts).unwrap();
        let get = |n: &str| entries.iter().find(|e| e.name == n).unwrap();
        // What follows each name, as `ls -lF` writes it.
        assert_eq!((get("src").suffix(), get("run.sh").suffix(), get("b.txt").suffix()), ("/", "*", ""));
        let link = get("to-src");
        assert_eq!((link.kind, link.suffix(), link.target_suffix()), (Kind::Link, "", "/"));
        assert_eq!(link.link.as_ref().unwrap().target, "src");
        assert!(link.is_dir() && get("src").is_dir() && !get("broken").is_dir());
        assert_eq!(get("broken").link.as_ref().unwrap().mode, None);
        // A directory's size is how many entries it shows.
        assert_eq!(get("src").size_text(), "1 entry");
        assert_eq!(get("Docs").size_text(), "0 entries");
        assert_eq!(list(&d, true, &mut counts).unwrap().iter().find(|e| e.name == "src").unwrap().size_text(), "2 entries");
        assert_eq!(get("b.txt").size_text(), "5");
        assert_eq!(get("run.sh").permissions(), "0755 -rwxr-xr-x");
        assert_eq!(get("b.txt").modified_text().len(), "2026-12-11 14:30".len());
        // Counted again once the directory changes.
        std::fs::write(d.join("src/b.rs"), "").unwrap();
        let entries = list(&d, false, &mut counts).unwrap();
        assert_eq!(entries.iter().find(|e| e.name == "src").unwrap().size_text(), "2 entries");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn modes_and_sizes_are_written_as_ls_writes_them() {
        assert_eq!(mode_string(0o040755), "drwxr-xr-x");
        assert_eq!(mode_string(0o100644), "-rw-r--r--");
        assert_eq!(mode_string(0o104755), "-rwsr-xr-x");
        assert_eq!(mode_string(0o102644), "-rw-r-Sr--");
        assert_eq!(mode_string(0o041777), "drwxrwxrwt");
        assert_eq!(mode_string(0o041776), "drwxrwxrwT");
        assert_eq!(mode_string(0o120777), "lrwxrwxrwx");
        assert_eq!(mode_string(0o010644), "prw-r--r--");
        assert_eq!(human_size(0), "0");
        assert_eq!(human_size(1023), "1023");
        assert_eq!(human_size(1024), "1.0K");
        assert_eq!(human_size(1025), "1.1K");
        assert_eq!(human_size(10 * 1024 - 1), "10K");
        assert_eq!(human_size(12 * 1024), "12K");
        assert_eq!(human_size(1024 * 1024 - 1), "1.0M");
        assert_eq!(human_size(1536 * 1024), "1.5M");
        assert_eq!(human_size(3 * 1024 * 1024 * 1024), "3.0G");
    }
}
