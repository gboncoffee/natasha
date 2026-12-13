//! Blocks of code as an editor of code has them: their text highlighted in
//! their language (see `natasha_syntax`), and indented as the `.editorconfig`
//! files over their file say (see `natasha_doc::editorconfig`). Their file is the
//! one they are tangled to, or, for a block going to none, one of its
//! language in the document's tangle directory (`block.rs`); a file of text
//! is its own block's.
//!
//! In a block of code, `Tab` indents (a level at the cursor, or one more
//! for every line selected), `Shift+Tab` dedents, `Enter` keeps the
//! indentation of the line, and `Backspace` in an indentation of spaces
//! deletes back to the level before.

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use natasha_doc::Markup;
use natasha_doc::editorconfig::{self, Config, Indent};
use natasha_doc::semantics::{self, CodeBlock};
use natasha_doc::tangle;
use natasha_doc::text::At;
use natasha_syntax::{Highlight, Lang};

use super::{Editor, Pos, Selection};
use crate::view::{BlockCode, Code, CodeLook};

/// How long what the `.editorconfig` files say of a file is kept before
/// they are read again (they may change while the document is edited).
const CONFIG_KEPT: Duration = Duration::from_secs(2);

type Highlights = Rc<[(Range<usize>, Highlight)]>;

/// What was found of the blocks of code, kept from one view to the next:
/// only an edited block is highlighted again.
#[derive(Default)]
pub(super) struct CodeCache {
    /// Highlights by language and text: those of the last view, and those
    /// used in this one.
    last: HashMap<(Lang, String), Highlights>,
    shown: HashMap<(Lang, String), Highlights>,
    /// What the `.editorconfig` files say of a file, and when they were read.
    configs: HashMap<PathBuf, (Instant, Config)>,
}

impl CodeCache {
    fn highlights(&mut self, lang: Lang, text: &str) -> Highlights {
        let key = (lang, text.to_string());
        if let Some(h) = self.shown.get(&key).or_else(|| self.last.get(&key)).cloned() {
            self.shown.insert(key, h.clone());
            return h;
        }
        let h: Highlights = natasha_syntax::highlight(lang, text).into();
        self.shown.insert(key, h.clone());
        h
    }

    /// Forgets the highlights not used since the view before.
    fn end_view(&mut self) {
        self.last = std::mem::take(&mut self.shown);
    }

    /// What the `.editorconfig` files say of `file` (none: nothing).
    fn config(&mut self, file: Option<PathBuf>) -> Config {
        let Some(file) = file else { return Config::default() };
        let now = Instant::now();
        match self.configs.get(&file) {
            Some(&(read, c)) if now.duration_since(read) < CONFIG_KEPT => c,
            _ => {
                let c = editorconfig::of(&file);
                self.configs.insert(file, (now, c));
                c
            }
        }
    }
}

impl Editor {
    /// The language a block of code is highlighted in (its own, its
    /// document's, or else that of the extension of the file it is tangled
    /// to), and the file whose `.editorconfig` holds for it (see the
    /// module's documentation; `None`: the document has no directory yet).
    pub(super) fn block_lang_and_file(&self, b: &CodeBlock) -> (Option<Lang>, Option<PathBuf>) {
        let meta = &self.doc.meta;
        let path = self.name.as_deref();
        // A file of text is its block: in the language of its extension,
        // as the `.editorconfig` files over it say.
        if self.is_text_file() {
            return (path.and_then(Lang::from_path), path.map(PathBuf::from));
        }
        let (lang, _) = tangle::effective(meta, &b.lang, &b.tangle);
        let target = tangle::target(path, meta, &b.lang, &b.tangle);
        let syntax = Lang::from_name(&lang).or_else(|| target.as_deref().and_then(Lang::from_path));
        let file = target.or_else(|| {
            let dir = tangle::dir(path, meta).ok().flatten()?;
            Some(dir.join(match syntax.and_then(Lang::extension) {
                Some(ext) => format!("block.{ext}"),
                None => "block".into(),
            }))
        });
        (syntax, file)
    }

    /// The blocks of code of the document, highlighted, for its view (none
    /// while its markup is open).
    pub(super) fn code_view(&mut self) -> Code {
        let mut out = Code::new();
        if self.source.is_none() {
            for b in semantics::code_blocks(&self.doc.text) {
                let (lang, file) = self.block_lang_and_file(&b);
                let config = self.code.config(file);
                let highlights = match lang {
                    Some(l) => self.code.highlights(l, &b.text),
                    None => Vec::new().into(),
                };
                let end = b.offset + b.text.len();
                let holes: Rc<[Range<usize>]> = self.holes_in(b.offset..end).map(|h| h.range.start - b.offset..h.range.end - b.offset).collect();
                let look = CodeLook { tab_width: config.tab_width, ruler: config.max_line_length };
                out.insert(b.offset, BlockCode { highlights, holes, look });
            }
        }
        self.code.end_view();
        out
    }

