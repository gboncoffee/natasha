//! The highlighting of code, by tree-sitter: what each piece of a block of
//! code is (a keyword, a string, a comment…), in the languages The
//! Software knows.
//!
//! A language is named as blocks of code name theirs (`rust`, `sh`, `py`…,
//! see [`Lang::from_name`]) or known by the extension of a file
//! ([`Lang::from_path`]). [`highlight`] parses a text in it and says what
//! each of its pieces is, as a [`Highlight`]: what the host draws in a
//! color of its own. Code in another language inside it (the script of a
//! page of HTML, a block of code of Markdown) is highlighted in its own.
//!
//! Its structure is read too: [`Tree`] says what the nodes of a text are,
//! by their byte ranges (what is around a piece, what is in it, what is
//! beside it), for editing code by its structure; [`templates`] are what a
//! word typed in code expands to, in the languages that have them (see
//! `langs`).

mod langs;
mod templates;
mod tree;

pub use templates::{Expanded, Template, rebase, templates};
pub use tree::Tree;

use std::cell::RefCell;
use std::ops::Range;
use std::path::Path;
use std::sync::OnceLock;

use tree_sitter::Language;
use tree_sitter_highlight::{HighlightConfiguration, HighlightEvent, Highlighter};

/// What a piece of code is, as far as its color goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Highlight {
    Comment,
    Keyword,
    String,
    /// An escape in a string (`\n`), a pattern, an interpolation's markers.
    Escape,
    /// Numbers, booleans and named constants.
    Constant,
    /// Functions and macros.
    Function,
    /// Types, constructors and modules.
    Type,
    /// The name of a tag (of HTML).
    Tag,
    /// Attributes (of HTML, of Rust).
    Attribute,
    /// Fields and properties.
    Property,
    Operator,
    Label,
    /// Variables of the language itself (`self`, `this`).
    Builtin,
    /// What a diff adds.
    Added,
    /// What a diff removes.
    Removed,
    /// A title (of Markdown).
    Heading,
}

/// The names of captures of the queries that are highlighted, as
/// `tree_sitter_highlight` matches them (a capture `function.method.call`
/// is `function.method`, the longest of these it holds, or the first of
/// those as long), each with what it is: `None` is code shown as it is,
/// which pieces inside other highlighted ones (an interpolation in a
/// string) can be. (`none`, which Markdown gives its blocks of code, is
/// not among them: it would hide the highlights of the language injected
/// there, which start before it.)
const NAMES: &[(&str, Option<Highlight>)] = {
    use Highlight::*;
    &[
        ("comment", Some(Comment)),
        ("keyword", Some(Keyword)),
        ("conditional", Some(Keyword)),
        ("repeat", Some(Keyword)),
        ("include", Some(Keyword)),
        ("import", Some(Keyword)),
        ("storageclass", Some(Keyword)),
        ("preproc", Some(Keyword)),
        ("type.qualifier", Some(Keyword)),
        ("charset", Some(Keyword)),
        ("media", Some(Keyword)),
        ("keyframes", Some(Keyword)),
        ("supports", Some(Keyword)),
        ("string", Some(String)),
        ("character", Some(String)),
        ("string.special", Some(Escape)),
        ("string.special.symbol", Some(Constant)),
        ("string.special.key", Some(Property)),
        ("escape", Some(Escape)),
        ("string.escape", Some(Escape)),
        ("number", Some(Constant)),
        ("float", Some(Constant)),
        ("boolean", Some(Constant)),
        ("constant", Some(Constant)),
        ("constant.builtin", Some(Constant)),
        ("function", Some(Function)),
        ("method", Some(Function)),
        ("type", Some(Type)),
        ("constructor", Some(Type)),
        ("module", Some(Type)),
        ("namespace", Some(Type)),
        ("tag", Some(Tag)),
        ("attribute", Some(Attribute)),
        ("property", Some(Property)),
        ("field", Some(Property)),
        ("variable.member", Some(Property)),
        ("operator", Some(Operator)),
        ("punctuation.special", Some(Operator)),
        ("label", Some(Label)),
        ("variable.builtin", Some(Builtin)),
        ("diff.plus", Some(Added)),
        ("diff.minus", Some(Removed)),
        ("text.title", Some(Heading)),
        ("text.literal", Some(String)),
        ("text.uri", Some(Function)),
        ("text.reference", Some(Label)),
        ("variable", None),
        ("parameter", None),
        ("punctuation", None),
        ("delimiter", None),
        ("embedded", None),
        ("error", None),
    ]
};

