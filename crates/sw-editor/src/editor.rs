//! Editor state and the execution of editing actions.
//!
//! The editor is the *kernel* of editing: it keeps the selections (several
//! cursors, each possibly selecting text), keeps them valid across edits, and
//! interprets the actions of the language. What input does is decided by the
//! document: key bindings (`key`) and event handlers (`on_event`), which
//! receive key presses and clicks as `Event` values.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};

use sw_core::ir::{CellId, CtorRef};
use sw_core::value::{Data, Expansion, Handler, Motion};
use sw_core::{Action, Engine, Value};
use sw_graph::{Edit, Node, NodeId, Slot};

use crate::structure::{self, Family, StructView, Token, is_structural, slot_node};
use crate::view::{Pos, View, build};

/// The source of a cell opened for editing as text.
#[derive(Clone, Debug, PartialEq)]
pub struct SourceView {
    pub cell: CellId,
    pub buffer: String,
    /// Why the buffer does not parse (the cell keeps its last valid version).
    pub error: Option<String>,
}

/// Geometry the host provides for vertical movement and visual lines.
pub trait Layout {
    /// Position `delta` visual lines above (negative) or below (positive).
    fn vertical(&self, view: &View, block: usize, display: usize, delta: i32) -> Option<(usize, usize)>;
    /// Display range of the visual line containing the position.
    fn row_bounds(&self, view: &View, block: usize, display: usize) -> Option<(usize, usize)>;
}

/// Layout without geometry (no wrapping): lines are the text's own lines,
/// and columns are characters.
pub struct NoLayout;

/// `(start, end)` of each line of a block, `end` before its newline.
fn hard_lines(view: &View, block: usize) -> Vec<(usize, usize)> {
    let mut lines = vec![];
    let mut start = 0;
    for (i, c) in view.blocks[block].text().chars().enumerate() {
        if c == '\n' {
            lines.push((start, i));
            start = i + 1;
        }
    }
    lines.push((start, view.blocks[block].len));
    lines
}

impl Layout for NoLayout {
    fn vertical(&self, view: &View, block: usize, display: usize, delta: i32) -> Option<(usize, usize)> {
        let lines = hard_lines(view, block);
        let line = lines.iter().position(|&(s, e)| display >= s && display <= e)?;
        let column = display - lines[line].0;
        let (block, lines, target) = match line as i64 + delta as i64 {
            t if t < 0 => {
                let b = block.checked_sub(1)?;
                let l = hard_lines(view, b);
                let last = l.len() - 1;
                (b, l, last)
            }
            t if t as usize >= lines.len() => {
                let b = block + 1;
                if b >= view.blocks.len() {
                    return None;
                }
                (b, hard_lines(view, b), 0)
            }
            t => (block, lines, t as usize),
        };
        let (s, e) = lines[target];
        Some((block, (s + column).min(e)))
    }

    fn row_bounds(&self, view: &View, block: usize, display: usize) -> Option<(usize, usize)> {
        hard_lines(view, block).into_iter().find(|&(s, e)| display >= s && display <= e)
    }
}

/// A cursor: text from `anchor` to `head` is selected; when both are equal
/// it is a plain caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Pos,
    pub head: Pos,
}

impl Selection {
    pub fn caret(p: Pos) -> Selection {
        Selection { anchor: p, head: p }
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
}

pub struct Editor {
    pub engine: Engine,
    selections: Vec<Selection>,
    /// Index of the main selection (the one sources and scrolling follow).
    primary: usize,
    pub source: Option<SourceView>,
    /// The cell open for structural editing.
    pub structure: Option<StructView>,
    /// Index of the selected suggestion (see [`Editor::suggestions`]).
    suggestion: usize,
    /// The document's name: where it is saved (see `sw_core::files`: a
    /// name with a protocol, like `mem:notes`, picks where it lives).
    pub name: Option<PathBuf>,
    pub status: String,
    pub quit: bool,
    /// State of each event handler of the document, kept in memory.
    handler_states: Vec<(Rc<Handler>, Value)>,
    /// The source buffer changed during the current action.
    source_dirty: bool,
    view: View,
    messages: (Sender<String>, Receiver<String>),
    /// The document this one was visited from (`visit`), kept as it was:
    /// `return()` goes back to it.
    parent: Option<Box<Editor>>,
    /// Text copied or cut; the host keeps it in sync with the system's
    /// clipboard (see `copied`).
    pub clipboard: String,
    /// Set when text was copied: the host puts the clipboard on the system's.
    pub copied: bool,
    /// Documents to open in new windows (`open_window`), taken by the host.
    pub new_windows: Vec<PathBuf>,
}

fn prev_boundary(s: &str, i: usize) -> Option<usize> {
    s[..i].char_indices().next_back().map(|(j, _)| j)
}

fn next_boundary(s: &str, i: usize) -> Option<usize> {
    s[i..].chars().next().map(|c| i + c.len_utf8())
}

fn data(ctor: &str, fields: Vec<Value>) -> Value {
    Value::Data(Rc::new(Data { ctor: CtorRef::builtin(ctor).expect("builtin constructor"), fields }))
}

impl Editor {
    pub fn new(engine: Engine, name: Option<PathBuf>) -> Editor {
        let mut e = Editor {
            engine,
            selections: vec![],
            primary: 0,
            source: None,
            structure: None,
            suggestion: 0,
            name,
            status: String::new(),
            quit: false,
            handler_states: vec![],
            source_dirty: false,
            view: View::default(),
            messages: channel(),
            parent: None,
            clipboard: String::new(),
            copied: false,
            new_windows: vec![],
        };
        // No cursor until the document places one (a click, a key); but an
        // empty document has nothing to click: it can be typed into at once.
        e.refresh();
        if e.engine.items().is_empty() {
            e.set_caret(Pos::Gap(None));
            e.refresh();
        }
        e
    }

    /// Opens a document; a file that does not exist yet is a new, empty one.
    pub fn open_or_new(path: &Path) -> Result<Editor, String> {
        if sw_core::files::exists(path) {
            return Editor::open(path);
        }
        let engine = Engine::load_in("", path.parent().map(Path::to_path_buf)).map_err(|e| e.to_string())?;
        Ok(Editor::new(engine, Some(path.to_path_buf())))
    }

