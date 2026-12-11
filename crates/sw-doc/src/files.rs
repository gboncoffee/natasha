//! Files on disk.

use std::ffi::OsStr;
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

/// What a file is, to be opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A document (`.sw`), written yet or not.
    Document,
    /// Text: UTF-8 without NUL bytes; or a file not written yet, neither a
    /// document nor a picture.
    Text,
    /// A picture, by its extension (see `docs::IMAGE_EXTENSIONS`), written
    /// yet or not.
    Image,
    Directory,
    /// Anything else (a PDF, a video): opened by the program the system has
    /// for it (see [`open_externally`]).
    Other,
}

/// How many bytes of a file are looked at to tell whether it is text.
const SAMPLE: usize = 8192;

/// What the file at `path` is (see [`Kind`]). A file that cannot be read is
/// text: reading it says why it cannot be.
pub fn kind(path: &Path) -> Kind {
    let ext = path.extension().and_then(OsStr::to_str).map(str::to_ascii_lowercase);
    let image = ext.as_deref().is_some_and(|e| crate::docs::IMAGE_EXTENSIONS.contains(&e));
    if ext.as_deref() == Some("sw") {
        return Kind::Document;
    }
    match std::fs::metadata(path) {
        Ok(m) if m.is_dir() => Kind::Directory,
        _ if image => Kind::Image,
        Err(_) => Kind::Text,
        Ok(_) if is_text(path) => Kind::Text,
        Ok(_) => Kind::Other,
    }
}

/// Whether a file reads as text: its first bytes are UTF-8 (but for a
/// character cut at their end), with no NUL.
fn is_text(path: &Path) -> bool {
    use std::io::Read;
    let Ok(file) = std::fs::File::open(path) else { return true };
    let mut sample = Vec::with_capacity(SAMPLE);
    if file.take(SAMPLE as u64).read_to_end(&mut sample).is_err() {
        return true;
    }
    if sample.contains(&0) {
        return false;
    }
    match std::str::from_utf8(&sample) {
        Ok(_) => true,
        Err(e) => e.error_len().is_none() && sample.len() == SAMPLE,
    }
}

/// Opens a file with the program the system has for it (`xdg-open`), apart
/// from this process (see [`spawn_detached`]).
pub fn open_externally(path: &Path) -> io::Result<()> {
    spawn_detached("xdg-open", &[path.as_os_str()])
}

/// Runs a program (found in `$PATH`, when its name has no `/`) with its
/// arguments, apart from this process, which neither waits for it nor keeps
/// it: forked twice, the process between them ending at once, it is left
/// to init, in a session of its own, reading and writing `/dev/null`.
/// Fails when it cannot be started (no such program, no process).
pub fn spawn_detached(program: &str, args: &[&OsStr]) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;
    let invalid = |what: &str| io::Error::new(io::ErrorKind::InvalidInput, format!("{what} has a NUL byte"));
    let exe = find_program(program).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("no program {program}")))?;
    let exe = CString::new(exe.as_os_str().as_bytes()).map_err(|_| invalid(program))?;
    let argv: Vec<CString> = std::iter::once(OsStr::new(program))
        .chain(args.iter().copied())
        .map(|a| CString::new(a.as_bytes()).map_err(|_| invalid(&a.to_string_lossy())))
        .collect::<io::Result<_>>()?;
    let mut ptrs: Vec<*const libc::c_char> = argv.iter().map(|a| a.as_ptr()).collect();
    ptrs.push(std::ptr::null());
    let null = std::fs::OpenOptions::new().read(true).write(true).open("/dev/null")?;
    let fd = null.as_raw_fd();
    // SAFETY: between forking and `execv` or `_exit`, the processes forked
    // only call functions safe to call there (async-signal-safe), on
    // memory made before forking.
    let child = unsafe { libc::fork() };
    if child == -1 {
        return Err(io::Error::last_os_error());
    }
    if child == 0 {
        unsafe {
            libc::setsid();
            match libc::fork() {
                0 => {
                    libc::dup2(fd, 0);
                    libc::dup2(fd, 1);
                    libc::dup2(fd, 2);
                    // Rust ignores SIGPIPE; the program need not.
                    libc::signal(libc::SIGPIPE, libc::SIG_DFL);
                    libc::execv(exe.as_ptr(), ptrs.as_ptr());
                    libc::_exit(127)
                }
                -1 => libc::_exit(1),
                _ => libc::_exit(0),
            }
        }
    }
    // The process between them ends at once: reaped, it is no zombie.
    let mut status = 0;
    loop {
        if unsafe { libc::waitpid(child, &mut status, 0) } != -1 {
            break;
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
    match libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0 {
        true => Ok(()),
        false => Err(io::Error::other(format!("cannot start {program}"))),
    }
}

/// The file of a program: its name, when it has a `/`, or else the first
/// executable file of that name in a directory of `$PATH`.
fn find_program(program: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    if program.contains('/') {
        return Some(PathBuf::from(program));
    }
    let executable = |p: &Path| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(program)).find(|p| executable(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("sw-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn files_are_documents_text_pictures_or_else() {
        let d = dir("kinds");
        let file = |name: &str, bytes: &[u8]| {
            let p = d.join(name);
            write(&p, bytes).unwrap();
            p
        };
        assert_eq!(kind(&file("a.sw", b"<h1>x</h1>")), Kind::Document);
        assert_eq!(kind(&d.join("new.sw")), Kind::Document);
        assert_eq!(kind(&file("main.rs", "fn main() {} // é\n".as_bytes())), Kind::Text);
        assert_eq!(kind(&file("LICENSE", b"MIT")), Kind::Text);
        assert_eq!(kind(&file("empty", b"")), Kind::Text);
        assert_eq!(kind(&d.join("not-yet.txt")), Kind::Text);
        assert_eq!(kind(&file("cat.PNG", b"\x89PNG")), Kind::Image);
        assert_eq!(kind(&d.join("not-yet.png")), Kind::Image);
        assert_eq!(kind(&file("doc.pdf", b"%PDF-1.4\n\x00\x01")), Kind::Other);
        assert_eq!(kind(&file("latin1.txt", b"caf\xe9\n")), Kind::Other);
        assert_eq!(kind(&d), Kind::Directory);
        // A character cut where the bytes looked at end is still text.
        let mut long = vec![b'a'; SAMPLE - 1];
        long.extend("é".as_bytes());
        assert_eq!(kind(&file("long.txt", &long)), Kind::Text);
    }

    #[test]
    fn programs_run_apart_and_are_not_waited_for() {
        let d = dir("spawn");
        let done = d.join("done");
        let script = format!("sleep 0.3; touch '{}'", done.display());
        let started = std::time::Instant::now();
        spawn_detached("sh", &[OsStr::new("-c"), OsStr::new(&script)]).unwrap();
        assert!(started.elapsed() < std::time::Duration::from_millis(250), "not waited for");
        assert!(!done.exists());
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !done.exists() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(done.exists(), "it ran");
        assert_eq!(spawn_detached("no-such-program-of-the-software", &[]).unwrap_err().kind(), io::ErrorKind::NotFound);
    }
}
