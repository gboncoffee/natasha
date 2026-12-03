//! Tokenizer. The source alternates between *script mode* and *prose mode*:
//! `/*` switches to prose and `*/` switches back. A prose run becomes a single
//! [`Tok::Prose`] token, i.e. a rich-text literal.

use crate::ParseError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kw {
    Let,
    Rec,
    In,
    Fn,
    End,
    If,
    Then,
    Else,
    Match,
    With,
    Type,
    Quote,
    Splice,
    True,
    False,
    Import,
    As,
}

impl Kw {
    fn from_str(s: &str) -> Option<Kw> {
        Some(match s {
            "let" => Kw::Let,
            "rec" => Kw::Rec,
            "in" => Kw::In,
            "fn" => Kw::Fn,
            "end" => Kw::End,
            "if" => Kw::If,
            "then" => Kw::Then,
            "else" => Kw::Else,
            "match" => Kw::Match,
            "with" => Kw::With,
            "type" => Kw::Type,
            "quote" => Kw::Quote,
            "splice" => Kw::Splice,
            "true" => Kw::True,
            "false" => Kw::False,
            "import" => Kw::Import,
            "as" => Kw::As,
            _ => return None,
        })
    }
}

pub fn is_keyword(s: &str) -> bool {
    Kw::from_str(s).is_some()
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Int(i64),
    Str(String),
    Prose(String),
    /// Identifier starting with a lowercase letter or `_`.
    Lower(String),
    /// Identifier starting with an uppercase letter.
    Upper(String),
    Kw(Kw),
    /// `#name`.
    Directive(String),
    Sym(&'static str),
    Eof,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    /// Byte offset in the source.
    pub pos: usize,
    /// Byte offset of its end.
    pub end: usize,
}

const SYMBOLS: &[&str] = &[
    "=>", "->", "==", "!=", "<=", ">=", "&&", "||", "++", "(", ")", "{", "}", "[", "]", ",", ";",
    ":", "=", "|", "+", "-", "*", "/", "<", ">", "!", "?",
];

pub fn tokenize(src: &str) -> Result<Vec<Token>, ParseError> {
    let bytes = src.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < bytes.len() {
        let c = bytes[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        if src[i..].starts_with("/*") {
            i += 2;
            let mut text = String::new();
            loop {
                let Some(ch) = src[i..].chars().next() else {
                    return Err(ParseError::at(src, start, "unterminated prose literal (missing `*/`)"));
                };
                if src[i..].starts_with("*/") {
                    i += 2;
                    break;
                }
                if ch == '\\' {
                    i += 1;
                    let Some(esc) = src[i..].chars().next() else {
                        return Err(ParseError::at(src, i, "dangling escape in prose"));
                    };
                    text.push(esc);
                    i += esc.len_utf8();
                    continue;
                }
                text.push(ch);
                i += ch.len_utf8();
            }
            out.push(Token { tok: Tok::Prose(text), pos: start, end: i });
            continue;
        }
        if c == b'"' {
            i += 1;
            let mut text = String::new();
            loop {
                let Some(ch) = src[i..].chars().next() else {
                    return Err(ParseError::at(src, start, "unterminated string literal"));
                };
                i += ch.len_utf8();
                match ch {
                    '"' => break,
                    '\\' => {
                        let Some(esc) = src[i..].chars().next() else {
                            return Err(ParseError::at(src, i, "dangling escape in string"));
                        };
                        i += esc.len_utf8();
                        text.push(match esc {
                            'n' => '\n',
                            't' => '\t',
                            'r' => '\r',
                            other => other,
                        });
                    }
                    other => text.push(other),
                }
            }
            out.push(Token { tok: Tok::Str(text), pos: start, end: i });
            continue;
        }
        if c.is_ascii_digit() {
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let n = src[start..i]
                .parse::<i64>()
                .map_err(|_| ParseError::at(src, start, "integer literal too large"))?;
            out.push(Token { tok: Tok::Int(n), pos: start, end: i });
            continue;
        }
        if c == b'#' && bytes.get(i + 1).is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_') {
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            out.push(Token { tok: Tok::Directive(src[start + 1..i].to_string()), pos: start, end: i });
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            let ident = |i: &mut usize| {
                while *i < bytes.len() && (bytes[*i].is_ascii_alphanumeric() || bytes[*i] == b'_') {
                    *i += 1;
                }
            };
            ident(&mut i);
            // A qualified name (`list.map`, `std.list`) is one token: segments
            // joined by dots without spaces. Keywords are never qualified.
            let mut last = start;
            if Kw::from_str(&src[start..i]).is_none() {
                while bytes.get(i) == Some(&b'.')
                    && bytes.get(i + 1).is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
                    && Kw::from_str(&src[i + 1..].split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_')).next().unwrap_or("")).is_none()
                {
                    i += 1;
                    last = i;
                    ident(&mut i);
                }
            }
            let word = &src[start..i];
            let tok = if let Some(kw) = Kw::from_str(word) {
                Tok::Kw(kw)
            } else if bytes[last].is_ascii_uppercase() {
                Tok::Upper(word.to_string())
            } else {
                Tok::Lower(word.to_string())
            };
            out.push(Token { tok, pos: start, end: i });
            continue;
        }
        let Some(sym) = SYMBOLS.iter().find(|s| src[i..].starts_with(**s)) else {
            let ch = src[i..].chars().next().unwrap();
            return Err(ParseError::at(src, i, format!("unexpected character `{ch}`")));
        };
        i += sym.len();
        out.push(Token { tok: Tok::Sym(sym), pos: start, end: i });
    }
    out.push(Token { tok: Tok::Eof, pos: src.len(), end: src.len() });
    Ok(out)
}
