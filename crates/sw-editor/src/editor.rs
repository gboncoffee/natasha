//! Editor state and the execution of editing actions.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

use sw_core::ir::CellId;
use sw_core::{Action, Engine};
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
    fn vertical(&self, block: usize, display: usize, delta: i32) -> Option<(usize, usize)>;
    /// Display range of the visual line containing the position.
    fn row_bounds(&self, block: usize, display: usize) -> Option<(usize, usize)>;
}

/// Layout without geometry: blocks are lines.
pub struct NoLayout;

impl Layout for NoLayout {
    fn vertical(&self, block: usize, display: usize, delta: i32) -> Option<(usize, usize)> {
        let b = block as i64 + delta as i64;
        (b >= 0).then_some((b as usize, display))
    }

    fn row_bounds(&self, _: usize, _: usize) -> Option<(usize, usize)> {
        None
    }
}

pub struct Editor {
    pub engine: Engine,
    pub cursor: Option<Pos>,
    pub source: Option<SourceView>,
    pub path: Option<PathBuf>,
    pub status: String,
    pub quit: bool,
    view: View,
    messages: (Sender<String>, Receiver<String>),
}

fn prev_boundary(s: &str, i: usize) -> Option<usize> {
    s[..i].char_indices().next_back().map(|(j, _)| j)
}

fn next_boundary(s: &str, i: usize) -> Option<usize> {
    s[i..].chars().next().map(|c| i + c.len_utf8())
}

impl Editor {
    pub fn new(engine: Engine, path: Option<PathBuf>) -> Editor {
        let mut e =
            Editor { engine, cursor: None, source: None, path, status: String::new(), quit: false, view: View::default(), messages: channel() };
        e.refresh();
        e.cursor = e.view.stops.first().map(|s| s.pos);
        e
    }

    pub fn open(path: impl Into<PathBuf>) -> Result<Editor, String> {
        let path = path.into();
        let src = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let engine = Engine::load(&src).map_err(|e| format!("{}:{e}", path.display()))?;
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

    fn stop_index(&self) -> Option<usize> {
        self.cursor.and_then(|p| self.view.locate(p))
    }

    /// Where the cursor is drawn: block and character index.
    pub fn cursor_location(&self) -> Option<(usize, usize)> {
        self.stop_index().map(|i| (self.view.stops[i].block, self.view.stops[i].display))
    }

    /// The cell the cursor is on.
    fn cursor_cell(&self) -> Option<CellId> {
        match self.cursor? {
            Pos::Source(_) => self.source.as_ref().map(|s| s.cell),
            Pos::Cell(c) => Some(c),
            Pos::Prose { node, .. } => self.engine.graph().cell_of(self.engine.doc(), node),
        }
    }

    /// Runs the action bound to a key. Returns whether a binding exists.
    pub fn key(&mut self, name: &str, layout: &dyn Layout) -> bool {
        match self.engine.document().key(name).cloned() {
            Some(a) => {
                self.run(&a, layout);
                true
            }
            None => false,
        }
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

    /// Places the cursor at the stop nearest to a clicked position.
    pub fn click_at(&mut self, block: usize, display: usize) {
        if let Some(i) = self.view.nearest(block, display) {
            self.cursor = Some(self.view.stops[i].pos);
        }
    }

    /// Collects output of finished commands into the status line.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(m) = self.messages.1.try_recv() {
            self.status = m;
            changed = true;
        }
        changed
    }