    pub fn open(path: impl Into<PathBuf>) -> Result<Editor, String> {
        let path = path.into();
        let engine = Engine::open(&path)?;
        Ok(Editor::new(engine, Some(path)))
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    /// Recomputes the document and the view.
    fn refresh(&mut self) {
        self.engine.update();
        let selected = match self.cursor() {
            Some(Pos::Slot(s)) => Some(s),
            _ => None,
        };
        self.view = build(&self.engine, self.source.as_ref(), self.structure.as_ref(), selected);
    }

    // ------------------------------------------------------------ queries

    pub fn selections(&self) -> &[Selection] {
        &self.selections
    }

    /// Index of the main selection in [`Editor::selections`].
    pub fn primary(&self) -> usize {
        self.primary
    }

    /// The main cursor.
    pub fn cursor(&self) -> Option<Pos> {
        self.selections.get(self.primary).map(|s| s.head)
    }

    /// Where a position is drawn: block and character index.
    pub fn location(&self, p: Pos) -> Option<(usize, usize)> {
        self.view.locate(p).map(|i| (self.view.stops[i].block, self.view.stops[i].display))
    }

    /// Where the main cursor is drawn.
    pub fn cursor_location(&self) -> Option<(usize, usize)> {
        self.cursor().and_then(|p| self.location(p))
    }

    /// Selected text, as `(block, from, to)` character ranges, for drawing.
    pub fn selected_ranges(&self) -> Vec<(usize, usize, usize)> {
        let mut out = vec![];
        for s in self.selections.iter().filter(|s| !s.is_empty()) {
            let (Some(a), Some(b)) = (self.location(s.anchor), self.location(s.head)) else { continue };
            let (a, b) = if a <= b { (a, b) } else { (b, a) };
            for block in a.0..=b.0 {
                let from = if block == a.0 { a.1 } else { 0 };
                let to = if block == b.0 { b.1 } else { self.view.blocks[block].len };
                if from < to {
                    out.push((block, from, to));
                }
            }
        }
        // A selected slot of the structural view shows as selected text.
        for s in &self.selections {
            if let Pos::Slot(slot) = s.head
                && let Some(r) = self.view.slot_range(slot)
                && r.start < r.end
            {
                out.push((r.block, r.start, r.end));
            }
        }
        out
    }

    /// Expansions offered for what is being typed at the main cursor: a word
    /// in a slot of code, or `\word` in prose. Later definitions of a name
    /// take precedence; an exact match comes first.
    pub fn suggestions(&self) -> Vec<Rc<Expansion>> {
        let Some((word, prose)) = self.typed_word() else { return vec![] };
        let mut seen: Vec<&str> = vec![];
        let mut out: Vec<Rc<Expansion>> = vec![];
        for e in self.engine.document().expansions.iter().rev() {
            if e.prose == prose && e.name.starts_with(&*word) && !seen.contains(&&*e.name) {
                seen.push(&e.name);
                out.push(e.clone());
            }
        }
        out.reverse();
        out.sort_by_key(|e| *e.name != *word);
        out
    }

    /// Index of the selected suggestion in [`Editor::suggestions`].
    pub fn suggestion_index(&self) -> usize {
        self.suggestion
    }

    /// The word being typed at the main cursor, and whether it is in prose.
    fn typed_word(&self) -> Option<(String, bool)> {
        let sel = self.selections.get(self.primary)?;
        if !sel.is_empty() {
            return None;
        }
        match sel.head {
            Pos::Token(_) => {
                let t = self.structure.as_ref()?.token.as_ref()?;
                let word = t.text.trim();
                (!word.is_empty() && matches!(t.slot, Slot::Node(_))).then(|| (word.to_string(), false))
            }
            Pos::Prose { node, offset } => {
                let text = self.prose_text(node)?;
                let before = text.get(..offset)?;
                let bs = before.rfind('\\')?;
                let word = &before[bs + 1..];
                word.chars().all(|c| c.is_alphanumeric() || c == '_').then(|| (word.to_string(), true))
            }
            _ => None,
        }
    }

    /// Order of a position in the document (index of its stop).
    fn order(&self, p: Pos) -> Option<usize> {
        self.view.locate(p)
    }

    /// The cell a position belongs to.
    fn cell_of(&self, p: Pos) -> Option<CellId> {
        match p {
            Pos::Source(_) => self.source.as_ref().map(|s| s.cell),
            Pos::Slot(_) | Pos::Token(_) => self.structure.as_ref().map(|s| s.cell),
            Pos::Cell(c) => Some(c),
            Pos::Prose { node, .. } => self.engine.graph().cell_of(self.engine.doc(), node),
            Pos::Gap(_) => None,
        }
    }

    // ------------------------------------------------------------- input

    /// Delivers a key press: to the event handlers, then to the key bindings.
    /// Returns whether something handled it.
    pub fn key(&mut self, name: &str, layout: &dyn Layout) -> bool {
        let event = data("Key", vec![Value::text(name)]);
        if self.dispatch(event, layout) {
            return true;
        }
        match self.engine.document().key(name).cloned() {
            Some(a) => {
                self.run(&a, layout);
                true
            }
            None => false,
        }
    }

    /// Delivers a click on character `display` of `block`. `button` is named
    /// like keys (`"Left"`, `"Shift+Left"`, `"Right"`…) and `count` is 2 or 3
    /// for double and triple clicks. Clicks only reach event handlers: a
    /// document without one ignores the mouse.
    pub fn pointer(&mut self, button: &str, count: u32, block: usize, display: usize, layout: &dyn Layout) -> bool {
        // A left click on a button of the text runs its action.
        if button == "Left"
            && let Some(action) = self.view.button_at(block, display).cloned()
        {
            self.run(&action, layout);
            return true;
        }
        let Some(pos) = self.pos_at(block, display) else { return false };
        let event = data("Click", vec![Value::text(button), Value::Int(count as i64), Value::Pos(pos)]);
        self.dispatch(event, layout)
    }

    /// The position for character `display` of `block`. In a structure, a
    /// node's own text (a keyword, an operator) stands for the node.
    fn pos_at(&self, block: usize, display: usize) -> Option<Pos> {
        Some(match self.view.cell_at(block, display) {
            _ if let Some(slot) = self.view.slot_at(block, display) => Pos::Slot(slot),
            Some(cell) => Pos::Cell(cell),
            None => self.view.stops[self.view.nearest(block, display)?].pos,
        })
    }

    /// Delivers a drag of the mouse with `button` held (named like clicks)
    /// from character `from` to `to`, each `(block, display)`: a `Drag`
    /// event, to the event handlers only.
    pub fn drag(&mut self, button: &str, from: (usize, usize), to: (usize, usize), layout: &dyn Layout) -> bool {
        let (Some(a), Some(b)) = (self.pos_at(from.0, from.1), self.pos_at(to.0, to.1)) else { return false };
        let event = data("Drag", vec![Value::text(button), Value::Pos(a), Value::Pos(b)]);
        self.dispatch(event, layout)
    }

    /// The selected text of every selection, one per line.
    pub fn selected_text(&self) -> String {
        let mut parts = vec![];
        for s in &self.selections {
            let (lo, hi) = self.ordered(*s);
            let (Some(a), Some(b)) = (self.location(lo), self.location(hi)) else { continue };
            let mut text = String::new();
            for block in a.0..=b.0 {
                let chars: Vec<char> = self.view.blocks[block].text().chars().collect();
                let from = if block == a.0 { a.1 } else { 0 };
                let to = if block == b.0 { b.1 } else { chars.len() };
                if block > a.0 {
                    text.push('\n');
                }
                text.extend(&chars[from.min(chars.len())..to.min(chars.len()).max(from.min(chars.len()))]);
            }
            if !text.is_empty() {
                parts.push(text);
            }
        }
        parts.join("\n")
    }

    /// Delivers a click outside the document's text (`ClickOutside`).
    pub fn pointer_outside(&mut self, button: &str, count: u32, layout: &dyn Layout) -> bool {
        let event = data("ClickOutside", vec![Value::text(button), Value::Int(count as i64)]);
        self.dispatch(event, layout)
    }

    /// Runs the action of a document button.
    pub fn click(&mut self, label: &str, layout: &dyn Layout) -> bool {
        match self.engine.document().button(label).cloned() {
            Some(a) => {
                self.run(&a, layout);
                true
            }
            None => false,
        }
    }

    /// Offers an event to the document's handlers in order, until one does
    /// not `pass()`. A handler that fails is skipped (and reported), so a
    /// broken handler cannot lock the document.
    fn dispatch(&mut self, event: Value, layout: &dyn Layout) -> bool {
        let handlers = self.engine.document().handlers.clone();
        let old = std::mem::take(&mut self.handler_states);
        self.handler_states = handlers
            .iter()
            .map(|h| {
                let state = old.iter().find(|(o, _)| Rc::ptr_eq(o, h)).map_or_else(|| h.init.clone(), |(_, s)| s.clone());
                (h.clone(), state)
            })
            .collect();
        for i in 0..handlers.len() {
            let (h, state) = self.handler_states[i].clone();
            let result = self.engine.call_loading(&h.handle, vec![state, event.clone()]);
            let (state, action) = match result {
                Ok(Value::Tuple(r)) if r.len() == 2 => match &r[1] {
                    Value::Action(a) => (r[0].clone(), (**a).clone()),
                    other => {
                        self.status = format!("event handler returned {other} instead of an action");
                        continue;
                    }
                },
                Ok(other) => {
                    self.status = format!("event handler returned {other}");
                    continue;
                }
                Err(e) => {
                    self.status = format!("event handler failed: {e}");
                    continue;
                }
            };
            if let Some(slot) = self.handler_states.get_mut(i) {
                slot.1 = state;
            }
            if action != Action::Pass {
                self.run(&action, layout);
                return true;
            }
        }
        false
    }

    /// Collects output of finished commands into the status line, and
    /// recomputes the document when files it uses (modules, files read by
    /// cells) changed on disk.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if self.engine.files_changed() {
            self.refresh();
            changed = true;
        }
        while let Ok(m) = self.messages.1.try_recv() {
            self.status = m;
            changed = true;
        }
        changed
    }

    /// Runs an action; all its edits undo as one step.
    pub fn run(&mut self, action: &Action, layout: &dyn Layout) {
        self.engine.begin_group();
        self.exec(action, layout);
        if std::mem::take(&mut self.source_dirty) {
            self.reparse();
        }
        self.merge_prose();
        self.engine.end_group();
    }

