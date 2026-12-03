//! Modules: where an import finds its source.
//!
//! * `builtin` is the virtual module of builtin functions;
//! * `std.a.b` is a module of the standard library, embedded in the binary
//!   (or read from the directory in the `SW_STD` environment variable, to work
//!   on the standard library without rebuilding);
//! * anything else, `a.b`, is the file `a/b.sw` next to the importing one.

use std::fmt;
use std::path::{Path, PathBuf};

/// Identity of a module.
#[derive(Clone, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum ModKey {
    /// The document being edited.
    Root,
    Builtin,
    /// A standard library module, by its name after `std.`.
    Std(String),
    /// A module file, by its path.
    File(PathBuf),
}

impl fmt::Display for ModKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ModKey::Root => write!(f, "the document"),
            ModKey::Builtin => write!(f, "builtin"),
            ModKey::Std(n) => write!(f, "std.{n}"),
            ModKey::File(p) => write!(f, "{}", p.display()),
        }
    }
}

/// The standard library embedded in the binary.
const STD: &[(&str, &str)] = &[
    ("prelude", include_str!("../std/prelude.sw")),
    ("list", include_str!("../std/list.sw")),
    ("option", include_str!("../std/option.sw")),
    ("result", include_str!("../std/result.sw")),
    ("text", include_str!("../std/text.sw")),
    ("hypertext", include_str!("../std/hypertext.sw")),
    ("hypertext.render", include_str!("../std/hypertext/render.sw")),
    ("fs", include_str!("../std/fs.sw")),
    ("editor", include_str!("../std/editor.sw")),
];

/// Names of the standard library modules (after `std.`).
pub fn std_modules() -> impl Iterator<Item = &'static str> {
    STD.iter().map(|(n, _)| *n)
}

/// The module an import path refers to, from a module in `base`.
pub fn key_of(path: &[String], base: Option<&Path>) -> ModKey {
    match path {
        [b] if b == "builtin" => ModKey::Builtin,
        [s, rest @ ..] if s == "std" && !rest.is_empty() => ModKey::Std(rest.join(".")),
        _ => {
            let mut p = base.map_or_else(PathBuf::new, Path::to_path_buf);
            p.extend(path);
            p.set_extension("sw");
            ModKey::File(std::fs::canonicalize(&p).unwrap_or(p))
        }
    }
}

/// Where a module's source is: its file, if it has one, and its text.
pub struct Source {
    pub path: Option<PathBuf>,
    pub text: String,
}

pub fn source(key: &ModKey) -> Result<Source, String> {
    match key {
        ModKey::Root | ModKey::Builtin => Err(format!("{key} has no source")),
        ModKey::Std(name) => {
            if let Some(dir) = std::env::var_os("SW_STD") {
                let mut p = PathBuf::from(dir);
                p.extend(name.split('.'));
                p.set_extension("sw");
                let text = std::fs::read_to_string(&p).map_err(|e| format!("std.{name}: {}: {e}", p.display()))?;
                return Ok(Source { path: Some(p), text });
            }
            STD.iter()
                .find(|(n, _)| n == name)
                .map(|(_, text)| Source { path: None, text: text.to_string() })
                .ok_or_else(|| format!("there is no module `std.{name}`"))
        }
        ModKey::File(p) => {
            let text = std::fs::read_to_string(p).map_err(|e| format!("cannot read module {}: {e}", p.display()))?;
            Ok(Source { path: Some(p.clone()), text })
        }
    }
}