    pub fn run(&mut self, action: &Action, layout: &dyn Layout) {
        match action {
            Action::Seq(xs) => xs.iter().for_each(|a| self.run(a, layout)),
            Action::Command(cmd) => self.command(cmd),
            Action::Insert(t) => self.insert(t),
            Action::DeleteBackward => self.delete(true),
            Action::DeleteForward => self.delete(false),
            Action::CursorLeft => self.step(-1),
            Action::CursorRight => self.step(1),
            Action::CursorUp => self.vertical(-1, layout),
            Action::CursorDown => self.vertical(1, layout),
            Action::CursorLineStart => self.line_edge(false, layout),
            Action::CursorLineEnd => self.line_edge(true, layout),
            Action::CursorDocStart => self.cursor = self.view.stops.first().map(|s| s.pos),
            Action::CursorDocEnd => self.cursor = self.view.stops.last().map(|s| s.pos),
            Action::Undo | Action::Redo => {
                let done = if *action == Action::Undo { self.engine.undo() } else { self.engine.redo() };
                if !done {
                    self.status = format!("nothing to {}", if *action == Action::Undo { "undo" } else { "redo" });
                }
                self.resync_source();
                self.refresh();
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

    fn step(&mut self, delta: isize) {
        let n = self.view.stops.len();
        if n == 0 {
            return;
        }
        let i = match self.stop_index() {
            Some(i) => (i as isize + delta).clamp(0, n as isize - 1) as usize,
            None => 0,
        };
        self.cursor = Some(self.view.stops[i].pos);
    }

    fn vertical(&mut self, delta: i32, layout: &dyn Layout) {
        let Some((block, display)) = self.cursor_location() else { return self.step(0) };
        if let Some((b, d)) = layout.vertical(block, display, delta)
            && let Some(i) = self.view.nearest(b, d)
        {
            self.cursor = Some(self.view.stops[i].pos);
        }
    }

    fn line_edge(&mut self, end: bool, layout: &dyn Layout) {
        let Some((block, display)) = self.cursor_location() else { return };
        let (lo, hi) = layout.row_bounds(block, display).unwrap_or((0, usize::MAX));
        let in_row = self.view.stops.iter().filter(|s| s.block == block && s.display >= lo && s.display <= hi);
        let target = if end { in_row.max_by_key(|s| s.display) } else { in_row.min_by_key(|s| s.display) };
        if let Some(s) = target {
            self.cursor = Some(s.pos);
        }
    }

    // ----------------------------------------------------------- editing

    fn prose_text(&self, node: NodeId) -> Option<String> {
        match self.engine.graph().try_get(node)? {
            Node::Prose(t) => Some(t.clone()),
            _ => None,
        }
    }

    fn set_prose(&mut self, node: NodeId, text: String) {
        self.engine.apply(Edit::Replace { id: node, node: Node::Prose(text) });
        self.refresh();
    }

    fn insert(&mut self, t: &str) {
        match self.cursor {
            Some(Pos::Source(off)) if self.source.is_some() => {
                let src = self.source.as_mut().unwrap();
                let off = off.min(src.buffer.len());
                src.buffer.insert_str(off, t);
                self.cursor = Some(Pos::Source(off + t.len()));
                self.reparse();
            }
            Some(Pos::Prose { node, offset }) => {
                let Some(mut text) = self.prose_text(node) else { return };
                let offset = offset.min(text.len());
                text.insert_str(offset, t);
                self.set_prose(node, text);
                self.cursor = Some(Pos::Prose { node, offset: offset + t.len() });
            }
            _ => {
                // No text under the cursor: start a new prose cell after it.
                let index = self.cursor_cell().and_then(|c| self.engine.cell_index(c)).map_or(usize::MAX, |i| i + 1);
                let index = index.min(self.engine.items().len());
                let src = format!("/*{}*/", sw_syntax::escape_prose(t));
                if self.engine.insert_items(index, &src).is_ok() {
                    let item = self.engine.items()[index];
                    if let Node::ExprItem(node) = self.engine.graph().get(item) {
                        self.cursor = Some(Pos::Prose { node: *node, offset: t.len() });
                    }
                    self.refresh();
                }
            }
        }
    }

    fn delete(&mut self, backward: bool) {
        match self.cursor {
            Some(Pos::Source(off)) if self.source.is_some() => {
                let src = self.source.as_mut().unwrap();
                let off = off.min(src.buffer.len());
                let range = if backward {
                    prev_boundary(&src.buffer, off).map(|p| p..off)
                } else {
                    next_boundary(&src.buffer, off).map(|n| off..n)
                };
                if let Some(r) = range {
                    let start = r.start;
                    src.buffer.replace_range(r, "");
                    self.cursor = Some(Pos::Source(start));
                    self.reparse();
                }
            }
            Some(Pos::Prose { node, offset }) => {
                let Some(mut text) = self.prose_text(node) else { return };
                let offset = offset.min(text.len());
                let range = if backward {
                    prev_boundary(&text, offset).map(|p| p..offset)
                } else {
                    next_boundary(&text, offset).map(|n| offset..n)
                };
                if let Some(r) = range {
                    let start = r.start;
                    text.replace_range(r, "");
                    self.set_prose(node, text);
                    self.cursor = Some(Pos::Prose { node, offset: start });
                }
            }
            _ => self.status = "this is code: open its source to edit it".into(),
        }
    }

    // ------------------------------------------------------------ source

    fn open_source(&mut self) {
        let Some(cell) = self.cursor_cell() else { return };
        let buffer = sw_syntax::print_item(self.engine.graph(), cell);
        // Keep the cursor at the same text when it was inside a prose literal.
        let offset = match self.cursor {
            Some(Pos::Prose { node, offset }) => self.prose_text(node).and_then(|text| {
                let literal = format!("/*{}*/", sw_syntax::escape_prose(&text));
                let at = buffer.find(&literal)?;
                Some(at + 2 + sw_syntax::escape_prose(&text[..offset.min(text.len())]).len())
            }),
            _ => None,
        };
        self.source = Some(SourceView { cell, buffer, error: None });
        self.cursor = Some(Pos::Source(offset.unwrap_or(0)));
        self.refresh();
    }

    fn close_source(&mut self) {
        let Some(src) = self.source.take() else { return };
        if src.buffer.trim().is_empty() {
            if let Some(i) = self.engine.cell_index(src.cell) {
                let _ = self.engine.remove_item(i);
            }
            self.cursor = None;
        } else {
            if src.error.is_some() {
                self.status = "the source did not parse; the last valid version was kept".into();
            }
            self.cursor = Some(Pos::Cell(src.cell));
        }
        self.refresh();
        if self.cursor.is_none() || self.stop_index().is_none() {
            self.cursor = self.view.stops.first().map(|s| s.pos);
        }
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
        if let Some(Pos::Source(o)) = self.cursor {
            self.cursor = Some(Pos::Source(o.min(len)));
        }
    }

    fn new_code_cell(&mut self) {
        self.close_source();
        let index = self.cursor_cell().and_then(|c| self.engine.cell_index(c)).map_or(usize::MAX, |i| i + 1);
        let index = index.min(self.engine.items().len());
        if self.engine.insert_items(index, "();").is_err() {
            return;
        }
        let cell = self.engine.items()[index];
        self.source = Some(SourceView { cell, buffer: String::new(), error: None });
        self.cursor = Some(Pos::Source(0));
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