    /// Merges prose cells that became adjacent and removes empty ones (the
    /// cell whose source or structure is open is left alone until it
    /// closes), moving cursors along.
    fn merge_prose(&mut self) {
        let keep = self.source.as_ref().map(|s| s.cell).or(self.structure.as_ref().map(|s| s.cell));
        let merges = self.engine.merge_adjacent_prose(keep);
        let empty = self.engine.remove_empty_prose(keep);
        if merges.is_empty() && empty.is_empty() {
            return;
        }
        // Cursors in a removed empty cell go to the gap it leaves.
        for r in &empty {
            self.map(|q| match q {
                Pos::Prose { node, .. } if node == r.node => Pos::Gap(r.after),
                Pos::Cell(c) if c == r.cell => Pos::Gap(r.after),
                q => q,
            });
        }
        for m in &merges {
            self.map(|q| match q {
                Pos::Prose { node, offset } if node == m.removed_node => Pos::Prose { node: m.into, offset: m.offset + offset },
                Pos::Cell(c) if c == m.removed => Pos::Prose { node: m.into, offset: m.offset },
                q => q,
            });
        }
        self.refresh();
        self.normalize();
    }

    /// Runs an action; returns false when it did not apply (nothing to
    /// expand, no enclosing node…), for [`Action::Either`].
    fn exec(&mut self, action: &Action, layout: &dyn Layout) -> bool {
        match action {
            Action::Seq(xs) => xs.iter().for_each(|a| {
                self.exec(a, layout);
            }),
            Action::Either(a, b) => return self.exec(a, layout) || self.exec(b, layout),
            Action::Pass => {}
            Action::Command(cmd, None) => self.command(cmd),
            Action::Command(cmd, Some(path)) => self.command_to(cmd, path),
            Action::WriteFile(path, text) => self.write_file(path, text),
            Action::Export(path, backend) => match self.engine.export(&backend.0) {
                Ok(text) => {
                    self.write_file(path, &text);
                    if self.status.starts_with("wrote ") {
                        self.status = self.status.replacen("wrote", "exported", 1);
                    }
                }
                Err(e) => self.status = format!("cannot export {path}: {e}"),
            },
            Action::Insert(t) => self.insert(t),
            Action::DeleteBackward => self.delete(true),
            Action::DeleteForward => self.delete(false),
            Action::Move(m) => self.motion(*m, MotionKind::Move, layout),
            Action::Extend(m) => self.motion(*m, MotionKind::Extend, layout),
            Action::AddCursor(m) => self.motion(*m, MotionKind::Add, layout),
            Action::NoCursor => {
                self.selections.clear();
                self.primary = 0;
                self.settle(true);
            }
            Action::SingleCursor => {
                if let Some(s) = self.selections.get(self.primary).copied() {
                    self.selections = vec![s];
                    self.primary = 0;
                }
            }
            Action::Undo | Action::Redo => {
                if std::mem::take(&mut self.source_dirty) {
                    self.reparse();
                }
                // What was being typed is dropped, not committed.
                if let Some(sv) = self.structure.as_mut()
                    && let Some(t) = sv.token.take()
                {
                    self.map(|q| if matches!(q, Pos::Token(_)) { Pos::Slot(t.slot) } else { q });
                }
                let done = if *action == Action::Undo { self.engine.undo() } else { self.engine.redo() };
                if !done {
                    self.status = format!("nothing to {}", if *action == Action::Undo { "undo" } else { "redo" });
                }
                self.resync_source();
                self.refresh();
                self.collapse();
                self.normalize();
                self.resync_structure();
            }
            Action::Save => self.save(),
            Action::Quit => self.quit = true,
            Action::Visit(path) => self.visit(path),
            Action::OpenWindow(path) => self.new_windows.push(path.to_path_buf()),
            Action::Rename(name) => self.rename(name),
            Action::Copy | Action::Cut => {
                let text = self.selected_text();
                if text.is_empty() {
                    return false;
                }
                self.clipboard = text;
                self.copied = true;
                if *action == Action::Cut {
                    self.delete(true);
                }
            }
            Action::Paste => {
                if self.clipboard.is_empty() {
                    return false;
                }
                let t = self.clipboard.clone();
                self.insert(&t);
            }
            Action::Return => self.go_back(),
            Action::ToggleSource => {
                if self.source.is_some() {
                    self.close_source();
                } else if let Some(cell) = self.structure.as_ref().map(|s| s.cell) {
                    // From the structure to the text of the same cell.
                    self.finish_structure();
                    if self.engine.cell_index(cell).is_some() {
                        self.open_cell(cell, true);
                    } else {
                        self.selections.clear();
                        self.refresh();
                    }
                } else {
                    self.open_source();
                }
            }
            Action::NewCodeCell => self.new_code_cell(),
            Action::Expand => return self.expand(),
            Action::NextSuggestion | Action::PrevSuggestion => {
                let n = self.suggestions().len();
                if n == 0 {
                    return false;
                }
                self.suggestion = if *action == Action::NextSuggestion { (self.suggestion + 1) % n } else { (self.suggestion + n - 1) % n };
            }
            Action::SelectParent => return self.select_parent(),
            Action::Unwrap => return self.unwrap(),
            Action::AddSibling => return self.add_sibling(),
        }
        true
    }

    // ------------------------------------------------------------ cursor

    /// Where `m` takes a cursor at `p`.
    fn target(&self, p: Pos, m: Motion, layout: &dyn Layout) -> Option<Pos> {
        let n = self.view.stops.len();
        let stop = |i: usize| self.view.stops.get(i).map(|s| s.pos);
        let here = self.order(p);
        match m {
            Motion::Left => here.map(|i| stop(i.saturating_sub(1))).unwrap_or_else(|| stop(0)),
            Motion::Right => here.map(|i| stop((i + 1).min(n.saturating_sub(1)))).unwrap_or_else(|| stop(0)),
            Motion::Up | Motion::Down => {
                let (block, display) = self.location(p)?;
                let delta = if m == Motion::Up { -1 } else { 1 };
                let (b, d) = layout.vertical(&self.view, block, display, delta)?;
                self.view.nearest(b, d).and_then(stop)
            }
            Motion::LineStart | Motion::LineEnd => {
                let (block, display) = self.location(p)?;
                let (lo, hi) = layout.row_bounds(&self.view, block, display).unwrap_or((0, usize::MAX));
                let row = self.view.stops.iter().filter(|s| s.block == block && s.display >= lo && s.display <= hi);
                let s = if m == Motion::LineEnd { row.max_by_key(|s| s.display) } else { row.min_by_key(|s| s.display) };
                s.map(|s| s.pos)
            }
            Motion::DocStart => stop(0),
            Motion::DocEnd => stop(n.checked_sub(1)?),
            Motion::WordLeft | Motion::WordRight => {
                let forward = m == Motion::WordRight;
                let mut i = here?;
                let mut texts: std::collections::HashMap<usize, Vec<char>> = std::collections::HashMap::new();
                // The character crossed going from stop `i` to the next one
                // (or the previous one), if both are in the same block.
                let mut crossed = |i: usize| -> Option<char> {
                    let j = if forward { i.checked_add(1).filter(|j| *j < n)? } else { i.checked_sub(1)? };
                    let (a, b) = (&self.view.stops[i], &self.view.stops[j]);
                    if a.block != b.block || a.display.abs_diff(b.display) != 1 {
                        return None;
                    }
                    let chars = texts.entry(a.block).or_insert_with(|| self.view.blocks[a.block].text().chars().collect());
                    chars.get(a.display.min(b.display)).copied()
                };
                let word = |c: char| c.is_alphanumeric() || c == '_';
                let step = |i: usize| if forward { i + 1 } else { i - 1 };
                let start = i;
                while crossed(i).is_some_and(|c| !word(c)) {
                    i = step(i);
                }
                while crossed(i).is_some_and(word) {
                    i = step(i);
                }
                if i == start {
                    i = if forward { (i + 1).min(n.saturating_sub(1)) } else { i.saturating_sub(1) };
                }
                stop(i)
            }
            Motion::To(p) => self.order(p).map(|_| p),
        }
    }

