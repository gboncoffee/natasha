//! Running blocks of shell (see `natasha_doc::shell`): a block whose language is
//! a shell runs in the background, in the document's tangle directory
//! (asked for, `~` first, when the document has none), and what it prints
//! goes, as it prints it, to a new document, `shell/<time>`, not saved yet,
//! which the host opens in a window of its own (see `Editor::windows`); how
//! it ended goes in a paragraph after it.
//! The output goes on to the document while it is open, shown or not (a
//! link followed from it); closed, the block is ended.

use natasha_doc::docs::{self, Location, Target};
use natasha_doc::semantics::{self, LineIndex};
use natasha_doc::shell::{self, Event, Running};
use natasha_doc::{Markup, tangle};

use super::Editor;
use crate::action::{Action, PromptKind};
use crate::view::Pos;

/// The block of shell running whose output a document is.
pub(super) struct Live {
    running: Running,
    /// The link to the block (`notes@12`).
    link: String,
    /// A line break printed last: held until more is printed, the last
    /// one is left out.
    held: bool,
}

/// A block of shell found at a place: its first line (from 1), its
/// language and its text.
struct Found {
    line: usize,
    lang: String,
    text: String,
}

impl Editor {
    /// The block of code holding the line at `offset`, when it is one.
    fn code_block_at(&self, offset: usize) -> Option<Found> {
        let t = &self.doc.text;
        if !matches!(t.line_kind(offset), Some(Markup::Pre { .. })) {
            return None;
        }
        let first = *self.block_lines(offset).first()?;
        let line = LineIndex::new(&t.text).line(first);
        let b = semantics::code_blocks(t).into_iter().find(|b| b.line == line)?;
        let (lang, _) = tangle::effective(&self.doc.meta, &b.lang, &b.tangle);
        Some(Found { line, lang, text: b.text })
    }

    /// Runs the block of shell at `at` (the main cursor's, when `None`) in
    /// the document's tangle directory, asking for one when it has none:
    /// its output goes to a new document, in a window of its own.
    pub(super) fn run_block(&mut self, at: Option<usize>) -> bool {
        if std::mem::take(&mut self.source_dirty) {
            self.reparse();
        }
        let Some((offset, found)) = at.or_else(|| self.cursor_offset()).and_then(|o| Some((o, self.code_block_at(o)?))) else {
            self.status = "not in a block of code".into();
            return false;
        };
        if !shell::is_shell(&found.lang) {
            self.status = format!("not a block of shell ({}…)", shell::SHELLS[..3].join(", "));
            return false;
        }
        let Some(path) = self.name.clone() else {
            self.status = "cannot run: the document has no file yet".into();
            return false;
        };
        if self.doc.meta(tangle::DIR).is_none_or(|d| d.trim().is_empty()) {
            self.pending_run = Some(offset);
            self.ask(PromptKind::RunIn);
            return true;
        }
        let link = Target { doc: Some(self.short_name()), loc: Location::Line(found.line, None) }.to_string();
        let dir = match tangle::dir(Some(&path), &self.doc.meta) {
            Ok(d) => d.unwrap_or_else(|| self.base_dir()),
            Err(e) => {
                self.status = format!("cannot run {link}: {e}");
                return false;
            }
        };
        let running = match shell::spawn(&found.lang, &found.text, &dir) {
            Ok(r) => r,
            Err(e) => {
                self.status = format!("cannot run {link}: {e}");
                return false;
            }
        };
        self.status = format!("running {link} ({})", found.lang);
        let mut out = Editor::new(shell::document(&link), Some(docs::shell_name()));
        // Not saved yet.
        out.saved.clear();
        out.status = self.status.clone();
        out.clipboard = self.clipboard.clone();
        out.live = Some(Live { running, link, held: false });
        self.windows.push(out);
        true
    }

    /// Sets the document's tangle directory (empty: none, and nothing
    /// runs; a read-only document runs it there, but keeps none), then runs
    /// the block asked to run in it.
    pub(super) fn run_in(&mut self, dir: &str) -> bool {
        let Some(at) = self.pending_run.take() else { return false };
        let dir = dir.trim();
        if dir.is_empty() {
            self.status = "not run: no tangle directory".into();
            return false;
        }
        self.set_meta(tangle::DIR, dir);
        let ran = self.run_block(Some(at));
        // A read-only document keeps none.
        if self.doc.read_only() {
            self.doc.remove_meta(tangle::DIR);
        }
        ran
    }

    /// Whether blocks of shell are running whose output is this document
    /// or one it was visited from: the host polls (see [`Editor::poll`])
    /// until none is.
    pub fn running(&self) -> bool {
        self.live.is_some() || self.job_running() || self.parent.as_ref().is_some_and(|p| p.running())
    }

    /// Writes what the blocks of shell running printed to their documents
    /// (this one, those it was visited from), and how they ended; and, in
    /// a directory listed, says how what is done with its entries went,
    /// and shows what it holds now (see `directory`). Returns whether
    /// anything changed.
    pub fn poll(&mut self) -> bool {
        let listed = self.poll_directory();
        self.poll_shell() || listed
    }

    /// Writes what the blocks of shell running printed to their documents
    /// (this one, those it was visited from), and how they ended. Not while
    /// the markup of the document is open: it waits.
    fn poll_shell(&mut self) -> bool {
        let mut changed = self.parent.as_mut().is_some_and(|p| p.poll_shell());
        if self.source.is_some() {
            return changed;
        }
        let Some(live) = self.live.as_mut() else { return changed };
        let events = live.running.events();
        if events.is_empty() {
            return changed;
        }
        changed = true;
        // Output is no edit of the user's: what was done before it is no
        // longer undone.
        self.close_group();
        for e in events {
            match e {
                Event::Output(s) => self.write_output(&s),
                Event::Ended(status) => {
                    let Some(live) = self.live.take() else { break };
                    self.edit_text(|t| shell::write_ending(t, status));
                    self.status = format!("ran {}: {}", live.link, shell::ending(status));
                    break;
                }
            }
        }
        self.undo.clear();
        self.redo.clear();
        self.refresh();
        self.normalize();
        changed
    }

    /// Writes text printed by the block of shell running at the end of its
    /// output (a line break at its end held until more comes).
    fn write_output(&mut self, s: &str) {
        let Some(live) = self.live.as_mut() else { return };
        let mut text = if std::mem::take(&mut live.held) { format!("\n{s}") } else { s.to_string() };
        if text.ends_with('\n') {
            text.pop();
            live.held = true;
        }
        if text.is_empty() {
            return;
        }
        if let Some(at) = shell::output_at(&self.doc.text) {
            self.edit_text(|t| t.insert(at, &text).1);
        }
    }

    /// What the button of the block `block` of the view does: it runs it,
    /// when it is a block of shell.
    pub fn run_button(&self, block: usize) -> Option<Action> {
        if self.source.is_some() || self.is_text_file() {
            return None;
        }
        let offset = self.view.stops.iter().filter(|s| s.block == block).find_map(|s| match s.pos {
            Pos::Text(a) => Some(a.offset),
            _ => None,
        })?;
        let found = self.code_block_at(offset)?;
        shell::is_shell(&found.lang).then_some(Action::RunBlock(Some(offset)))
    }

    /// Whether the main cursor is in a block of shell.
    pub(super) fn in_shell_block(&self) -> bool {
        self.cursor_offset().and_then(|o| self.code_block_at(o)).is_some_and(|f| shell::is_shell(&f.lang))
    }
}
