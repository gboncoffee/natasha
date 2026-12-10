//! What the `.editorconfig` files of a project say of one of its files:
//! how it is indented and how it is written (see <https://editorconfig.org>).
//!
//! The file of a block of code is the one it is tangled to (`tangle`), or,
//! for a block going to none, one of its language in the document's tangle
//! directory: what holds for it holds for the block, as it is edited, and
//! for the file, as it is tangled ([`Config::encode`]).

use std::path::Path;

use ec4rs::property::{Charset as EcCharset, EndOfLine as EcEndOfLine, FinalNewline, IndentSize, IndentStyle, MaxLineLen, TabWidth, TrimTrailingWs};

/// What indents a line: tabs or spaces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Indent {
    Tab,
    #[default]
    Spaces,
}

/// How the lines of a file end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EndOfLine {
    Lf,
    CrLf,
    Cr,
}

/// How the text of a file is encoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Charset {
    Utf8,
    /// UTF-8, starting with a byte order mark.
    Utf8Bom,
    /// ISO-8859-1: only the characters up to U+00FF.
    Latin1,
    /// UTF-16, little or big endian, starting with a byte order mark.
    Utf16Le,
    Utf16Be,
}

/// The columns of a tab when nothing says otherwise.
pub const TAB_WIDTH: usize = 4;

/// The columns of a level of indentation when nothing says otherwise (what
/// `Tab` inserts in text).
pub const INDENT_SIZE: usize = 2;

/// What the `.editorconfig` files say of a file. What they do not say is
/// as The Software does without them: two spaces a level, tabs four columns
/// wide, files written as they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Config {
    /// `indent_style`.
    pub indent: Indent,
    /// `indent_size`: the columns of a level of indentation (with tabs, a
    /// tab's).
    pub indent_size: usize,
    /// `tab_width`: the columns of a tab.
    pub tab_width: usize,
    /// `max_line_length`, in columns (`None`: none, or `off`).
    pub max_line_length: Option<usize>,
    /// `end_of_line` (`None`: as written, `\n`).
    pub end_of_line: Option<EndOfLine>,
    /// `trim_trailing_whitespace`.
    pub trim_trailing_whitespace: bool,
    /// `insert_final_newline` (`None`: as written).
    pub insert_final_newline: Option<bool>,
    /// `charset` (`None`: UTF-8).
    pub charset: Option<Charset>,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            indent: Indent::Spaces,
            indent_size: INDENT_SIZE,
            tab_width: TAB_WIDTH,
            max_line_length: None,
            end_of_line: None,
            trim_trailing_whitespace: false,
            insert_final_newline: None,
            charset: None,
        }
    }
}

/// What the `.editorconfig` files above `file` say of it (the file need
/// not exist): those of its directory and of those holding it, up to the
/// one saying `root = true`. Files that do not read say nothing.
pub fn of(file: &Path) -> Config {
    let Ok(mut p) = ec4rs::properties_of(file) else { return Config::default() };
    p.use_fallbacks();
    let indent = match p.get::<IndentStyle>() {
        Ok(IndentStyle::Tabs) => Indent::Tab,
        _ => Indent::Spaces,
    };
    let positive = |n: usize| (n > 0).then_some(n);
    let tab_width = match p.get::<TabWidth>() {
        Ok(TabWidth::Value(n)) => positive(n),
        _ => None,
    };
    let indent_size = match p.get::<IndentSize>() {
        Ok(IndentSize::Value(n)) => positive(n),
        Ok(IndentSize::UseTabWidth) => tab_width,
        _ => None,
    };
    let tab_width = tab_width.or(indent_size).unwrap_or(TAB_WIDTH);
    let indent_size = indent_size.unwrap_or(if indent == Indent::Tab { tab_width } else { INDENT_SIZE });
    Config {
        indent,
        indent_size,
        tab_width,
        max_line_length: match p.get::<MaxLineLen>() {
            Ok(MaxLineLen::Value(n)) => positive(n),
            _ => None,
        },
        end_of_line: match p.get::<EcEndOfLine>() {
            Ok(EcEndOfLine::Lf) => Some(EndOfLine::Lf),
            Ok(EcEndOfLine::CrLf) => Some(EndOfLine::CrLf),
            Ok(EcEndOfLine::Cr) => Some(EndOfLine::Cr),
            _ => None,
        },
        trim_trailing_whitespace: matches!(p.get::<TrimTrailingWs>(), Ok(TrimTrailingWs::Value(true))),
        insert_final_newline: match p.get::<FinalNewline>() {
            Ok(FinalNewline::Value(b)) => Some(b),
            _ => None,
        },
        charset: match p.get::<EcCharset>() {
            Ok(EcCharset::Utf8) => Some(Charset::Utf8),
            Ok(EcCharset::Utf8Bom) => Some(Charset::Utf8Bom),
            Ok(EcCharset::Latin1) => Some(Charset::Latin1),
            Ok(EcCharset::Utf16Le) => Some(Charset::Utf16Le),
            Ok(EcCharset::Utf16Be) => Some(Charset::Utf16Be),
            _ => None,
        },
    }
}