    fn motion(&mut self, m: Motion, kind: MotionKind, layout: &dyn Layout) {
        let before = self.cursor();
        // The structural view has a single cursor selecting slots.
        let kind = if self.structure.is_some() && kind == MotionKind::Extend { MotionKind::Move } else { kind };
        match kind {
            // Without cursors, a motion starts one: where it leads from the
            // start of the document (from its end for Left and Up).
            MotionKind::Move | MotionKind::Extend if self.selections.is_empty() => {
                let n = self.view.stops.len();
                let at = match m {
                    Motion::Left | Motion::Up => n.checked_sub(1).and_then(|i| self.view.stops.get(i)),
                    _ => self.view.stops.first(),
                }
                .map(|s| s.pos);
                let to = match m {
                    Motion::Left | Motion::Right | Motion::Up | Motion::Down => at,
                    _ => at.and_then(|p| self.target(p, m, layout)),
                };
                if let Some(p) = to {
                    self.set_caret(p);
                }
            }
            MotionKind::Move => {
                for i in 0..self.selections.len() {
                    let s = self.selections[i];
                    let (lo, hi) = self.ordered(s);
                    let to = match m {
                        // Left and Right first collapse a selection to its edge.
                        Motion::Left if !s.is_empty() => Some(lo),
                        Motion::Right if !s.is_empty() => Some(hi),
                        _ => self.target(s.head, m, layout),
                    };
                    if let Some(p) = to {
                        self.selections[i] = Selection::caret(p);
                    }
                }
            }
            MotionKind::Extend => {
                for i in 0..self.selections.len() {
                    if let Some(p) = self.target(self.selections[i].head, m, layout) {
                        self.selections[i].head = p;
                    }
                }
            }
            MotionKind::Add => {
                let Some(from) = self.cursor().or_else(|| self.view.stops.first().map(|s| s.pos)) else { return };
                if let Some(p) = self.target(from, m, layout) {
                    // Cursors are added in the same piece of text: an open
                    // source does not mix with cursors elsewhere.
                    if self.structure.is_none() && (self.source.is_none() || matches!(p, Pos::Source(_))) {
                        self.selections.push(Selection::caret(p));
                        self.primary = self.selections.len() - 1;
                    }
                }
            }
        }
        self.normalize();
        let forward = match (before.and_then(|p| self.order(p)), self.cursor().and_then(|p| self.order(p))) {
            (Some(a), Some(b)) => b >= a,
            _ => true,
        };
        self.settle(forward);
    }

    /// A selection's ends in document order.
    fn ordered(&self, s: Selection) -> (Pos, Pos) {
        match (self.order(s.anchor), self.order(s.head)) {
            (Some(a), Some(h)) if h < a => (s.head, s.anchor),
            (Some(a), Some(h)) if h == a => {
                // Same stop: compare offsets inside the same text.
                match (s.anchor, s.head) {
                    (Pos::Prose { offset: x, .. }, Pos::Prose { offset: y, .. })
                    | (Pos::Source(x), Pos::Source(y))
                    | (Pos::Token(x), Pos::Token(y))
                        if y < x =>
                    {
                        (s.head, s.anchor)
                    }
                    _ => (s.anchor, s.head),
                }
            }
            _ => (s.anchor, s.head),
        }
    }

    /// Drops selections whose positions no longer exist and merges
    /// overlapping ones, keeping track of the main one.
    fn normalize(&mut self) {
        let primary = self.selections.get(self.primary).copied();
        let valid = |e: &Editor, p: Pos| match p {
            Pos::Source(o) => e.source.as_ref().is_some_and(|s| o <= s.buffer.len()),
            Pos::Prose { node, offset } => match e.engine.graph().try_get(node) {
                Some(Node::Prose(t)) => offset <= t.len() && e.order(p).is_some(),
                _ => false,
            },
            Pos::Cell(c) => e.engine.cell_index(c).is_some() && e.order(p).is_some(),
            Pos::Gap(after) => after.is_none_or(|c| e.engine.cell_index(c).is_some()) && e.order(p).is_some(),
            Pos::Slot(s) => e.structure.is_some() && e.engine.graph().try_get(slot_node(s)).is_some() && e.order(p).is_some(),
            Pos::Token(o) => e.structure.as_ref().and_then(|s| s.token.as_ref()).is_some_and(|t| o <= t.text.len()),
        };
        let mut sels: Vec<(usize, usize, Selection)> = self
            .selections
            .iter()
            .filter(|s| valid(self, s.anchor) && valid(self, s.head))
            .map(|s| {
                let (lo, hi) = self.ordered(*s);
                (self.order(lo).unwrap_or(0), self.order(hi).unwrap_or(0), *s)
            })
            .collect();
        sels.sort_by_key(|(lo, hi, _)| (*lo, *hi));
        let mut merged: Vec<(usize, usize, Selection)> = vec![];
        let mut new_primary = None;
        for (lo, hi, s) in sels {
            let is_primary = Some(s) == primary;
            match merged.last_mut() {
                // Overlapping selections (or two carets at the same place) merge.
                Some(last) if lo < last.1 || (lo, hi) == (last.0, last.1) => {
                    if hi > last.1 {
                        last.1 = hi;
                        let (start, _) = self.ordered(last.2);
                        let (_, end) = self.ordered(s);
                        last.2 = Selection { anchor: start, head: end };
                    }
                    if is_primary {
                        new_primary = Some(merged.len() - 1);
                    }
                }
                _ => {
                    if is_primary {
                        new_primary = Some(merged.len());
                    }
                    merged.push((lo, hi, s));
                }
            }
        }
        self.selections = merged.into_iter().map(|(_, _, s)| s).collect();
        if self.selections.is_empty() {
            self.primary = 0;
        } else {
            self.primary = new_primary.unwrap_or(self.selections.len() - 1);
        }
    }

    /// Keeps only the main cursor, as a caret.
    fn collapse(&mut self) {
        if let Some(p) = self.cursor() {
            self.set_caret(p);
        }
    }

    fn set_caret(&mut self, p: Pos) {
        self.selections = vec![Selection::caret(p)];
        self.primary = 0;
    }

    /// Makes the source view follow the main cursor: a cell under the caret
    /// is edited through its source (entered at its start when moving
    /// forward, at its end when moving back), and a source the main cursor
    /// left is closed.
    fn settle(&mut self, forward: bool) {
        let Some(sel) = self.selections.get(self.primary).copied() else {
            // No cursor: nothing is being edited.
            if self.source.is_some() {
                self.finish_source();
                self.refresh();
            }
            if self.structure.is_some() {
                self.finish_structure();
                self.refresh();
            }
            return;
        };
        match sel.head {
            Pos::Source(_) if self.source.is_some() => {}
            Pos::Token(_) if self.structure.is_some() => {}
            Pos::Slot(_) if self.structure.is_some() => {
                // Moving out of the token commits it.
                if self.structure.as_ref().is_some_and(|s| s.token.is_some()) {
                    self.commit_token();
                    self.refresh();
                    self.normalize();
                }
            }
            Pos::Cell(c) if sel.is_empty() => {
                if self.source.as_ref().is_some_and(|s| s.cell != c) {
                    self.finish_source();
                }
                if self.structure.as_ref().is_some_and(|s| s.cell != c) {
                    self.finish_structure();
                }
                if self.engine.cell_index(c).is_some() {
                    self.open_structure(c, forward);
                }
            }
            _ => {
                if self.source.is_some() || self.structure.is_some() {
                    self.finish_source();
                    self.finish_structure();
                    self.collapse();
                    self.refresh();
                    self.normalize();
                }
            }
        }
    }

    // ----------------------------------------------------------- editing

    fn prose_text(&self, node: NodeId) -> Option<String> {
        match self.engine.graph().try_get(node)? {
            Node::Prose(t) => Some(t.clone()),
            _ => None,
        }
    }

    /// Applies `f` to every position of every selection.
    fn map(&mut self, f: impl Fn(Pos) -> Pos) {
        for s in &mut self.selections {
            s.anchor = f(s.anchor);
            s.head = f(s.head);
        }
    }

    /// Inserts text at a position, moving the positions after it.
    fn insert_at(&mut self, p: Pos, t: &str) {
        match p {
            Pos::Source(off) => {
                let Some(src) = self.source.as_mut() else { return };
                let off = off.min(src.buffer.len());
                src.buffer.insert_str(off, t);
                self.source_dirty = true;
                let n = t.len();
                self.map(|q| match q {
                    Pos::Source(o) if o >= off => Pos::Source(o + n),
                    q => q,
                });
            }
            Pos::Prose { node, offset } => {
                let Some(mut text) = self.prose_text(node) else { return };
                let offset = offset.min(text.len());
                text.insert_str(offset, t);
                self.engine.apply(Edit::Replace { id: node, node: Node::Prose(text) });
                let n = t.len();
                self.map(|q| match q {
                    Pos::Prose { node: m, offset: o } if m == node && o >= offset => Pos::Prose { node, offset: o + n },
                    q => q,
                });
            }
            Pos::Gap(after) => {
                // Text started between cells is a new prose cell there.
                let index = match after {
                    None => 0,
                    Some(c) => match self.engine.cell_index(c) {
                        Some(i) => i + 1,
                        None => return,
                    },
                };
                if self.engine.insert_items(index, &format!("/*{}*/", sw_syntax::escape_prose(t))).is_err() {
                    return;
                }
                let Some((node, _)) = self.engine.prose_cell(self.engine.items()[index]) else { return };
                let n = t.len();
                self.map(|q| if q == p { Pos::Prose { node, offset: n } } else { q });
            }
            Pos::Cell(_) | Pos::Slot(_) | Pos::Token(_) => {}
        }
    }

