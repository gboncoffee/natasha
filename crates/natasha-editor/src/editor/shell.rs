//! Running blocks of shell (see `natasha_doc::shell`): a block whose language is
//! a shell runs in the background, in the document's tangle directory
//! (asked for, `~` first, when the document has none), in a pseudo-terminal
//! of its own, and what it prints goes, as it prints it, to a new document,
//! `shell/<time>`, not saved yet, which the host opens in a window of its own
//! (see `Editor::windows`); how it ended goes in a paragraph after it.
//! The output goes on to the document while it is open, shown or not (a
//! link followed from it); closed, the block is ended.
//!
//! As in a buffer of Emacs's `async-shell-command`, what it reads is typed
//! in that document, at the end of its output, the rest of which is
//! read-only: `Enter` sends the line typed (which stays, as on a terminal),
//! and what it prints next goes before what is being typed. It can be
//! interrupted and its input ended (`interrupt`, `send-eof`).
//!
//! Tasks (blocks of shell tagged `task`, of the document and of those linking
//! to it) are run by name (`run-task`), and shell commands typed
//! (`run-shell-command`), their output so too.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use natasha_doc::docs::{self, Location, Target};
use natasha_doc::index::Index;
use natasha_doc::semantics::{self, LineIndex};
use natasha_doc::shell::{self, Event, Running, Task};
use natasha_doc::text::At;
use natasha_doc::{Document, Markup, tangle};

use super::{Editor, Opened, Selection, prev_boundary};
use crate::action::{Action, PromptKind};
use crate::view::Pos;

/// The block of shell running whose output a document is.
pub(super) struct Live {
    running: Running,
    /// What runs, as the status says it: the link to the block (`notes@12`),
    /// or the command.
    what: String,
    /// Where what it prints goes: the end of what it printed (the process
    /// mark of Emacs's comint). What is after it, to the end of the output,
    /// is what is being typed for it to read.
    mark: usize,
}

/// A block of shell found at a place: its first line (from 1), its
/// language and its text.
struct Found {
    line: usize,
    lang: String,
    text: String,
}

/// A task listed to run (see `shell::tasks`), of the document or of one
/// linking to it.
#[derive(Clone, Debug)]
pub(super) struct Listed {
    /// What it is listed as: its name, with its link when another has it too.
    pub(super) label: String,
    /// The link to it (`notes@12`).
    pub(super) link: String,
    task: Task,
    /// Where it runs, when of another document: its tangle directory, or
    /// its own (`None`: of this one, run as its block is).
    dir: Option<Result<PathBuf, String>>,
}

