//! What some languages say of their code beyond its grammar, for editing it
//! by its structure (see `tree`): the categories of their nodes (what is an
//! expression, a statement, a type…), what separates the nodes of their
//! lists, and their templates (see `templates`).
//!
//! The categories of a grammar that declares supertypes (Rust's, Go's,
//! C's: `_expression`, `_statement`…) are those, each holding every kind
//! under it; one that does not (SystemVerilog's) names them.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::Lang;
use crate::templates::Template;

mod c;
mod go;
mod rust;
mod systemverilog;

/// What a language says of its code.
pub(crate) struct Semantics {
    pub templates: &'static [Template],
    /// The kinds of nodes holding lists, and what separates their
    /// elements, used when a list has a single one (a line break goes on
    /// with the indentation of the element).
    pub lists: &'static [(&'static str, &'static str)],
    /// Categories of kinds, for a grammar without supertypes: each a name
    /// and its kinds.
    pub categories: &'static [(&'static str, &'static [&'static str])],
}

pub(crate) fn semantics(lang: Lang) -> Option<&'static Semantics> {
    match lang {
        Lang::C => Some(&c::SEMANTICS),
        Lang::Go => Some(&go::SEMANTICS),
        Lang::Rust => Some(&rust::SEMANTICS),
        Lang::SystemVerilog => Some(&systemverilog::SEMANTICS),
        _ => None,
    }
}

/// What separates the elements of a node of kind `kind` holding a list, in
/// `lang`.
pub(crate) fn list_separator(lang: Lang, kind: &str) -> Option<&'static str> {
    semantics(lang)?.lists.iter().find(|(k, _)| *k == kind).map(|(_, s)| *s)
}

/// The categories of the kinds of nodes of `lang`, each a bit: by kind,
/// the set of those it is in. `None`: the language says none.
pub(crate) fn categories(lang: Lang) -> Option<&'static HashMap<String, u64>> {
    const LANGS: [Lang; 4] = [Lang::C, Lang::Go, Lang::Rust, Lang::SystemVerilog];
    static TABLES: [OnceLock<HashMap<String, u64>>; 4] = [const { OnceLock::new() }; 4];
    let i = LANGS.iter().position(|l| *l == lang)?;
    let s = semantics(lang)?;
    Some(TABLES[i].get_or_init(|| {
        let mut out: HashMap<String, u64> = HashMap::new();
        if !s.categories.is_empty() {
            for (bit, (_, kinds)) in s.categories.iter().enumerate() {
                for k in *kinds {
                    *out.entry(k.to_string()).or_default() |= 1 << bit;
                }
            }
            return out;
        }
        let language = lang.language();
        for (bit, &sup) in language.supertypes().iter().enumerate().take(64) {
            // Its kinds, through the supertypes under it.
            let mut todo = vec![sup];
            let mut seen = vec![];
            while let Some(t) = todo.pop() {
                if seen.contains(&t) {
                    continue;
                }
                seen.push(t);
                for &k in language.subtypes_for_supertype(t) {
                    if language.node_kind_is_supertype(k) {
                        todo.push(k);
                    } else if let Some(name) = language.node_kind_for_id(k) {
                        *out.entry(name.to_string()).or_default() |= 1 << bit;
                    }
                }
            }
        }
        out
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every kind the tables name is one of the grammar's.
    #[test]
    fn kinds_are_the_grammars() {
        for lang in Lang::all() {
            let Some(s) = semantics(lang) else { continue };
            let language = lang.language();
            let kinds = s.lists.iter().map(|(k, _)| *k).chain(s.categories.iter().flat_map(|(_, ks)| ks.iter().copied()));
            for k in kinds {
                assert_ne!(language.id_for_node_kind(k, true), 0, "{}: no kind {k}", lang.name());
            }
        }
    }

    #[test]
    fn categories_come_from_supertypes_or_tables() {
        let rust = categories(Lang::Rust).unwrap();
        let (call, ident, block) = (rust["call_expression"], rust["identifier"], rust["block"]);
        assert!(call & ident != 0 && call & block != 0);
        assert!(!rust.contains_key("arguments"));
        let go = categories(Lang::Go).unwrap();
        assert!(go["call_expression"] & go["identifier"] != 0);
        let c = categories(Lang::C).unwrap();
        assert!(c["if_statement"] & c["return_statement"] != 0);
        let sv = categories(Lang::SystemVerilog).unwrap();
        assert!(sv["statement_or_null"] & sv["statement_item"] != 0);
    }
}