    /// Deletes the text between two positions of the same text.
    fn delete_between(&mut self, a: Pos, b: Pos) {
        match (a, b) {
            (Pos::Source(x), Pos::Source(y)) => {
                let Some(src) = self.source.as_mut() else { return };
                let (x, y) = (x.min(y).min(src.buffer.len()), x.max(y).min(src.buffer.len()));
                if x == y {
                    return;
                }
                src.buffer.replace_range(x..y, "");
                self.source_dirty = true;
                self.map(|q| match q {
                    Pos::Source(o) if o >= y => Pos::Source(o - (y - x)),
                    Pos::Source(o) if o > x => Pos::Source(x),
                    q => q,
                });
            }
            (Pos::Prose { node, offset: x }, Pos::Prose { node: n2, offset: y }) if node == n2 => {
                let Some(mut text) = self.prose_text(node) else { return };
                let (x, y) = (x.min(y).min(text.len()), x.max(y).min(text.len()));
                if x == y {
                    return;
                }
                text.replace_range(x..y, "");
                self.engine.apply(Edit::Replace { id: node, node: Node::Prose(text) });
                self.map(|q| match q {
                    Pos::Prose { node: m, offset: o } if m == node && o >= y => Pos::Prose { node, offset: o - (y - x) },
                    Pos::Prose { node: m, offset: o } if m == node && o > x => Pos::Prose { node, offset: x },
                    q => q,
                });
            }
            _ => {}
        }
    }

    /// Deletes the selected text of a selection. Across several prose
    /// nodes, the text of each is deleted; code cells in between stay.
    fn delete_selection(&mut self, s: Selection) {
        let (lo, hi) = self.ordered(s);
        match (lo, hi) {
            (Pos::Source(_), Pos::Source(_)) => return self.delete_between(lo, hi),
            (Pos::Prose { node: a, .. }, Pos::Prose { node: b, .. }) if a == b => return self.delete_between(lo, hi),
            _ => {}
        }
        let (Some(i), Some(j)) = (self.order(lo), self.order(hi)) else { return };
        // Ranges per prose node, from the stops between the two ends.
        let mut ranges: Vec<(NodeId, usize, usize)> = vec![];
        for st in &self.view.stops[i..=j] {
            if let Pos::Prose { node, offset } = st.pos {
                let offset = match (lo, hi) {
                    (Pos::Prose { node: n, offset: o }, _) if n == node && st.pos == self.view.stops[i].pos => o,
                    (_, Pos::Prose { node: n, offset: o }) if n == node && st.pos == self.view.stops[j].pos => o,
                    _ => offset,
                };
                match ranges.iter_mut().find(|r| r.0 == node) {
                    Some(r) => {
                        r.1 = r.1.min(offset);
                        r.2 = r.2.max(offset);
                    }
                    None => ranges.push((node, offset, offset)),
                }
            }
        }
        for (node, x, y) in ranges {
            self.delete_between(Pos::Prose { node, offset: x }, Pos::Prose { node, offset: y });
        }
    }

    fn insert(&mut self, t: &str) {
        self.suggestion = 0;
        if let Some(head) = self.cursor().filter(|p| is_structural(*p) && self.structure.is_some()) {
            self.struct_insert(head, t);
            self.refresh();
            self.normalize();
            return;
        }
        for i in 0..self.selections.len() {
            let s = self.selections[i];
            if !s.is_empty() {
                self.delete_selection(s);
                let (lo, _) = self.ordered(self.selections[i]);
                self.selections[i] = Selection::caret(lo);
            }
            self.insert_at(self.selections[i].head, t);
        }
        self.refresh();
        self.normalize();
    }

    fn delete(&mut self, backward: bool) {
        self.suggestion = 0;
        if let Some(head) = self.cursor().filter(|p| is_structural(*p) && self.structure.is_some()) {
            self.struct_delete(head, backward);
            self.refresh();
            self.normalize();
            return;
        }
        if self.selections.iter().all(|s| s.is_empty() && matches!(s.head, Pos::Cell(_))) {
            self.status = "this is code: open its source to edit it".into();
            return;
        }
        for i in 0..self.selections.len() {
            let s = self.selections[i];
            if !s.is_empty() {
                self.delete_selection(s);
                let (lo, _) = self.ordered(self.selections[i]);
                self.selections[i] = Selection::caret(lo);
                continue;
            }
            let other = match s.head {
                Pos::Source(off) => self.source.as_ref().and_then(|src| {
                    let off = off.min(src.buffer.len());
                    if backward { prev_boundary(&src.buffer, off) } else { next_boundary(&src.buffer, off) }.map(Pos::Source)
                }),
                Pos::Prose { node, offset } => self.prose_text(node).and_then(|text| {
                    let offset = offset.min(text.len());
                    if backward { prev_boundary(&text, offset) } else { next_boundary(&text, offset) }
                        .map(|o| Pos::Prose { node, offset: o })
                }),
                Pos::Cell(_) | Pos::Gap(_) | Pos::Slot(_) | Pos::Token(_) => None,
            };
            if let Some(o) = other {
                self.delete_between(s.head, o);
            }
        }
        self.refresh();
        self.normalize();
    }

    // ------------------------------------------------------------ source

    fn open_cell(&mut self, cell: CellId, at_start: bool) {
        let buffer = sw_syntax::print_item(self.engine.graph(), cell);
        let offset = if at_start { 0 } else { buffer.len() };
        self.source = Some(SourceView { cell, buffer, error: None });
        self.set_caret(Pos::Source(offset));
        self.refresh();
    }

    /// Opens the source of the cell under the main cursor (prose included).
    fn open_source(&mut self) {
        let Some(p) = self.cursor() else { return };
        let Some(cell) = self.cell_of(p) else { return };
        let buffer = sw_syntax::print_item(self.engine.graph(), cell);
        // Keep the cursor at the same text when it was inside a prose literal.
        let offset = match p {
            Pos::Prose { node, offset } => self.prose_text(node).and_then(|text| {
                let literal = format!("/*{}*/", sw_syntax::escape_prose(&text));
                let at = buffer.find(&literal)?;
                Some(at + 2 + sw_syntax::escape_prose(&text[..offset.min(text.len())]).len())
            }),
            _ => None,
        };
        self.source = Some(SourceView { cell, buffer, error: None });
        self.set_caret(Pos::Source(offset.unwrap_or(0)));
        self.refresh();
    }

    /// Closes the source on request, leaving the cursor on its cell (which
    /// stays closed until the cursor moves).
    fn close_source(&mut self) {
        let Some(cell) = self.source.as_ref().map(|s| s.cell) else { return };
        let prev = self.engine.cell_index(cell).and_then(|i| i.checked_sub(1)).map(|i| self.engine.items()[i]);
        self.finish_source();
        self.refresh();
        // The cursor goes right after the cell (or where it was, if removed).
        let after = if self.engine.cell_index(cell).is_some() { Some(cell) } else { prev };
        let p = self.after_cell(after);
        match p.filter(|p| self.order(*p).is_some()) {
            Some(p) => self.set_caret(p),
            None => self.selections.clear(),
        }
    }

    /// The place right after a cell (`None`: the start of the document): the
    /// start of the prose that follows, the end of the cell if it is prose,
    /// or else the gap between cells.
    fn after_cell(&self, cell: Option<CellId>) -> Option<Pos> {
        let next = match cell {
            None => 0,
            Some(c) => self.engine.cell_index(c)? + 1,
        };
        if let Some(&n) = self.engine.items().get(next)
            && let Some((node, _)) = self.engine.prose_cell(n)
        {
            return Some(Pos::Prose { node, offset: 0 });
        }
        if let Some(c) = cell
            && let Some((node, text)) = self.engine.prose_cell(c)
        {
            return Some(Pos::Prose { node, offset: text.len() });
        }
        Some(Pos::Gap(cell))
    }