/// Captures of the queries left without a highlight on purpose: Markdown's
/// blocks of code (see [`NAMES`]), and its emphasis, which has no color.
const UNHIGHLIGHTED: &[&str] = &["none", "text.emphasis", "text.strong"];

/// A language whose code can be highlighted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Bash,
    C,
    Cpp,
    Css,
    Diff,
    Go,
    Haskell,
    Html,
    Java,
    JavaScript,
    Json,
    Lua,
    Markdown,
    /// The text inside the blocks of Markdown (its emphasis, its links),
    /// highlighted only inside them.
    MarkdownInline,
    Python,
    Ruby,
    Rust,
    Sql,
    SystemVerilog,
    Toml,
    TypeScript,
    Tsx,
    Yaml,
}

/// A language: the names blocks of code give it (its own first) and the
/// extensions of its files (the usual one first).
struct Row {
    lang: Lang,
    names: &'static [&'static str],
    extensions: &'static [&'static str],
}

const LANGS: &[Row] = {
    use Lang::*;
    &[
        Row { lang: Bash, names: &["bash", "sh", "shell", "zsh", "dash", "ksh"], extensions: &["sh", "bash", "zsh"] },
        Row { lang: C, names: &["c", "h"], extensions: &["c", "h"] },
        Row { lang: Cpp, names: &["cpp", "c++", "cc", "cxx", "hpp", "hh", "hxx"], extensions: &["cpp", "cc", "cxx", "c++", "hpp", "hh", "hxx"] },
        Row { lang: Css, names: &["css"], extensions: &["css"] },
        Row { lang: Diff, names: &["diff", "patch"], extensions: &["diff", "patch"] },
        Row { lang: Go, names: &["go", "golang"], extensions: &["go"] },
        Row { lang: Haskell, names: &["haskell", "hs"], extensions: &["hs"] },
        Row { lang: Html, names: &["html", "htm", "xhtml"], extensions: &["html", "htm", "xhtml"] },
        Row { lang: Java, names: &["java"], extensions: &["java"] },
        Row { lang: JavaScript, names: &["javascript", "js", "mjs", "cjs", "jsx", "node"], extensions: &["js", "mjs", "cjs", "jsx"] },
        Row { lang: Json, names: &["json", "jsonc"], extensions: &["json", "jsonc"] },
        Row { lang: Lua, names: &["lua"], extensions: &["lua"] },
        Row { lang: Markdown, names: &["markdown", "md"], extensions: &["md", "markdown"] },
        Row { lang: MarkdownInline, names: &["markdown_inline"], extensions: &[] },
        Row { lang: Python, names: &["python", "py", "python3"], extensions: &["py", "pyi"] },
        Row { lang: Ruby, names: &["ruby", "rb"], extensions: &["rb"] },
        Row { lang: Rust, names: &["rust", "rs"], extensions: &["rs"] },
        Row { lang: Sql, names: &["sql"], extensions: &["sql"] },
        Row { lang: SystemVerilog, names: &["systemverilog", "sv", "svh", "verilog"], extensions: &["sv", "svh", "v", "vh"] },
        Row { lang: Toml, names: &["toml"], extensions: &["toml"] },
        Row { lang: TypeScript, names: &["typescript", "ts"], extensions: &["ts", "mts", "cts"] },
        Row { lang: Tsx, names: &["tsx"], extensions: &["tsx"] },
        Row { lang: Yaml, names: &["yaml", "yml"], extensions: &["yaml", "yml"] },
    ]
};

impl Lang {
    /// Every language, in order.
    pub fn all() -> impl Iterator<Item = Lang> {
        LANGS.iter().map(|r| r.lang)
    }

