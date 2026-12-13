//! The trash, as freedesktop.org's Trash specification has it (where the
//! file managers of the desktop find what was thrown away, and put it
//! back): a file goes to the trash of the home directory
//! (`$XDG_DATA_HOME/Trash`, `~/.local/share/Trash`) when it is on the same
//! device, or else to that of the top of its device (`.Trash/$uid`, or
//! `.Trash-$uid`). It goes to its `files`, a file of information about it
//! (where it was, when it was thrown away) to its `info`.

use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

use crate::files;

/// The trash of the home directory.
pub fn home_trash() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from(".local/share"));
    data.join("Trash")
}

/// Moves the file (or the directory) at `path` to the trash: that of the
/// home directory when it is on the same device, or else that of the top
/// of its device. Returns where it went.
pub fn to_trash(path: &Path) -> io::Result<PathBuf> {
    let path = files::normalize(&std::path::absolute(path)?);
    let dev = std::fs::symlink_metadata(&path)?.dev();
    let home = home_trash();
    if device_of(&home) == Some(dev) {
        return trash_in(&path, &home, None);
    }
    let top = top_of(&path, dev);
    trash_in(&path, &top_trash(&top)?, Some(&top))
}

/// The device of the nearest directory that exists at or above `p`.
fn device_of(p: &Path) -> Option<u64> {
    p.ancestors().find_map(|a| std::fs::metadata(a).ok()).map(|m| m.dev())
}

/// The highest directory above `path` on the device `dev`.
fn top_of(path: &Path, dev: u64) -> PathBuf {
    let mut top = path.parent().unwrap_or(path).to_path_buf();
    while let Some(up) = top.parent() {
        if std::fs::metadata(up).map(|m| m.dev()).ok() != Some(dev) {
            break;
        }
        top = up.to_path_buf();
    }
    top
}

/// The trash of the device whose top is `top`: the user's in `.Trash`
/// when the administrator made it (a directory, not a link, sticky), or
/// else `.Trash-$uid`, made if need be.
fn top_trash(top: &Path) -> io::Result<PathBuf> {
    // SAFETY: getuid cannot fail.
    let uid = unsafe { libc::getuid() };
    let shared = top.join(".Trash");
    if let Ok(m) = std::fs::symlink_metadata(&shared)
        && m.is_dir()
        && m.mode() & 0o1000 != 0
    {
        let mine = shared.join(uid.to_string());
        if private_dir(&mine).is_ok() {
            return Ok(mine);
        }
    }
    let mine = top.join(format!(".Trash-{uid}"));
    private_dir(&mine)?;
    Ok(mine)
}

/// Makes a directory only its owner can use, unless it is there.
fn private_dir(dir: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(dir) {
        Ok(m) if m.is_dir() => Ok(()),
        Ok(_) => Err(io::Error::other(format!("{} is not a directory", dir.display()))),
        Err(_) => std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir),
    }
}

/// The `n`-th name for a file named `name` in the trash: itself, then
/// `a.2.txt`, `a.3.txt`…
fn numbered(name: &str, n: usize) -> String {
    if n == 1 {
        return name.to_string();
    }
    let (stem, ext) = files::split_extension(name);
    format!("{stem}.{n}{ext}")
}

/// A path as a URL writes it: its bytes but letters, digits, `-._~` and
/// `/` as `%XX`.
fn encode(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut out = String::new();
    for &b in path.as_os_str().as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Moves `path` (absolute) to the trash at `trash`: its file of
/// information first (reserving its name), then itself, under a name no
/// other there has. `top`: the trash is that of a device, whose top the
/// path written is relative to. Returns where it went.
pub fn trash_in(path: &Path, trash: &Path, top: Option<&Path>) -> io::Result<PathBuf> {
    let (files, info) = (trash.join("files"), trash.join("info"));
    private_dir(&files)?;
    private_dir(&info)?;
    let name = path.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, format!("{} has no name", path.display())))?;
    let name = name.to_string_lossy();
    let written = top.and_then(|t| path.strip_prefix(t).ok()).unwrap_or(path);
    let date = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S");
    let text = format!("[Trash Info]\nPath={}\nDeletionDate={date}\n", encode(written));
    let mut n = 1;
    loop {
        let candidate = numbered(&name, n);
        n += 1;
        let to = files.join(&candidate);
        if std::fs::symlink_metadata(&to).is_ok() {
            continue;
        }
        let info_file = info.join(format!("{candidate}.trashinfo"));
        let mut f = match std::fs::OpenOptions::new().write(true).create_new(true).open(&info_file) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        if let Err(e) = f.write_all(text.as_bytes()).and_then(|_| std::fs::rename(path, &to)) {
            let _ = std::fs::remove_file(&info_file);
            return Err(e);
        }
        return Ok(to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_go_to_the_trash_with_where_they_were() {
        let d = std::env::temp_dir().join(format!("natasha-trash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let trash = d.join("Trash");
        std::fs::create_dir_all(d.join("my dir/sub")).unwrap();
        std::fs::write(d.join("a.txt"), "one").unwrap();
        let went = trash_in(&d.join("a.txt"), &trash, None).unwrap();
        assert_eq!(went, trash.join("files/a.txt"));
        assert!(!d.join("a.txt").exists());
        assert_eq!(std::fs::read_to_string(&went).unwrap(), "one");
        let info = std::fs::read_to_string(trash.join("info/a.txt.trashinfo")).unwrap();
        assert!(info.starts_with(&format!("[Trash Info]\nPath={}/a.txt\nDeletionDate=", d.display())), "{info}");
        // Another of the same name goes under another name.
        std::fs::write(d.join("a.txt"), "two").unwrap();
        assert_eq!(trash_in(&d.join("a.txt"), &trash, None).unwrap(), trash.join("files/a.2.txt"));
        assert!(trash.join("info/a.2.txt.trashinfo").exists());
        // A directory, whole; on a device's trash, the path is relative to its top.
        let went = trash_in(&d.join("my dir"), &trash, Some(&d)).unwrap();
        assert!(went.join("sub").is_dir());
        let info = std::fs::read_to_string(trash.join("info/my dir.trashinfo")).unwrap();
        assert!(info.contains("\nPath=my%20dir\n"), "{info}");
        let _ = std::fs::remove_dir_all(&d);
    }
}