    /// Takes the source view down: an empty buffer removes its cell, one
    /// that does not parse leaves the last valid version. Returns the cell.
    fn finish_source(&mut self) -> Option<CellId> {
        if std::mem::take(&mut self.source_dirty) {
            self.reparse();
        }
        let src = self.source.take()?;
        if src.buffer.trim().is_empty() {
            if let Some(i) = self.engine.cell_index(src.cell) {
                let _ = self.engine.remove_item(i);
            }
        } else if src.error.is_some() {
            self.status = "the source did not parse; the last valid version was kept".into();
        }
        Some(src.cell)
    }

    /// Applies the source buffer to its cell when it parses.
    fn reparse(&mut self) {
        let Some(src) = self.source.as_mut() else { return };
        let Some(index) = self.engine.cell_index(src.cell) else {
            self.source = None;
            return self.refresh();
        };
        if src.buffer.trim().is_empty() {
            src.error = Some("empty (closing the source removes the cell)".into());
        } else {
            match self.engine.set_item(index, &src.buffer) {
                Ok(()) => src.error = None,
                Err(e) => src.error = Some(e.to_string()),
            }
        }
        self.refresh();
    }

    /// After undo/redo the open buffer shows the cell as it now is.
    fn resync_source(&mut self) {
        let Some(src) = &self.source else { return };
        if self.engine.cell_index(src.cell).is_none() {
            self.source = None;
            return;
        }
        let buffer = sw_syntax::print_item(self.engine.graph(), src.cell);
        let len = buffer.len();
        self.source = Some(SourceView { cell: src.cell, buffer, error: None });
        self.map(|q| match q {
            Pos::Source(o) => Pos::Source(o.min(len)),
            q => q,
        });
    }

    fn new_code_cell(&mut self) {
        let anchor_cell = match (self.source.as_ref(), self.structure.as_ref()) {
            (Some(s), _) => Some(s.cell),
            (_, Some(s)) => Some(s.cell),
            _ => self.cursor().and_then(|p| self.cell_of(p)),
        };
        let gap = match self.cursor() {
            Some(Pos::Gap(after)) => Some(after),
            _ => None,
        };
        // Inside the text of a prose cell, the text is split there and the
        // code goes between its two halves.
        if self.source.is_none()
            && self.structure.is_none()
            && let Some(Pos::Prose { node, offset }) = self.cursor()
            && let Some(cell) = anchor_cell
            && self.engine.prose_cell(cell).is_some_and(|(n, _)| n == node)
            && let Some(text) = self.prose_text(node)
            && offset > 0
            && offset < text.len()
            && let Some(index) = self.engine.cell_index(cell)
        {
            let (before, after) = (text[..offset].to_string(), text[offset..].to_string());
            self.engine.apply(Edit::Replace { id: node, node: Node::Prose(before) });
            let (hole_cell, rest) = self.engine.detached(|g| {
                let h = g.add(Node::Hole);
                let hc = g.add(Node::ExprItem(h));
                let p = g.add(Node::Prose(after));
                (hc, g.add(Node::ExprItem(p)))
            });
            self.engine.insert_cells(index + 1, &[hole_cell, rest]);
            let Node::ExprItem(hole) = *self.engine.graph().get(hole_cell) else { return };
            self.structure = Some(StructView { cell: hole_cell, token: None });
            self.set_caret(Pos::Slot(Slot::Node(hole)));
            self.refresh();
            return;
        }
        // Where the new cell goes, before closing what is open (which may
        // remove an empty cell).
        let index = match gap {
            Some(None) => Some(0),
            Some(Some(c)) => self.engine.cell_index(c).map(|i| i + 1),
            None => anchor_cell.and_then(|c| self.engine.cell_index(c)).map(|i| i + 1),
        };
        let before = self.engine.items().len();
        self.finish_source();
        self.finish_structure();
        let removed = before - self.engine.items().len();
        let index = index.map_or(usize::MAX, |i| i - removed.min(i)).min(self.engine.items().len());
        if self.engine.insert_items(index, "?;").is_err() {
            return;
        }
        let cell = self.engine.items()[index];
        let Node::ExprItem(hole) = *self.engine.graph().get(cell) else { return };
        self.structure = Some(StructView { cell, token: None });
        self.set_caret(Pos::Slot(Slot::Node(hole)));
        self.refresh();
    }

    // --------------------------------------------------------- structure

    /// Opens a cell for structural editing, selecting its first slot (or its
    /// last one, coming back).
    fn open_structure(&mut self, cell: CellId, at_start: bool) {
        self.structure = Some(StructView { cell, token: None });
        self.selections.clear();
        self.refresh();
        let mut slots = self.view.stops.iter().filter(|s| s.cell == cell && matches!(s.pos, Pos::Slot(_)));
        let stop = if at_start { slots.next() } else { slots.last() };
        let p = stop.map_or(Pos::Slot(Slot::Node(cell)), |s| s.pos);
        self.set_caret(p);
        self.refresh();
    }

    /// Closes the structural view: what is being typed is committed, and a
    /// cell left empty (a hole) is removed. Returns the cell.
    fn finish_structure(&mut self) -> Option<CellId> {
        self.commit_token();
        let sv = self.structure.take()?;
        if let Some(i) = self.engine.cell_index(sv.cell)
            && let Node::ExprItem(e) = self.engine.graph().get(sv.cell)
            && matches!(self.engine.graph().get(*e), Node::Hole)
        {
            let _ = self.engine.remove_item(i);
        }
        self.map(|q| if is_structural(q) { Pos::Cell(sv.cell) } else { q });
        Some(sv.cell)
    }

    /// After undo/redo: the structure follows its cell, and the cursor stays
    /// in it.
    fn resync_structure(&mut self) {
        let Some(cell) = self.structure.as_ref().map(|s| s.cell) else { return };
        if self.engine.cell_index(cell).is_none() {
            self.structure = None;
            self.refresh();
            return;
        }
        if !self.cursor().is_some_and(is_structural) {
            self.open_structure(cell, true);
        }
    }

    /// Commits what is being typed into its slot. Returns whether there was
    /// something to commit.
    fn commit_token(&mut self) -> bool {
        let Some(t) = self.structure.as_mut().and_then(|s| s.token.take()) else { return false };
        self.map(|q| if matches!(q, Pos::Token(_)) { Pos::Slot(t.slot) } else { q });
        if !t.text.trim().is_empty()
            && let Err(e) = self.fill(t.slot, &t.text, false)
        {
            self.status = format!("`{}`: {e}", t.text.trim());
        }
        true
    }

    /// Replaces a slot with `src` read as what the slot holds (an expression,
    /// a pattern, a type, a name; an item at the top of a cell). With `wrap`,
    /// what the slot held goes into the first hole of `src`. Returns the node
    /// that changed (the slot's node, or the cell when an item replaced it).
    fn fill(&mut self, slot: Slot, src: &str, wrap: bool) -> Result<NodeId, String> {
        let Some(cell) = self.structure.as_ref().map(|s| s.cell) else { return Err("no cell is open".into()) };
        let n = match slot {
            Slot::Name(owner, i) => {
                let name = match src.trim() {
                    "?" => "",
                    name => name,
                };
                let node = structure::with_name(self.engine.graph(), owner, i, name)?;
                self.engine.apply(Edit::Replace { id: owner, node });
                return Ok(owner);
            }
            Slot::Node(n) => n,
        };
        let family = structure::family(self.engine.graph(), slot);
        // The new content, detached: (root, whether it is an item).
        let parsed = self.engine.detached(|g| -> Result<(NodeId, bool), String> {
            match family {
                Family::Item | Family::CellExpr | Family::Expr => {
                    let item = sw_syntax::parse_item(g, src).map_err(|e| e.message)?;
                    match g.get(item).clone() {
                        Node::ExprItem(e) if family != Family::Item => Ok((e, false)),
                        _ if family != Family::Expr => Ok((item, true)),
                        // A definition inside an expression is local.
                        Node::LetItem(b) => {
                            let body = g.add(Node::Hole);
                            Ok((g.add(Node::LetIn(b, body)), false))
                        }
                        _ => Err("this can only be at the top of a cell".into()),
                    }
                }
                Family::Pattern => Ok((sw_syntax::parse_pattern(g, src).map_err(|e| e.message)?, false)),
                Family::Type => Ok((sw_syntax::parse_type(g, src).map_err(|e| e.message)?, false)),
                Family::Name => unreachable!("names are handled above"),
            }
        });
        let (root, is_item) = parsed?;
        let target = if is_item { cell } else { n };
        if wrap {
            // What the slot held (an expression cell: its expression).
            let g = self.engine.graph();
            let old = match g.get(n) {
                Node::ExprItem(e) => Some(*e),
                node if node.is_item() || matches!(node, Node::Hole) => None,
                _ => Some(n),
            };
            if let Some(old) = old
                && let Some(Slot::Node(h)) = structure::first_hole(g, root)
            {
                let edit = Edit::Replace { id: h, node: g.get(old).clone() };
                self.engine.apply(edit);
            }
        }
        let edit = self.engine.graph().replace_with(target, root);
        self.engine.apply(edit);
        Ok(target)
    }