    fn row(self) -> &'static Row {
        LANGS.iter().find(|r| r.lang == self).expect("every language has a row")
    }

    /// The language a block of code names (`rust`, `rs`, `sh`; any case).
    pub fn from_name(name: &str) -> Option<Lang> {
        let name = name.trim().to_ascii_lowercase();
        LANGS.iter().find(|r| r.names.contains(&name.as_str())).map(|r| r.lang)
    }

    /// The language of a file, by its extension (`src/main.rs`).
    pub fn from_path(path: &Path) -> Option<Lang> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        LANGS.iter().find(|r| r.extensions.contains(&ext.as_str())).map(|r| r.lang)
    }

    /// Its own name (`rust`).
    pub fn name(self) -> &'static str {
        self.row().names[0]
    }

    /// The usual extension of its files (`rs`), if it has files.
    pub fn extension(self) -> Option<&'static str> {
        self.row().extensions.first().copied()
    }

    /// Its grammar and its queries: what it highlights, what other
    /// languages are in it, and its local variables.
    fn grammar(self) -> (Language, String, String, String) {
        use Lang::*;
        let s = |q: &[&str]| q.concat();
        let (language, highlights, injections, locals): (Language, String, String, String) = match self {
            Bash => (tree_sitter_bash::LANGUAGE.into(), s(&[tree_sitter_bash::HIGHLIGHT_QUERY]), s(&[]), s(&[])),
            C => (tree_sitter_c::LANGUAGE.into(), s(&[tree_sitter_c::HIGHLIGHT_QUERY]), s(&[]), s(&[])),
            // C++'s highlights are C's, then its own (which win).
            Cpp => (tree_sitter_cpp::LANGUAGE.into(), s(&[tree_sitter_c::HIGHLIGHT_QUERY, tree_sitter_cpp::HIGHLIGHT_QUERY]), s(&[]), s(&[])),
            Css => (tree_sitter_css::LANGUAGE.into(), s(&[tree_sitter_css::HIGHLIGHTS_QUERY]), s(&[]), s(&[])),
            Diff => (tree_sitter_diff::LANGUAGE.into(), s(&[include_str!("../queries/diff/highlights.scm")]), s(&[]), s(&[])),
            Go => (tree_sitter_go::LANGUAGE.into(), s(&[tree_sitter_go::HIGHLIGHTS_QUERY]), s(&[]), s(&[])),
            Haskell => (
                tree_sitter_haskell::LANGUAGE.into(),
                s(&[tree_sitter_haskell::HIGHLIGHTS_QUERY]),
                s(&[tree_sitter_haskell::INJECTIONS_QUERY]),
                s(&[tree_sitter_haskell::LOCALS_QUERY]),
            ),
            Html => (tree_sitter_html::LANGUAGE.into(), s(&[tree_sitter_html::HIGHLIGHTS_QUERY]), s(&[tree_sitter_html::INJECTIONS_QUERY]), s(&[])),
            Java => (tree_sitter_java::LANGUAGE.into(), s(&[tree_sitter_java::HIGHLIGHTS_QUERY]), s(&[]), s(&[])),
            JavaScript => (
                tree_sitter_javascript::LANGUAGE.into(),
                s(&[tree_sitter_javascript::HIGHLIGHT_QUERY, tree_sitter_javascript::JSX_HIGHLIGHT_QUERY]),
                s(&[tree_sitter_javascript::INJECTIONS_QUERY]),
                s(&[tree_sitter_javascript::LOCALS_QUERY]),
            ),
            Json => (tree_sitter_json::LANGUAGE.into(), s(&[tree_sitter_json::HIGHLIGHTS_QUERY]), s(&[]), s(&[])),
            Lua => (
                tree_sitter_lua::LANGUAGE.into(),
                s(&[tree_sitter_lua::HIGHLIGHTS_QUERY]),
                s(&[tree_sitter_lua::INJECTIONS_QUERY]),
                s(&[tree_sitter_lua::LOCALS_QUERY]),
            ),
            Markdown => (tree_sitter_md::LANGUAGE.into(), s(&[tree_sitter_md::HIGHLIGHT_QUERY_BLOCK]), s(&[tree_sitter_md::INJECTION_QUERY_BLOCK]), s(&[])),
            MarkdownInline => (
                tree_sitter_md::INLINE_LANGUAGE.into(),
                s(&[tree_sitter_md::HIGHLIGHT_QUERY_INLINE]),
                s(&[tree_sitter_md::INJECTION_QUERY_INLINE]),
                s(&[]),
            ),
            Python => (tree_sitter_python::LANGUAGE.into(), s(&[tree_sitter_python::HIGHLIGHTS_QUERY]), s(&[]), s(&[])),
            Ruby => (tree_sitter_ruby::LANGUAGE.into(), s(&[tree_sitter_ruby::HIGHLIGHTS_QUERY]), s(&[]), s(&[tree_sitter_ruby::LOCALS_QUERY])),
            Rust => (tree_sitter_rust::LANGUAGE.into(), s(&[tree_sitter_rust::HIGHLIGHTS_QUERY]), s(&[tree_sitter_rust::INJECTIONS_QUERY]), s(&[])),
            Sql => (tree_sitter_sequel::LANGUAGE.into(), s(&[tree_sitter_sequel::HIGHLIGHTS_QUERY]), s(&[]), s(&[])),
            SystemVerilog => {
                (tree_sitter_systemverilog::LANGUAGE.into(), s(&[include_str!("../queries/systemverilog/highlights.scm")]), s(&[]), s(&[]))
            }
            Toml => (tree_sitter_toml_ng::LANGUAGE.into(), s(&[tree_sitter_toml_ng::HIGHLIGHTS_QUERY]), s(&[]), s(&[])),
            // TypeScript's highlights are JavaScript's, then its own (which win).
            TypeScript => (
                tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
                s(&[tree_sitter_javascript::HIGHLIGHT_QUERY, tree_sitter_typescript::HIGHLIGHTS_QUERY]),
                s(&[tree_sitter_javascript::INJECTIONS_QUERY]),
                s(&[tree_sitter_javascript::LOCALS_QUERY, tree_sitter_typescript::LOCALS_QUERY]),
            ),
            Tsx => (
                tree_sitter_typescript::LANGUAGE_TSX.into(),
                s(&[tree_sitter_javascript::HIGHLIGHT_QUERY, tree_sitter_javascript::JSX_HIGHLIGHT_QUERY, tree_sitter_typescript::HIGHLIGHTS_QUERY]),
                s(&[tree_sitter_javascript::INJECTIONS_QUERY]),
                s(&[tree_sitter_javascript::LOCALS_QUERY, tree_sitter_typescript::LOCALS_QUERY]),
            ),
            Yaml => (tree_sitter_yaml::LANGUAGE.into(), s(&[tree_sitter_yaml::HIGHLIGHTS_QUERY]), s(&[]), s(&[])),
        };
        (language, without_spelling(&highlights), injections, locals)
    }

    /// Its grammar, made once.
    pub(crate) fn language(self) -> Language {
        const N: usize = LANGS.len();
        static LANGUAGES: [OnceLock<Language>; N] = [const { OnceLock::new() }; N];
        let i = LANGS.iter().position(|r| r.lang == self).expect("every language has a row");
        LANGUAGES[i].get_or_init(|| self.grammar().0).clone()
    }

    /// Its configuration of highlighting, made once (`None`: its queries do
    /// not read, see [`Lang::check`]).
    fn config(self) -> Option<&'static HighlightConfiguration> {
        const N: usize = LANGS.len();
        static CONFIGS: [OnceLock<Option<HighlightConfiguration>>; N] = [const { OnceLock::new() }; N];
        let i = LANGS.iter().position(|r| r.lang == self)?;
        CONFIGS[i].get_or_init(|| self.configure().ok()).as_ref()
    }

    fn configure(self) -> Result<HighlightConfiguration, String> {
        let (language, highlights, injections, locals) = self.grammar();
        let mut config = HighlightConfiguration::new(language, self.name(), &highlights, &injections, &locals).map_err(|e| format!("{}: {e}", self.name()))?;
        config.configure(&NAMES.iter().map(|(n, _)| *n).collect::<Vec<_>>());
        Ok(config)
    }

    /// Whether its queries read (why not, when they do not).
    pub fn check(self) -> Result<(), String> {
        self.configure().map(|_| ())
    }

    /// The names of the captures of its highlights that are not highlighted
    /// (neither colored nor shown as they are): those this crate does not
    /// know, but for those of [`UNHIGHLIGHTED`].
    pub fn unknown_captures(self) -> Vec<String> {
        let (language, highlights, ..) = self.grammar();
        let Ok(query) = tree_sitter::Query::new(&language, &highlights) else { return vec![] };
        query
            .capture_names()
            .iter()
            .filter(|n| !n.starts_with('_') && !UNHIGHLIGHTED.contains(n))
            .filter(|n| {
                let parts: Vec<&str> = n.split('.').collect();
                !NAMES.iter().any(|(name, _)| name.split('.').all(|p| parts.contains(&p)))
            })
            .map(|n| n.to_string())
            .collect()
    }
}