/// The shell commands run, the last first: offered when one is asked for,
/// in every window.
static HISTORY: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The shell commands run, the last first.
pub(super) fn history() -> Vec<String> {
    HISTORY.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn remember(command: &str) {
    let mut h = HISTORY.lock().unwrap_or_else(|e| e.into_inner());
    h.retain(|c| c != command);
    h.insert(0, command.to_string());
    h.truncate(200);
}

/// The shell running commands typed: `$SHELL`, or else `sh`.
fn user_shell() -> String {
    std::env::var("SHELL").ok().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "sh".into())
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
        self.start_running(shell::document(&link), link, &found.lang, &found.text, &dir)
    }

    /// Starts running a script by a shell in a directory: what it prints
    /// goes, as it prints it, to a document (`doc`: see `shell::document`),
    /// not saved yet, in a window of its own, whose cursor is where what it
    /// reads is typed. `what` is what runs, as the status says it.
    fn start_running(&mut self, doc: Document, what: String, program: &str, script: &str, dir: &Path) -> bool {
        let running = match shell::spawn(program, script, dir) {
            Ok(r) => r,
            Err(e) => {
                self.status = format!("cannot run {what}: {e}");
                return false;
            }
        };
        let name = Path::new(program).file_name().map_or(program.into(), |n| n.to_string_lossy());
        self.status = format!("running {what} ({name})");
        let mut out = Editor::new(doc, Some(docs::shell_name()));
        // Not saved yet.
        out.saved.clear();
        out.status = self.status.clone();
        out.clipboard = self.clipboard.clone();
        let mark = shell::output_at(&out.doc.text).map_or(0, |at| at.offset);
        out.selections = vec![Selection::caret(Pos::Text(At::new(mark, 0)))];
        out.primary = 0;
        out.live = Some(Live { running, what, mark });
        out.refresh();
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
        self.live.is_some() || self.job_running() || self.search_running() || self.rhyming() || self.parent.as_ref().is_some_and(|p| p.running())
    }

    /// Writes what the blocks of shell running printed to their documents
    /// (this one, those it was visited from), and how they ended; and, in
    /// a directory listed, says how what is done with its entries went,
    /// and shows what it holds now (see `directory`). Returns whether
    /// anything changed.
    pub fn poll(&mut self) -> bool {
        let listed = self.poll_directory();
        let searched = self.poll_search();
        let rhymed = self.poll_rhymes();
        let read = self.poll_disk();
        self.poll_shell() || listed || searched || rhymed || read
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
                    self.status = format!("ran {}: {}", live.what, shell::ending(status));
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

    /// The end of the output: what is typed for the block of shell running
    /// to read is between its mark and there.
    fn output_end(&self) -> usize {
        shell::output_at(&self.doc.text).map_or(self.doc.text.text.len(), |at| at.offset)
    }

    /// Where what the block of shell running prints goes (see `Live::mark`).
    fn output_mark(&self) -> Option<usize> {
        Some(self.live.as_ref()?.mark.min(self.output_end()))
    }

    /// Writes text printed by the block of shell running at its mark, before
    /// what is being typed (the cursors there move along); a `\r` goes back
    /// to the start of the line: what comes after it replaces the line.
    fn write_output(&mut self, s: &str) {
        for (i, piece) in s.split('\r').enumerate() {
            let Some(mut mark) = self.output_mark() else { return };
            if i > 0 {
                let start = self.doc.text.line_start(mark);
                if start < mark {
                    self.edit_text(|t| t.delete(At::new(start, 0), mark));
                }
                mark = start;
            }
            let mut after = mark;
            if !piece.is_empty() {
                self.edit_text(|t| {
                    let (at, shift) = t.insert(At::new(mark, 0), piece);
                    after = at.offset;
                    shift
                });
            }
            if let Some(live) = self.live.as_mut() {
                live.mark = after;
            }
        }
    }

    /// What an action editing the document does while a block of shell
    /// runs whose output it is (`None`: none runs, or it edits nothing, or
    /// the markup is open): only what is typed for it to read, at the end of
    /// its output, is edited. Typed there, text goes in, a line break
    /// sends the line (see `send_line`), deleting deletes what was typed;
    /// nothing else is done there (`Enter`, `Backspace`, `Tab` do what else
    /// they do). Elsewhere, nothing is edited.
    pub(super) fn live_input(&mut self, action: &Action) -> Option<bool> {
        if self.source.is_some() || !action.changes_document() {
            return None;
        }
        let mark = self.output_mark()?;
        let end = self.output_end();
        // Past the output (where `Ctrl+End` goes) is its end.
        for s in &mut self.selections {
            for p in [&mut s.anchor, &mut s.head] {
                if *p == Pos::After(end) {
                    *p = Pos::Text(At::new(end, 0));
                }
            }
        }
        let inside = |p: Pos| matches!(p, Pos::Text(a) if (mark..=end).contains(&a.offset));
        if self.selections.is_empty() || !self.selections.iter().all(|s| inside(s.anchor) && inside(s.head)) {
            self.status = "the output is read-only: what it reads is typed at its end".into();
            return Some(false);
        }
        Some(match action {
            Action::Insert(t) => self.type_input(t),
            Action::Paste => {
                let t = self.clipboard.clone();
                self.type_input(&t)
            }
            Action::Cut => {
                let text = self.selected_text();
                if text.is_empty() {
                    return Some(false);
                }
                self.clipboard = text;
                self.copied = true;
                self.delete_input(true, mark, end)
            }
            Action::DeleteBackward | Action::DeleteForward => self.delete_input(*action == Action::DeleteBackward, mark, end),
            _ => false,
        })
    }

    /// Types text for the block of shell running to read: each line break
    /// sends the line typed.
    fn type_input(&mut self, t: &str) -> bool {
        if t.is_empty() {
            return false;
        }
        for (i, line) in t.split('\n').enumerate() {
            if i > 0 {
                self.send_line();
            }
            if !line.is_empty() {
                self.insert(line);
            }
        }
        true
    }

    /// Sends the line typed (from the mark to the end of the output) for
    /// the block of shell running to read, with its line break. It stays
    /// where it was typed, and a new line starts after it, where what it
    /// prints next goes, and the cursor.
    fn send_line(&mut self) {
        let Some(mark) = self.output_mark() else { return };
        let end = self.output_end();
        let line = self.doc.text.text[mark..end].to_string();
        let mut after = end;
        self.edit_text(|t| {
            let (at, shift) = t.insert(At::new(end, 0), "\n");
            after = at.offset;
            shift
        });
        let Some(live) = self.live.as_mut() else { return };
        live.running.send(&format!("{line}\n"));
        live.mark = after;
        self.selections = vec![Selection::caret(Pos::Text(At::new(after, 0)))];
        self.primary = 0;
        self.refresh();
    }

    /// Deletes what is typed for the block of shell running to read: what
    /// each cursor selects, or else the character before it (`back`) or
    /// after it, but not past the mark nor the end of the output.
    fn delete_input(&mut self, back: bool, mark: usize, end: usize) -> bool {
        let text = &self.doc.text.text;
        let mut ranges = vec![];
        for s in &self.selections {
            let (Pos::Text(a), Pos::Text(b)) = (s.anchor, s.head) else { continue };
            let (lo, hi) = (a.offset.min(b.offset), a.offset.max(b.offset));
            let range = if lo < hi {
                Some((lo, hi))
            } else if back {
                prev_boundary(text, lo).filter(|&j| j >= mark).map(|j| (j, lo))
            } else {
                text[lo..].chars().next().map(|c| (lo, lo + c.len_utf8())).filter(|&(_, j)| j <= end)
            };
            ranges.extend(range);
        }
        if ranges.is_empty() {
            return false;
        }
        // The last first, so that those before stay where they are.
        ranges.sort();
        ranges.dedup();
        let mut until = usize::MAX;
        for (from, to) in ranges.into_iter().rev() {
            let to = to.min(until);
            if from < to {
                self.edit_text(|t| t.delete(At::new(from, 0), to));
            }
            until = from;
        }
        self.refresh();
        self.normalize();
        true
    }

    /// Interrupts the block of shell running whose output this document is
    /// (as `Ctrl+C` on a terminal).
    pub(super) fn interrupt(&mut self) -> bool {
        let Some(live) = self.live.as_ref() else {
            self.status = "nothing runs here".into();
            return false;
        };
        live.running.interrupt();
        self.status = format!("interrupted {}", live.what);
        true
    }

    /// Ends the input of the block of shell running whose output this
    /// document is (as `Ctrl+D` on a terminal): what was typed and not sent
    /// is sent first, without a line break.
    pub(super) fn send_eof(&mut self) -> bool {
        let Some(mark) = self.output_mark() else {
            self.status = "nothing runs here".into();
            return false;
        };
        let end = self.output_end();
        let typed = self.doc.text.text[mark..end].to_string();
        let Some(live) = self.live.as_mut() else { return false };
        if !typed.is_empty() {
            live.running.send(&typed);
            // That text is read: the next end is the end.
            live.running.eof();
            live.mark = end;
        }
        live.running.eof();
        self.status = format!("ended the input of {}", live.what);
        true
    }

    /// The tasks to run: those of this document, as it is, and those of the
    /// documents linking to it (see `Index::backlinks`), by their names;
    /// with their names unique (see `Listed::label`).
    pub(super) fn list_tasks(&self) -> Vec<Listed> {
        let mut found = vec![];
        let link = |doc: &str, task: &Task| Target { doc: Some(doc.to_string()), loc: Location::Line(task.line, None) }.to_string();
        if self.opened == Opened::Document {
            let me = self.short_name();
            for task in shell::tasks(&self.doc) {
                found.push(Listed { label: String::new(), link: link(&me, &task), task, dir: None });
            }
        }
        if let Some(path) = &self.name {
            // Only a document has links of its own to follow outside `~/nat`.
            let index = Index::docs(if self.opened == Opened::Document { Some(path) } else { None });
            let mut others: Vec<PathBuf> = index.backlinks(path).into_iter().map(|(e, _)| e.path.clone()).collect();
            others.sort_by_key(|p| docs::short_name(p));
            others.dedup();
            for other in others {
                let Ok(doc) = Document::open(&other) else { continue };
                let name = docs::short_name(&other);
                let dir = tangle::dir(Some(&other), &doc.meta).and_then(|d| d.ok_or_else(|| "it has no directory".to_string()));
                for task in shell::tasks(&doc) {
                    found.push(Listed { label: String::new(), link: link(&name, &task), task, dir: Some(dir.clone()) });
                }
            }
        }
        let names: Vec<String> = found.iter().map(|l| l.task.name.clone()).collect();
        for (l, name) in found.iter_mut().zip(&names) {
            let twice = names.iter().filter(|n| *n == name).count() > 1;
            l.label = if twice { format!("{name} ({})", l.link) } else { name.clone() };
        }
        found
    }

    /// Runs the task listed (see `list_tasks`) as `label`: one of this
    /// document as its block is run (in its tangle directory, asked for
    /// when it has none); one of another in its tangle directory, or else
    /// its own.
    pub(super) fn run_task(&mut self, label: &str) -> bool {
        let label = label.trim();
        let Some(l) = self.tasks.iter().find(|l| l.label == label).cloned() else {
            self.status = format!("no task {label}");
            return false;
        };
        match l.dir {
            None => self.run_block(Some(l.task.offset)),
            Some(Ok(dir)) => self.start_running(shell::document(&l.link), l.link, &l.task.lang, &l.task.text, &dir),
            Some(Err(e)) => {
                self.status = format!("cannot run {}: {e}", l.link);
                false
            }
        }
    }

    /// Runs a shell command (by `$SHELL`) in the document's tangle
    /// directory, or else in its own (in a directory listed, in it): its
    /// output goes to a new document, in a window of its own.
    pub(super) fn run_shell_command(&mut self, command: &str) -> bool {
        let command = command.trim();
        if command.is_empty() {
            self.status = "no command".into();
            return false;
        }
        remember(command);
        let tangled = self.opened == Opened::Document && self.doc.meta(tangle::DIR).is_some_and(|d| !d.trim().is_empty());
        let dir = match tangle::dir(self.name.as_deref(), &self.doc.meta) {
            Ok(Some(d)) if tangled => d,
            Err(e) if tangled => {
                self.status = format!("cannot run {command}: {e}");
                return false;
            }
            _ => self.base_dir(),
        };
        self.start_running(shell::command_document(command), command.to_string(), &user_shell(), command, &dir)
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