    /// Selects the first hole of a node, or the node itself.
    fn select_in(&mut self, node: NodeId) {
        let slot = structure::first_hole(self.engine.graph(), node).unwrap_or(Slot::Node(node));
        self.set_caret(Pos::Slot(slot));
    }

    fn struct_insert(&mut self, head: Pos, t: &str) {
        let Some(sv) = self.structure.as_mut() else { return };
        if t == "\n" {
            // Enter commits what is being typed.
            if let Some(slot) = sv.token.as_ref().map(|t| t.slot) {
                self.commit_token();
                self.refresh();
                self.select_in(slot_node(slot));
                if let Slot::Name(..) = slot {
                    self.set_caret(Pos::Slot(slot));
                }
            }
            return;
        }
        match head {
            Pos::Slot(slot) => {
                sv.token = Some(Token { slot, text: t.to_string() });
                self.set_caret(Pos::Token(t.len()));
            }
            Pos::Token(o) => {
                let Some(tok) = sv.token.as_mut() else { return };
                let o = o.min(tok.text.len());
                tok.text.insert_str(o, t);
                self.set_caret(Pos::Token(o + t.len()));
            }
            _ => {}
        }
    }

    fn struct_delete(&mut self, head: Pos, backward: bool) {
        let Some(sv) = self.structure.as_mut() else { return };
        let cell = sv.cell;
        if let Pos::Token(o) = head {
            let Some(tok) = sv.token.as_mut() else { return };
            let o = o.min(tok.text.len());
            let other = if backward { prev_boundary(&tok.text, o) } else { next_boundary(&tok.text, o) };
            match other {
                Some(x) => {
                    let (a, b) = (x.min(o), x.max(o));
                    tok.text.replace_range(a..b, "");
                    self.set_caret(Pos::Token(a));
                }
                // Deleting past an empty token gives the slot back.
                None if tok.text.is_empty() => {
                    let slot = tok.slot;
                    sv.token = None;
                    self.set_caret(Pos::Slot(slot));
                }
                None => {}
            }
            return;
        }
        let Pos::Slot(slot) = head else { return };
        let g = self.engine.graph();
        let cell_hole = matches!(g.get(cell), Node::ExprItem(e) if slot == Slot::Node(*e) && structure::is_hole(g, slot));
        if slot == Slot::Node(cell) || cell_hole {
            // The whole cell, or the hole that is all of it: remove the cell.
            let Some(i) = self.engine.cell_index(cell) else { return };
            self.structure = None;
            let prev = i.checked_sub(1).map(|j| self.engine.items()[j]);
            let _ = self.engine.remove_item(i);
            self.refresh();
            match self.after_cell(prev) {
                Some(p) => self.set_caret(p),
                None => self.selections.clear(),
            }
            return;
        }
        if !structure::is_hole(g, slot) {
            // Emptied: a hole (or a name to give) in its place.
            let edit = match slot {
                Slot::Name(owner, i) => structure::with_name(g, owner, i, "").ok().map(|node| Edit::Replace { id: owner, node }),
                Slot::Node(n) => Some(Edit::Replace { id: n, node: Node::Hole }),
            };
            if let Some(e) = edit {
                self.engine.apply(e);
            }
            return;
        }
        // A hole: removed from its list, or else the enclosing node is selected.
        let parent = match slot {
            Slot::Name(owner, _) => Some(owner),
            Slot::Node(n) => g.parent(n),
        };
        let Some(parent) = parent else { return };
        if let Some(node) = structure::without_child(g, parent, slot) {
            self.engine.apply(Edit::Replace { id: parent, node });
        }
        self.set_caret(Pos::Slot(Slot::Node(parent)));
    }

    /// Accepts the selected suggestion.
    fn expand(&mut self) -> bool {
        let suggestions = self.suggestions();
        let Some(e) = suggestions.get(self.suggestion.min(suggestions.len().saturating_sub(1))).cloned() else {
            return false;
        };
        self.suggestion = 0;
        if e.prose { self.expand_prose(&e) } else { self.expand_code(&e) }
    }

    fn expand_code(&mut self, e: &Expansion) -> bool {
        let Some(t) = self.structure.as_mut().and_then(|s| s.token.take()) else { return false };
        match self.fill(t.slot, &e.template, true) {
            Ok(target) => {
                self.refresh();
                self.select_in(target);
            }
            Err(msg) => {
                self.status = format!("expansion `{}`: {msg}", e.name);
                if let Some(sv) = self.structure.as_mut() {
                    sv.token = Some(t);
                }
            }
        }
        self.refresh();
        self.normalize();
        true
    }

    /// Replaces `\word` before the caret with the expansion: in a prose cell
    /// the cell is split around it, in prose inside code the text becomes a
    /// `cat` of the text before, the expansion and the text after.
    fn expand_prose(&mut self, e: &Expansion) -> bool {
        let Some(Pos::Prose { node, offset }) = self.cursor() else { return false };
        let Some((word, true)) = self.typed_word() else { return false };
        let Some(text) = self.prose_text(node) else { return false };
        let Some(cell) = self.engine.graph().cell_of(self.engine.doc(), node) else { return false };
        let start = offset - word.len() - 1;
        let (before, after) = (text[..start].to_string(), text[offset..].to_string());
        let item = match self.engine.detached(|g| sw_syntax::parse_item(g, &e.template)) {
            Ok(item) => item,
            Err(err) => {
                self.status = format!("expansion `{}`: {}", e.name, err.message);
                return true;
            }
        };
        let pure = self.engine.prose_cell(cell).is_some_and(|(n, _)| n == node);
        let target = if pure {
            let Some(index) = self.engine.cell_index(cell) else { return false };
            self.engine.apply(Edit::Replace { id: node, node: Node::Prose(before) });
            let mut cells = vec![item];
            if !after.is_empty() {
                cells.push(self.engine.detached(|g| {
                    let p = g.add(Node::Prose(after));
                    g.add(Node::ExprItem(p))
                }));
            }
            self.engine.insert_cells(index + 1, &cells);
            item
        } else {
            let Node::ExprItem(expr) = *self.engine.graph().get(item) else {
                self.status = format!("expansion `{}` is not an expression: it cannot go inside code", e.name);
                return true;
            };
            let root = self.engine.detached(|g| {
                let mut parts = vec![];
                if !before.is_empty() {
                    parts.push(g.add(Node::Prose(before)));
                }
                parts.push(expr);
                if !after.is_empty() {
                    parts.push(g.add(Node::Prose(after)));
                }
                if parts.len() == 1 {
                    return expr;
                }
                let f = g.add(Node::Var("cat".into()));
                let list = g.add(Node::List(parts));
                g.add(Node::Call(f, vec![list]))
            });
            let edit = self.engine.graph().replace_with(node, root);
            self.engine.apply(edit);
            node
        };
        self.refresh();
        let g = self.engine.graph();
        if let Some(p) = structure::first_empty_prose(g, target) {
            self.set_caret(Pos::Prose { node: p, offset: 0 });
        } else if let Some(hole) = structure::first_hole(g, target) {
            let cell = g.cell_of(self.engine.doc(), slot_node(hole)).unwrap_or(target);
            self.structure = Some(StructView { cell, token: None });
            self.set_caret(Pos::Slot(hole));
        } else if let Some(p) = self.after_cell(Some(cell_or(g, self.engine.doc(), target))) {
            self.set_caret(p);
        }
        self.refresh();
        self.normalize();
        true
    }