/// The usual extension of the files of the language a block of code names
/// (`rs` for `rust`), when it has one.
pub fn extension(lang: &str) -> Option<&'static str> {
    Lang::from_name(lang)?.extension()
}

/// A query without the captures that only say what to check the spelling
/// of (`@spell`, `@nospell`): taken for highlights, they would undo those of
/// the nodes they are on.
fn without_spelling(query: &str) -> String {
    let mut out = String::with_capacity(query.len());
    let mut rest = query;
    while let Some(i) = rest.find('@') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let name_len = after.find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.' || c == '-')).unwrap_or(after.len());
        let name = &after[..name_len];
        if name != "spell" && name != "nospell" {
            out.push('@');
            out.push_str(name);
        }
        rest = &after[name_len..];
    }
    out.push_str(rest);
    out
}

thread_local! {
    static HIGHLIGHTER: RefCell<Highlighter> = RefCell::new(Highlighter::new());
}

/// What the pieces of `text`, code in `lang`, are: byte ranges, in order and
/// apart, each with what it is (the innermost highlight of its piece). The
/// rest is shown as it is. Code that does not parse is highlighted as far
/// as it does; a language whose queries do not read highlights nothing.
pub fn highlight(lang: Lang, text: &str) -> Vec<(Range<usize>, Highlight)> {
    let Some(config) = lang.config() else { return vec![] };
    HIGHLIGHTER.with(|h| {
        let mut h = h.borrow_mut();
        let Ok(events) = h.highlight(config, text.as_bytes(), None, None, |name| Lang::from_name(name).and_then(Lang::config)) else {
            return vec![];
        };
        let mut out: Vec<(Range<usize>, Highlight)> = vec![];
        let mut stack: Vec<Option<Highlight>> = vec![];
        for event in events {
            match event {
                Ok(HighlightEvent::HighlightStart(i)) => stack.push(NAMES.get(i.0).and_then(|(_, h)| *h)),
                Ok(HighlightEvent::HighlightEnd) => {
                    stack.pop();
                }
                Ok(HighlightEvent::Source { start, end }) => {
                    let Some(Some(class)) = stack.last().copied() else { continue };
                    if start >= end {
                        continue;
                    }
                    match out.last_mut() {
                        Some((r, c)) if r.end == start && *c == class => r.end = end,
                        _ => out.push((start..end, class)),
                    }
                }
                Err(_) => return vec![],
            }
        }
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sample of code of each language, and a piece of it with what it is.
    const SAMPLES: &[(Lang, &str, &str, Highlight)] = {
        use Highlight::*;
        use Lang::*;
        &[
            (Bash, "# hi\necho \"a\" | grep b\n", "# hi", Comment),
            (C, "int main(void) { return 0; } // x\n", "return", Keyword),
            (Cpp, "class A { public: int x; };\n", "class", Keyword),
            (Css, "a { color: red; }\n", "color", Property),
            (Diff, "--- a\n+++ b\n@@ -1 +1 @@\n-old\n+new\n", "+new", Added),
            (Go, "package main\nfunc main() {}\n", "func", Keyword),
            (Haskell, "main :: IO ()\nmain = putStrLn \"hi\"\n", "\"hi\"", String),
            (Html, "<p class=\"x\">hi</p>\n", "p", Tag),
            (Java, "class A { void f() { return; } }\n", "class", Keyword),
            (JavaScript, "const a = \"s\";\n", "const", Keyword),
            (Json, "{\"a\": 1}\n", "1", Constant),
            (Lua, "local x = 1\n", "local", Keyword),
            (Markdown, "# Title\n\ntext\n", "Title", Heading),
            (Python, "def f():\n    return 1\n", "def", Keyword),
            (Ruby, "def f\n  :sym\nend\n", "def", Keyword),
            (Rust, "fn main() { let x = 1; }\n", "fn", Keyword),
            (Sql, "SELECT a FROM t;\n", "SELECT", Keyword),
            (SystemVerilog, "module m; endmodule\n", "module", Keyword),
            (Toml, "[package]\nname = \"x\"\n", "\"x\"", String),
            (TypeScript, "interface A { x: number }\n", "interface", Keyword),
            (Tsx, "const a = <div>hi</div>;\n", "const", Keyword),
            (Yaml, "a: 1 # c\n", "# c", Comment),
        ]
    };

    /// What the piece `piece` of `text` is highlighted as.
    fn class_of(lang: Lang, text: &str, piece: &str) -> Option<Highlight> {
        let at = text.find(piece).expect("the piece is in the sample");
        highlight(lang, text).into_iter().find(|(r, _)| r.start <= at && at < r.end).map(|(_, c)| c)
    }

    #[test]
    fn every_language_reads_its_queries_and_highlights() {
        let mut failures = vec![];
        for lang in Lang::all().filter(|l| *l != Lang::MarkdownInline) {
            if let Err(e) = lang.check() {
                failures.push(e);
                continue;
            }
            let Some(&(_, text, piece, class)) = SAMPLES.iter().find(|s| s.0 == lang) else {
                failures.push(format!("{}: no sample", lang.name()));
                continue;
            };
            let got = class_of(lang, text, piece);
            if got != Some(class) {
                failures.push(format!("{}: {piece:?} is {got:?}, not {class:?}", lang.name()));
            }
        }
        assert!(Lang::MarkdownInline.check().is_ok());
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn every_capture_is_known() {
        let unknown: Vec<String> = Lang::all().flat_map(|l| l.unknown_captures().into_iter().map(move |c| format!("{}: {c}", l.name()))).collect();
        assert!(unknown.is_empty(), "{unknown:#?}");
    }

    #[test]
    fn names_and_extensions() {
        assert_eq!(Lang::from_name("rs"), Some(Lang::Rust));
        assert_eq!(Lang::from_name(" Rust "), Some(Lang::Rust));
        assert_eq!(Lang::from_name("sh"), Some(Lang::Bash));
        assert_eq!(Lang::from_name("zsh"), Some(Lang::Bash));
        assert_eq!(Lang::from_name("c++"), Some(Lang::Cpp));
        assert_eq!(Lang::from_name("systemverilog"), Some(Lang::SystemVerilog));
        assert_eq!(Lang::from_name("text"), None);
        assert_eq!(Lang::from_path(Path::new("Cargo.toml")), Some(Lang::Toml));
        assert_eq!(Lang::from_path(Path::new("src/x.SV")), Some(Lang::SystemVerilog));
        assert_eq!(Lang::from_path(Path::new("Makefile")), None);
        assert_eq!(extension("rust"), Some("rs"));
        assert_eq!(extension("sh"), Some("sh"));
        assert_eq!(extension("python"), Some("py"));
        assert_eq!(extension("text"), None);
    }

    #[test]
    fn pieces_are_in_order_and_apart() {
        let text = "fn f(x: u32) -> String { format!(\"{x}\\n\") } // done\n";
        let hs = highlight(Lang::Rust, text);
        assert!(!hs.is_empty());
        for w in hs.windows(2) {
            assert!(w[0].0.end <= w[1].0.start, "{hs:?}");
        }
        assert_eq!(class_of(Lang::Rust, text, "\\n"), Some(Highlight::Escape));
        assert_eq!(class_of(Lang::Rust, text, "// done"), Some(Highlight::Comment));
        assert_eq!(class_of(Lang::Rust, text, "u32"), Some(Highlight::Type));
    }

    #[test]
    fn languages_inside_others() {
        let page = "<script>const a = 1;</script>\n<style>a { color: red; }</style>\n";
        assert_eq!(class_of(Lang::Html, page, "const"), Some(Highlight::Keyword));
        assert_eq!(class_of(Lang::Html, page, "color"), Some(Highlight::Property));
        let md = "# T\n\n```rust\nfn main() {}\n```\n";
        assert_eq!(class_of(Lang::Markdown, md, "fn"), Some(Highlight::Keyword));
    }

    #[test]
    fn spelling_is_not_a_highlight() {
        assert_eq!(without_spelling("(comment) @comment @spell\n(x) @nospell"), "(comment) @comment \n(x) ");
        assert_eq!(class_of(Lang::Sql, "-- c\nSELECT 1;\n", "-- c"), Some(Highlight::Comment));
        assert_eq!(class_of(Lang::Haskell, "-- c\nmain = 1\n", "-- c"), Some(Highlight::Comment));
    }
}