    /// What the `.editorconfig` files say of the block of code holding the
    /// line at `offset` (`None`: it is not code, or the markup is open).
    pub(super) fn code_config(&mut self, offset: usize) -> Option<Config> {
        if self.source.is_some() || !matches!(self.doc.text.line_kind(offset), Some(Markup::Pre { .. })) {
            return None;
        }
        let first = *self.block_lines(offset).first()?;
        let b = semantics::code_blocks(&self.doc.text).into_iter().find(|b| b.offset == first)?;
        let (_, file) = self.block_lang_and_file(&b);
        Some(self.code.config(file))
    }

    /// The starts of the lines a selection reaches over several lines (none
    /// when it is on one): from the line of its start to that of its end,
    /// but for the line its end is at the start of.
    fn lines_selected(&self, s: Selection) -> Vec<usize> {
        let (lo, hi) = self.ordered(s);
        let (Some(lo), Some(hi)) = (self.offset_of(lo), self.offset_of(hi)) else { return vec![] };
        let t = &self.doc.text;
        let (first, last) = (t.line_start(lo), t.line_start(hi));
        if first == last {
            return vec![];
        }
        let mut lines = vec![first];
        while let Some(&l) = lines.last() {
            let next = t.line_end(l) + 1;
            if next >= hi || next > t.text.len() {
                break;
            }
            lines.push(next);
        }
        lines
    }

    /// `Tab`, when no `\name` is typed: in a block of code, a level of
    /// indentation at each cursor (a tab, or spaces to the next level), or,
    /// when a selection reaches over several lines, a level more at the
    /// start of each of their lines of code with text; elsewhere, two
    /// spaces, as typed.
    pub(super) fn indent(&mut self) -> bool {
        self.suggestion = 0;
        let mut lines: Vec<usize> = self.selections.iter().flat_map(|s| self.lines_selected(*s)).collect();
        if !lines.is_empty() {
            // Every line reached, from the last, so that the others stay where they are.
            lines.sort_unstable();
            lines.dedup();
            for &l in lines.iter().rev() {
                let empty = self.doc.text.line_end(l) == l;
                if let Some(config) = self.code_config(l).filter(|_| !empty) {
                    self.edit_text(|t| t.insert(At::new(l, 0), &config.unit()).1);
                }
            }
        } else {
            for i in 0..self.selections.len() {
                self.collapse(i);
                let head = self.selections[i].head;
                let unit = match head {
                    Pos::Text(at) => self.code_config(at.offset).map(|config| {
                        let start = self.doc.text.line_start(at.offset);
                        match config.indent {
                            Indent::Tab => "\t".to_string(),
                            Indent::Spaces => " ".repeat(config.indent_size - config.column(&self.doc.text.text[start..at.offset]) % config.indent_size),
                        }
                    }),
                    _ => None,
                };
                self.insert_at(head, unit.as_deref().unwrap_or("  "));
            }
        }
        self.refresh();
        self.normalize();
        true
    }

    /// `Shift+Tab`: a level of indentation less (a tab, or as many spaces as
    /// a level has) on the lines of code of the cursors, or reached by their
    /// selections. False when none is in a block of code.
    pub(super) fn dedent(&mut self) -> bool {
        let mut lines: Vec<usize> = vec![];
        for s in self.selections.clone() {
            let reached = self.lines_selected(s);
            match (reached.is_empty(), self.offset_of(s.head)) {
                (false, _) => lines.extend(reached),
                (true, Some(o)) if matches!(s.head, Pos::Text(_)) => lines.push(self.doc.text.line_start(o)),
                _ => {}
            }
        }
        lines.sort_unstable();
        lines.dedup();
        let mut code = false;
        for &l in lines.iter().rev() {
            let Some(config) = self.code_config(l) else { continue };
            code = true;
            let line = &self.doc.text.text[l..self.doc.text.line_end(l)];
            let n = if line.starts_with('\t') { 1 } else { line.bytes().take(config.indent_size).take_while(|&b| b == b' ').count() };
            if n > 0 {
                self.text_delete(At::new(l, 0), l + n);
            }
        }
        if !code {
            self.status = "not in a block of code".into();
            return false;
        }
        self.refresh();
        self.normalize();
        true
    }

    /// The indentation a line break typed at `at` gives the new line: in a
    /// block of code, that of the line broken (as far as the place).
    pub(super) fn indentation_at(&self, at: At) -> &str {
        let t = &self.doc.text;
        if self.source.is_some() || !matches!(t.line_kind(at.offset), Some(Markup::Pre { .. })) {
            return "";
        }
        let before = &t.text[t.line_start(at.offset)..at.offset];
        &before[..before.len() - before.trim_start_matches([' ', '\t']).len()]
    }

    /// `Backspace` at `at` in an indentation of spaces in a block of code
    /// (only spaces before it on its line): deletes back to the level
    /// before. False when it is not there.
    pub(super) fn delete_level(&mut self, at: At) -> bool {
        if at.depth != 0 {
            return false;
        }
        let Some(config) = self.code_config(at.offset).filter(|c| c.indent == Indent::Spaces) else { return false };
        let t = &self.doc.text;
        let before = &t.text[t.line_start(at.offset)..at.offset];
        if before.is_empty() || !before.bytes().all(|b| b == b' ') {
            return false;
        }
        let n = match before.len() % config.indent_size {
            0 => config.indent_size,
            n => n,
        };
        self.text_delete(At::new(at.offset - n, 0), at.offset);
        true
    }
}