    /// Selects the node enclosing the selected slot.
    fn select_parent(&mut self) -> bool {
        let Some(cell) = self.structure.as_ref().map(|s| s.cell) else { return false };
        if matches!(self.cursor(), Some(Pos::Token(_))) {
            self.commit_token();
            self.refresh();
        }
        let Some(Pos::Slot(slot)) = self.cursor() else { return false };
        let parent = match slot {
            Slot::Name(owner, _) => owner,
            Slot::Node(n) if n == cell => return false,
            Slot::Node(n) => match self.engine.graph().parent(n) {
                Some(p) => p,
                None => return false,
            },
        };
        self.set_caret(Pos::Slot(Slot::Node(parent)));
        self.refresh();
        true
    }

    /// Replaces the call enclosing the cursor with its argument that holds
    /// the cursor (`italic(/*x*/)` becomes `/*x*/`).
    fn unwrap(&mut self) -> bool {
        if matches!(self.cursor(), Some(Pos::Token(_))) {
            self.commit_token();
            self.refresh();
        }
        let start = match self.cursor() {
            Some(Pos::Prose { node, .. }) => node,
            Some(Pos::Slot(slot)) => slot_node(slot),
            _ => return false,
        };
        let Some((call, arg)) = structure::enclosing_call(self.engine.graph(), start) else { return false };
        let edit = self.engine.graph().replace_with(call, arg);
        self.engine.apply(edit);
        // The argument's content now lives in the call's node.
        self.map(|q| match q {
            Pos::Prose { node, offset } if node == arg => Pos::Prose { node: call, offset },
            Pos::Slot(Slot::Node(n)) if n == arg => Pos::Slot(Slot::Node(call)),
            Pos::Slot(Slot::Name(n, i)) if n == arg => Pos::Slot(Slot::Name(call, i)),
            q => q,
        });
        self.refresh();
        self.normalize();
        true
    }

    /// Inserts a hole after the selected element (argument, list element,
    /// parameter, arm), or a new cell after the selected cell.
    fn add_sibling(&mut self) -> bool {
        let Some(cell) = self.structure.as_ref().map(|s| s.cell) else { return false };
        if matches!(self.cursor(), Some(Pos::Token(_))) {
            self.commit_token();
            self.refresh();
        }
        let Some(Pos::Slot(slot)) = self.cursor() else { return false };
        let g = self.engine.graph();
        let parent = match slot {
            Slot::Name(owner, _) => Some(owner),
            Slot::Node(n) => g.parent(n),
        };
        let top = slot == Slot::Node(cell) || parent == Some(cell);
        if !top {
            let Some(parent) = parent else { return false };
            let (h1, h2) = self.engine.detached(|g| (g.add(Node::Hole), g.add(Node::Hole)));
            let Some((node, new)) = structure::with_sibling(self.engine.graph(), parent, slot, h1, h2) else { return false };
            self.engine.apply(Edit::Replace { id: parent, node });
            self.set_caret(Pos::Slot(new));
            self.refresh();
            return true;
        }
        // At the top of the cell: a new cell after it.
        self.finish_structure();
        let Some(index) = self.engine.cell_index(cell) else { return false };
        let (new, hole) = self.engine.detached(|g| {
            let h = g.add(Node::Hole);
            (g.add(Node::ExprItem(h)), h)
        });
        self.engine.insert_cells(index + 1, &[new]);
        self.structure = Some(StructView { cell: new, token: None });
        self.set_caret(Pos::Slot(Slot::Node(hole)));
        self.refresh();
        true
    }

    // -------------------------------------------------------------- host

    /// Enters another document (a file that does not exist yet is a new,
    /// empty document); this one is kept as it is until `return()`.
    fn visit(&mut self, path: &Path) {
        let engine = if sw_core::files::exists(path) {
            Engine::open(path)
        } else {
            Ok(Engine::load_in("", path.parent().map(Path::to_path_buf)).expect("an empty document parses"))
        };
        let engine = match engine {
            Ok(e) => e,
            Err(e) => {
                self.status = format!("cannot visit {}: {e}", path.display());
                return;
            }
        };
        // The edits of the action that visits stay with this document.
        self.engine.end_group();
        let mut child = Editor::new(engine, Some(path.to_path_buf()));
        // Output of commands still running keeps arriving.
        std::mem::swap(&mut child.messages, &mut self.messages);
        let parent = std::mem::replace(self, child);
        self.parent = Some(Box::new(parent));
        self.status = format!("visiting {}", path.display());
    }

    /// Leaves this document for the one it was visited from, or quits from
    /// the first one. Unsaved changes of the document left are dropped.
    fn go_back(&mut self) {
        let Some(parent) = self.parent.take() else {
            self.quit = true;
            return;
        };
        self.engine.end_group();
        let mut parent = *parent;
        std::mem::swap(&mut parent.messages, &mut self.messages);
        let left = self.name.clone();
        *self = parent;
        if let Some(p) = left {
            self.status = format!("back from {}", p.display());
        }
        // The document left may have been saved: what uses it follows.
        if self.engine.files_changed() {
            self.refresh();
        }
    }

    /// Gives the document another name: it is saved there from now on (in
    /// memory, for a `mem:` name), and its relative names are found next to it.
    fn rename(&mut self, name: &Path) {
        self.name = Some(name.to_path_buf());
        self.engine.set_base_dir(sw_core::files::dir_of(name));
        self.refresh();
        self.status = format!("renamed to {}", name.display());
    }

    /// How many documents were visited to reach this one.
    pub fn depth(&self) -> usize {
        self.parent.as_ref().map_or(0, |p| 1 + p.depth())
    }

    fn save(&mut self) {
        let Some(path) = &self.name else {
            self.status = "no file to save to".into();
            return;
        };
        self.status = match sw_core::files::write(path, self.engine.source().as_bytes()) {
            Ok(()) => format!("saved {}", path.display()),
            Err(e) => format!("cannot save {}: {e}", path.display()),
        };
    }

    /// Writes a whole file (`write_file`). The path is relative to the
    /// document's directory unless the module computing it made it absolute.
    fn write_file(&mut self, path: &str, text: &str) {
        let path = sw_core::files::resolve(self.engine.base_dir(), path);
        self.status = match sw_core::files::write(&path, text.as_bytes()) {
            Ok(()) => format!("wrote {}", path.display()),
            Err(e) => format!("cannot write {}: {e}", path.display()),
        };
    }

    /// Runs a command in the background, writing its output to `path` as
    /// it comes (an anonymous file, `mem:…`, stays in memory): what reads
    /// the file follows it.
    fn command_to(&mut self, cmd: &str, path: &str) {
        use std::io::Read;
        let path = PathBuf::from(path);
        if let Err(e) = sw_core::files::write(&path, b"") {
            self.status = format!("cannot write {}: {e}", path.display());
            return;
        }
        let child = std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("exec 2>&1; {cmd}"))
            .stdout(std::process::Stdio::piped())
            .stdin(std::process::Stdio::null())
            .spawn();
        let mut child = match child {
            Ok(c) => c,
            Err(e) => {
                self.status = format!("$ {cmd}: failed: {e}");
                return;
            }
        };
        self.status = format!("$ {cmd} > {}", path.display());
        let tx = self.messages.0.clone();
        let cmd = cmd.to_string();
        std::thread::spawn(move || {
            let mut out = child.stdout.take().expect("piped");
            let mut buf = [0u8; 4096];
            while let Ok(n) = out.read(&mut buf) {
                if n == 0 || sw_core::files::append(&path, &buf[..n]).is_err() {
                    break;
                }
            }
            let status = child.wait().map(|s| s.to_string()).unwrap_or_default();
            let _ = tx.send(format!("$ {cmd}: done ({status})"));
        });
    }

    fn command(&mut self, cmd: &str) {
        let tx = self.messages.0.clone();
        let cmd = cmd.to_string();
        self.status = format!("$ {cmd}");
        std::thread::spawn(move || {
            let msg = match std::process::Command::new("sh").arg("-c").arg(&cmd).output() {
                Ok(out) => {
                    let text = String::from_utf8_lossy(if out.stdout.is_empty() { &out.stderr } else { &out.stdout }).into_owned();
                    let last = text.lines().last().unwrap_or("").to_string();
                    if out.status.success() { format!("$ {cmd}: {last}") } else { format!("$ {cmd}: {last} ({})", out.status) }
                }
                Err(e) => format!("$ {cmd}: failed: {e}"),
            };
            let _ = tx.send(msg);
        });
    }
}

/// The cell holding a node (or the node itself, when it is a cell).
fn cell_or(g: &sw_graph::Graph, doc: NodeId, node: NodeId) -> NodeId {
    g.cell_of(doc, node).unwrap_or(node)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MotionKind {
    Move,
    Extend,
    Add,
}
