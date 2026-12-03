//! Editor state and the execution of editing actions.
//!
//! The editor is the *kernel* of editing: it keeps the selections (several
//! cursors, each possibly selecting text), keeps them valid across edits, and
//! interprets the actions of the language. What input does is decided by the
//! document: key bindings (`key`) and event handlers (`on_event`), which
//! receive key presses and clicks as `Event` values.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};

use sw_core::ir::{CellId, CtorRef};
use sw_core::value::{Data, Handler, Motion};
use sw_core::{Action, Engine, Value};
use sw_graph::{Edit, Node, NodeId};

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
    pub path: Option<PathBuf>,
    pub status: String,
    pub quit: bool,
    /// State of each event handler of the document, kept in memory.
    handler_states: Vec<(Rc<Handler>, Value)>,
    /// The source buffer changed during the current action.
    source_dirty: bool,
    view: View,
    messages: (Sender<String>, Receiver<String>),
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
    pub fn new(engine: Engine, path: Option<PathBuf>) -> Editor {
        let mut e = Editor {
            engine,
            selections: vec![],
            primary: 0,
            source: None,
            path,
            status: String::new(),
            quit: false,
            handler_states: vec![],
            source_dirty: false,
            view: View::default(),
            messages: channel(),
        };
        // No cursor until the document places one (a click, a key).
        e.refresh();
        e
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
        self.view = build(&self.engine, self.source.as_ref());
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
        out
    }

    /// Order of a position in the document (index of its stop).
    fn order(&self, p: Pos) -> Option<usize> {
        self.view.locate(p)
    }

    /// The cell a position belongs to.
    fn cell_of(&self, p: Pos) -> Option<CellId> {
        match p {
            Pos::Source(_) => self.source.as_ref().map(|s| s.cell),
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
        let pos = match self.view.cell_at(block, display) {
            Some(cell) => Pos::Cell(cell),
            None => match self.view.nearest(block, display) {
                Some(i) => self.view.stops[i].pos,
                None => return false,
            },
        };
        let event = data("Click", vec![Value::text(button), Value::Int(count as i64), Value::Pos(pos)]);
        self.dispatch(event, layout)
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
            let result = self.engine.call(&h.handle, vec![state, event.clone()]);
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
    /// cell whose source is open is left alone until it closes), moving
    /// cursors along.
    fn merge_prose(&mut self) {
        let keep = self.source.as_ref().map(|s| s.cell);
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

    fn exec(&mut self, action: &Action, layout: &dyn Layout) {
        match action {
            Action::Seq(xs) => xs.iter().for_each(|a| self.exec(a, layout)),
            Action::Pass => {}
            Action::Command(cmd) => self.command(cmd),
            Action::WriteFile(path, text) => self.write_file(path, text),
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
                let done = if *action == Action::Undo { self.engine.undo() } else { self.engine.redo() };
                if !done {
                    self.status = format!("nothing to {}", if *action == Action::Undo { "undo" } else { "redo" });
                }
                self.resync_source();
                self.refresh();
                self.collapse();
                self.normalize();
            }
            Action::Save => self.save(),
            Action::Quit => self.quit = true,
            Action::ToggleSource => {
                if self.source.is_some() {
                    self.close_source();
                } else {
                    self.open_source();
                }
            }
            Action::NewCodeCell => self.new_code_cell(),
        }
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
            Motion::To(p) => self.order(p).map(|_| p),
        }
    }

    fn motion(&mut self, m: Motion, kind: MotionKind, layout: &dyn Layout) {
        let before = self.cursor();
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
                    if self.source.is_none() || matches!(p, Pos::Source(_)) {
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
                    (Pos::Prose { offset: x, .. }, Pos::Prose { offset: y, .. }) | (Pos::Source(x), Pos::Source(y)) if y < x => {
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
            return;
        };
        match sel.head {
            Pos::Source(_) if self.source.is_some() => {}
            Pos::Cell(c) if sel.is_empty() => {
                if self.source.as_ref().is_some_and(|s| s.cell != c) {
                    self.finish_source();
                }
                if self.engine.cell_index(c).is_some() {
                    self.open_cell(c, forward);
                }
            }
            _ => {
                if self.source.is_some() {
                    self.finish_source();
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
            Pos::Cell(_) => {}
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
                Pos::Cell(_) | Pos::Gap(_) => None,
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
        let anchor_cell = match self.source.as_ref() {
            Some(s) => Some(s.cell),
            None => self.cursor().and_then(|p| self.cell_of(p)),
        };
        let gap = match self.cursor() {
            Some(Pos::Gap(after)) => Some(after),
            _ => None,
        };
        self.finish_source();
        let index = match gap {
            Some(None) => 0,
            Some(Some(c)) => self.engine.cell_index(c).map_or(usize::MAX, |i| i + 1),
            None => anchor_cell.and_then(|c| self.engine.cell_index(c)).map_or(usize::MAX, |i| i + 1),
        };
        let index = index.min(self.engine.items().len());
        if self.engine.insert_items(index, "();").is_err() {
            return;
        }
        let cell = self.engine.items()[index];
        self.source = Some(SourceView { cell, buffer: String::new(), error: None });
        self.set_caret(Pos::Source(0));
        self.refresh();
    }

    // -------------------------------------------------------------- host

    fn save(&mut self) {
        let Some(path) = &self.path else {
            self.status = "no file to save to".into();
            return;
        };
        self.status = match std::fs::write(path, self.engine.source()) {
            Ok(()) => format!("saved {}", path.display()),
            Err(e) => format!("cannot save {}: {e}", path.display()),
        };
    }

    /// Writes a whole file (`write_file`). The path is relative to the
    /// document's directory unless the module computing it made it absolute.
    fn write_file(&mut self, path: &str, text: &str) {
        let path = sw_core::files::resolve(self.engine.base_dir(), path);
        self.status = match std::fs::write(&path, text.as_bytes()) {
            Ok(()) => format!("wrote {}", path.display()),
            Err(e) => format!("cannot write {}: {e}", path.display()),
        };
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum MotionKind {
    Move,
    Extend,
    Add,
}
