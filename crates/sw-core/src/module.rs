//! Modules: where an import finds its source.
//!
//! Every document is a module, and every module is a document: a `.sw` file.
//! `let name = import "path";` binds the module at `path` to `name`, and its
//! definitions are reached as `name.x`. The path is resolved like a path in a
//! shell:
//!
//! * `/a/b` is absolute;
//! * `./a/b` (or `../a/b`) is relative to the directory of the importing
//!   document;
//! * anything else, `a/b`, is relative to the library directory,
//!   `../lib/sw` from the directory of the program (see [`lib_dir`]): the
//!   standard library is `std/…` there.
//!
//! The `.sw` extension is added when the path does not end with it.
//! `builtin` is the virtual module of builtin functions.

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Identity of a module.
#[derive(Clone, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum ModKey {
    /// The document being edited.
    Root,
    Builtin,
    /// A module file, by its (canonical, when it exists) path.
    File(PathBuf),
}

impl fmt::Display for ModKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ModKey::Root => write!(f, "the document"),
            ModKey::Builtin => write!(f, "builtin"),
            // A library module is named as it is imported.
            ModKey::File(p) => match p.strip_prefix(lib_dir()) {
                Ok(rel) => write!(f, "{}", rel.with_extension("").display()),
                Err(_) => write!(f, "{}", p.display()),
            },
        }
    }
}

/// The library directory: `$SW_LIB` if set; else `../lib/sw` from the
/// directory of the running program, if it exists; else the `lib/sw` of the
/// source tree the program was built from (running from `target/`).
pub fn lib_dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::var_os("SW_LIB").map(PathBuf::from).or_else(|| {
            let exe = std::env::current_exe().ok()?;
            let dir = exe.parent()?.join("../lib/sw");
            dir.is_dir().then_some(dir)
        });
        let dir = dir.unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../lib/sw")));
        std::fs::canonicalize(&dir).unwrap_or(dir)
    })
}

/// The standard library's prelude, implicitly imported by every module.
pub fn prelude() -> ModKey {
    key_of("std/prelude", None)
}

/// The editor, whose items every document being edited gets.
pub fn editor() -> ModKey {
    key_of("std/editor", None)
}

/// The module `path` refers to, imported from a module in the directory
/// `base` (`None`: the current directory).
pub fn key_of(path: &str, base: Option<&Path>) -> ModKey {
    if path == "builtin" {
        return ModKey::Builtin;
    }
    // A name with a protocol (see `files`) is absolute.
    let mut p = if crate::files::protocol(Path::new(path)).is_some() {
        PathBuf::from(path)
    } else if path.starts_with('/') {
        PathBuf::from(path)
    } else if path.starts_with("./") || path.starts_with("../") {
        base.map_or_else(PathBuf::new, Path::to_path_buf).join(path)
    } else {
        lib_dir().join(path)
    };
    if p.extension().is_none_or(|e| e != "sw") {
        let mut s = OsString::from(p);
        s.push(".sw");
        p = PathBuf::from(s);
    }
    if crate::files::protocol(&p).is_some() {
        return ModKey::File(crate::files::normalize(&p));
    }
    ModKey::File(std::fs::canonicalize(&p).unwrap_or(p))
}

/// Where a module's source is: its file, and its text.
pub struct Source {
    pub path: PathBuf,
    pub text: String,
}

pub fn source(key: &ModKey) -> Result<Source, String> {
    match key {
        ModKey::Root | ModKey::Builtin => Err(format!("{key} has no source")),
        ModKey::File(p) => {
            let text = crate::files::read_text(p).map_err(|e| format!("cannot read module {e}"))?;
            Ok(Source { path: p.clone(), text })
        }
    }
}