impl Config {
    /// What one level of indentation is: a tab, or `indent_size` spaces.
    pub fn unit(&self) -> String {
        match self.indent {
            Indent::Tab => "\t".into(),
            Indent::Spaces => " ".repeat(self.indent_size),
        }
    }

    /// The column after `text` (a line's start), tabs going to the next
    /// multiple of `tab_width`.
    pub fn column(&self, text: &str) -> usize {
        text.chars().fold(0, |col, c| if c == '\t' { (col / self.tab_width + 1) * self.tab_width } else { col + 1 })
    }

    /// `text` (lines ending with `\n`) as the file it is written to holds
    /// it: trailing whitespace trimmed, a final newline or none, its line
    /// ends and its charset. Why it cannot be, when a character has no
    /// place in the charset.
    pub fn encode(&self, text: &str) -> Result<Vec<u8>, String> {
        let mut text = if self.trim_trailing_whitespace {
            text.split('\n').map(str::trim_end).collect::<Vec<_>>().join("\n")
        } else {
            text.to_string()
        };
        match self.insert_final_newline {
            Some(true) if !text.is_empty() && !text.ends_with('\n') => text.push('\n'),
            Some(false) => text.truncate(text.trim_end_matches('\n').len()),
            _ => {}
        }
        let text = match self.end_of_line {
            Some(EndOfLine::CrLf) => text.replace('\n', "\r\n"),
            Some(EndOfLine::Cr) => text.replace('\n', "\r"),
            _ => text,
        };
        Ok(match self.charset {
            None | Some(Charset::Utf8) => text.into_bytes(),
            Some(Charset::Utf8Bom) => [&[0xEF, 0xBB, 0xBF][..], text.as_bytes()].concat(),
            Some(Charset::Latin1) => text
                .chars()
                .map(|c| u8::try_from(u32::from(c)).map_err(|_| format!("{c:?} cannot be written in latin1")))
                .collect::<Result<_, _>>()?,
            Some(Charset::Utf16Le) => [0xFEFFu16].into_iter().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect(),
            Some(Charset::Utf16Be) => [0xFEFFu16].into_iter().chain(text.encode_utf16()).flat_map(u16::to_be_bytes).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writing_files_as_they_say() {
        let text = "a  \n\tb\t\n\n";
        assert_eq!(Config::default().encode(text).unwrap(), text.as_bytes());
        let trim = Config { trim_trailing_whitespace: true, ..Config::default() };
        assert_eq!(trim.encode(text).unwrap(), b"a\n\tb\n\n");
        let no_final = Config { insert_final_newline: Some(false), ..Config::default() };
        assert_eq!(no_final.encode("a\nb\n\n").unwrap(), b"a\nb");
        let final_ = Config { insert_final_newline: Some(true), ..Config::default() };
        assert_eq!(final_.encode("a").unwrap(), b"a\n");
        assert_eq!(final_.encode("").unwrap(), b"");
        let crlf = Config { end_of_line: Some(EndOfLine::CrLf), ..Config::default() };
        assert_eq!(crlf.encode("a\nb\n").unwrap(), b"a\r\nb\r\n");
        let bom = Config { charset: Some(Charset::Utf8Bom), ..Config::default() };
        assert_eq!(bom.encode("é").unwrap(), "\u{feff}é".as_bytes());
        let latin1 = Config { charset: Some(Charset::Latin1), ..Config::default() };
        assert_eq!(latin1.encode("é").unwrap(), [0xE9]);
        assert!(latin1.encode("€").is_err());
        let utf16 = Config { charset: Some(Charset::Utf16Le), ..Config::default() };
        assert_eq!(utf16.encode("a").unwrap(), [0xFF, 0xFE, b'a', 0]);
    }

    #[test]
    fn columns_and_levels() {
        let c = Config::default();
        assert_eq!(c.unit(), "  ");
        assert_eq!(c.column("\tx"), 5);
        assert_eq!(c.column("ab\t"), 4);
        let tabs = Config { indent: Indent::Tab, indent_size: 8, tab_width: 8, ..Config::default() };
        assert_eq!(tabs.unit(), "\t");
        assert_eq!(tabs.column("\t\t"), 16);
    }
}
