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

use crate::structure::{self, Edge, Family, StructView, Token, is_structural, slot_node};
use crate::view::{Pos, View, build};

mod markup;

/// A line of text asked for in the status bar (`prompt`).
#[derive(Clone, Debug)]
pub struct Prompt {
    pub question: Rc<str>,
    pub text: String,
    /// The cursor in `text` (a byte offset).
    pub cursor: usize,
    callback: Rc<sw_core::value::Callback>,
}

/// The source of a cell opened for editing as text.
#[derive(Clone, Debug, PartialEq)]
pub struct SourceView {
    pub cell: CellId,
    pub buffer: String,
    /// Why the buffer does not parse (the cell keeps its last valid version).
    pub error: Option<String>,
    /// The buffer is formatted text written with its markup (`*bold*`,
    /// `# Title`), not code.
    pub markup: bool,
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
    /// The document's name: the file it is saved to.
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
    /// Marks of text whose markers are shown (the cursors are on them).
    reveal: Vec<(NodeId, usize)>,
    /// The line asked for in the status bar, while it is.
    pub prompt: Option<Prompt>,
    /// Where the cursors were before each jump inside this document (`goto`):
    /// `return()` goes back to them first.
    jumps: Vec<(Vec<Selection>, usize)>,
    /// The document's text when it was opened or last saved: saving it
    /// changed updates its `#modification` time.
    saved: String,
}

/// What word motions cross between two places at the same spot.
const ZERO_WIDTH: char = '\u{200B}';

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
            reveal: vec![],
            prompt: None,
            jumps: vec![],
            saved: String::new(),
        };
        e.saved = e.engine.body();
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
        Ok(Editor::new(Editor::engine_for(path)?, Some(path.to_path_buf())))
    }

    /// The engine of the document in a file; a file that does not exist yet
    /// is a new, empty document, created now.
    fn engine_for(path: &Path) -> Result<Engine, String> {
        if sw_core::files::exists(path) {
            return Engine::open(path);
        }
        let mut engine = Engine::load_in("", sw_core::files::dir_of(path)).map_err(|e| e.to_string())?;
        engine.set_meta("creation", &sw_core::docs::now());
        Ok(engine)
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
        self.reveal = self.revealed();
        self.rebuild_view();
    }

    fn rebuild_view(&mut self) {
        let selected = match self.cursor() {
            Some(Pos::Slot(s)) => Some(s),
            _ => None,
        };
        self.view = build(&self.engine, self.source.as_ref(), self.structure.as_ref(), selected, self.engine.closed(), &self.reveal);
    }

    /// Shows the markers of the markup the cursors are on, when that changed.
    fn sync_reveal(&mut self) {
        let r = self.revealed();
        if r != self.reveal {
            self.reveal = r;
            self.rebuild_view();
        }
    }

    /// Marks of text whose markers show: those the cursors are on.
    fn revealed(&self) -> Vec<(NodeId, usize)> {
        let positions: Vec<Pos> = self.selections.iter().flat_map(|s| [s.head, s.anchor]).collect();
        crate::view::revealed_marks(&self.engine, &positions)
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

    /// Where a position is drawn: block and character index (right after a
    /// slot, when the cursor is there).
    pub fn location(&self, p: Pos) -> Option<(usize, usize)> {
        if let Pos::Slot(s) = p
            && self.structure.as_ref().and_then(|sv| sv.edge) == Some((s, Edge::After))
            && let Some(r) = self.view.slot_range(s)
        {
            return Some((r.block, r.end));
        }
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
        // A selected slot of the structural view shows as selected text
        // (not when the cursor is right before or after it: a caret).
        let edge = self.structure.as_ref().and_then(|s| s.edge).map(|(s, _)| s);
        for s in &self.selections {
            if let Pos::Slot(slot) = s.head
                && edge != Some(slot)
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
    /// take precedence; an exact match comes first. In code, every name in
    /// scope is an expansion too, after the document's own: a function
    /// expands to a call with a hole for each argument (`factorial(?)`).
    pub fn suggestions(&self) -> Vec<Rc<Expansion>> {
        let Some((word, prose)) = self.typed_word() else { return vec![] };
        // In text, `\word` offers the markup that applies there first.
        let mut out: Vec<Rc<Expansion>> = if prose { self.markup_suggestions() } else { vec![] };
        let mut seen: Vec<Rc<str>> = out.iter().map(|e| e.name.clone()).collect();
        let markup = out.len();
        for e in self.engine.document().expansions.iter().rev() {
            if !e.markup && e.prose == prose && e.name.starts_with(&*word) && !seen.contains(&e.name) {
                seen.push(e.name.clone());
                out.push(e.clone());
            }
        }
        out[markup..].reverse();
        let expression = self.structure.as_ref().and_then(|s| s.token.as_ref()).is_some_and(|t| {
            matches!(structure::family(self.engine.graph(), t.origin), Family::Expr | Family::CellExpr | Family::Item)
        });
        if !prose && expression {
            let names = self.local_names().into_iter().chain(self.engine.scope());
            for (name, arity) in names {
                if !name.starts_with(&*word) || seen.iter().any(|s| **s == *name) {
                    continue;
                }
                let template = match arity {
                    Some(n) => format!("{name}({})", vec!["?"; n].join(", ")),
                    None => name.clone(),
                };
                let name: Rc<str> = name.into();
                seen.push(name.clone());
                out.push(Rc::new(Expansion { name, template: template.into(), prose: false, markup: false }));
            }
        }
        out.sort_by_key(|e| *e.name != *word);
        out
    }

    /// Names bound around the slot being typed into (parameters, local
    /// definitions, variables of patterns), innermost first, each with how
    /// many arguments it takes when it is written as a function.
    fn local_names(&self) -> Vec<(String, Option<usize>)> {
        let Some(t) = self.structure.as_ref().and_then(|s| s.token.as_ref()) else { return vec![] };
        let g = self.engine.graph();
        let arity = |n: NodeId| match g.try_get(n) {
            Some(Node::Fn(params, _)) => Some(params.len()),
            _ => None,
        };
        fn pattern_vars(g: &sw_graph::Graph, n: NodeId, out: &mut Vec<(String, Option<usize>)>) {
            match g.try_get(n) {
                Some(Node::PVar(v)) if !v.is_empty() && v != "_" => out.push((v.clone(), None)),
                Some(node) => node.children().into_iter().for_each(|c| pattern_vars(g, c, out)),
                None => {}
            }
        }
        let mut out = vec![];
        let mut child = slot_node(t.origin);
        while let Some(parent) = g.parent(child) {
            match g.get(parent) {
                Node::Fn(params, body) if *body == child => {
                    out.extend(params.iter().filter(|p| !p.name.is_empty()).map(|p| (p.name.clone(), None)));
                }
                Node::LetIn(b, body) if !b.name.is_empty() && (*body == child || b.rec) => {
                    out.push((b.name.clone(), arity(b.value)));
                }
                Node::Match(_, arms) => {
                    if let Some(arm) = arms.iter().find(|a| a.body == child) {
                        pattern_vars(g, arm.pat, &mut out);
                    }
                }
                n if n.is_item() => break,
                _ => {}
            }
            child = parent;
        }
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
            Pos::Token(o) => {
                let t = self.structure.as_ref()?.token.as_ref()?;
                let word = last_word(t.text.get(..o)?);
                (!word.is_empty() && matches!(t.slot, Slot::Node(_))).then(|| (word.to_string(), false))
            }
            Pos::Prose { node, offset } => {
                let text = self.prose_text(node)?;
                let before = text.get(..offset)?;
                let bs = before.rfind('\\')?;
                let word = &before[bs + 1..];
                word.chars().all(|c| c.is_alphanumeric() || c == '_').then(|| (word.to_string(), true))
            }
            Pos::Text { node, at } => {
                let t = self.engine.text_cell(node)?;
                let before = t.text.get(..at.offset)?;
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
            Pos::Prose { node, .. } => self.engine.unit_of(node),
            Pos::Text { node, .. } | Pos::Before { node, .. } => Some(node),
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
            // Within a text: its text, code as it is written.
            if let (Pos::Text { node, at: x }, Pos::Text { node: n2, at: y }) = (lo, hi)
                && node == n2
            {
                let text = self.text_range(node, x.offset.min(y.offset), x.offset.max(y.offset));
                if !text.is_empty() {
                    parts.push(text);
                }
                continue;
            }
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
        self.sync_reveal();
        self.engine.end_group();
    }

    /// Joins text cells that became adjacent and removes empty ones (except
    /// one whose source is open, until it closes), moving cursors along.
    fn merge_prose(&mut self) {
        let keep = self.source.as_ref().map(|s| s.cell);
        let merges = self.engine.merge_adjacent_text(keep);
        let empty = self.engine.remove_empty_text(keep.or(self.text_cursor_cell()));
        if merges.is_empty() && empty.is_empty() {
            return;
        }
        // Cursors in a removed empty cell go to the gap it leaves.
        for r in &empty {
            self.map(|q| match q {
                Pos::Text { node, .. } if node == r.cell => Pos::Gap(r.after),
                Pos::Cell(c) if c == r.cell => Pos::Gap(r.after),
                q => q,
            });
        }
        for m in &merges {
            self.map(|q| match q {
                Pos::Text { node, at } if node == m.removed => {
                    Pos::Text { node: m.into, at: sw_graph::text::At::new(m.offset + at.offset, at.depth) }
                }
                Pos::Cell(c) if c == m.removed => Pos::Text { node: m.into, at: sw_graph::text::At::new(m.offset, 0) },
                q => q,
            });
        }
        self.refresh();
        self.normalize();
    }

    /// The text cell of the main cursor (kept even when empty: it is being typed in).
    fn text_cursor_cell(&self) -> Option<CellId> {
        match self.cursor() {
            Some(Pos::Text { node, .. }) => Some(node),
            _ => None,
        }
    }

    /// Runs an action; returns false when it did not apply (nothing to
    /// expand, no enclosing node…), for [`Action::Either`].
    fn exec(&mut self, action: &Action, layout: &dyn Layout) -> bool {
        // While a line is asked for, editing actions edit it.
        if self.prompt.is_some()
            && let Some(applied) = self.prompt_edit(action)
        {
            return applied;
        }
        match action {
            Action::Seq(xs) => xs.iter().for_each(|a| {
                self.exec(a, layout);
                self.sync_reveal();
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
                // Undo drops what was being typed (its edits undo as one
                // step); redo commits it first.
                let token = if *action == Action::Undo {
                    self.structure.as_mut().and_then(|s| s.token.take())
                } else {
                    self.commit_token();
                    None
                };
                let done = match token {
                    Some(t) => {
                        self.map(|q| if matches!(q, Pos::Token(_)) { Pos::Slot(t.origin) } else { q });
                        self.engine.end_group();
                        if self.engine.undo_since(t.undo_mark) {
                            self.engine.merge_undo(t.undo_mark);
                            self.engine.undo();
                        }
                        true
                    }
                    None if *action == Action::Undo => self.engine.undo(),
                    None => self.engine.redo(),
                };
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
            Action::Goto(doc, loc) => return self.goto(doc.as_deref(), loc, layout),
            Action::Prompt(question, callback) => {
                self.prompt = Some(Prompt { question: question.clone(), text: String::new(), cursor: 0, callback: callback.clone() });
            }
            Action::Submit => {
                let Some(p) = self.prompt.take() else { return false };
                match self.engine.call_loading(&p.callback.0, vec![Value::text(&p.text)]) {
                    Ok(Value::Action(a)) => return self.exec(&a, layout),
                    Ok(other) => self.status = format!("prompt gave {other} instead of an action"),
                    Err(e) => self.status = format!("prompt failed: {e}"),
                }
            }
            Action::Cancel => return self.prompt.take().is_some(),
            Action::NewDocument => self.visit(&sw_core::docs::anonymous_name()),
            Action::OpenDocument(name) => {
                // Names are the user's, typed as in a shell: relative to the
                // working directory, not to the document's.
                let cwd = std::env::current_dir().ok();
                let path = sw_core::docs::find_document(name, cwd.as_deref());
                return self.goto(Some(&path), &sw_core::docs::Location::Start, layout);
            }
            Action::LinkHere => return self.link_here(),
            Action::MakeLink(target) => return self.make_link(target),
            Action::ToggleCheck(at) => return self.toggle_check(*at),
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
            Action::Return => self.go_back(layout),
            Action::ToggleSource => {
                if self.source.is_some() {
                    self.close_source();
                } else if let Some(cell) = self.structure.as_ref().map(|s| s.cell) {
                    // From the structure to the text of the same cell.
                    self.finish_structure();
                    if self.engine.cell_index(cell).is_some() || self.is_embed(cell) {
                        self.open_cell(cell, true);
                    } else {
                        self.selections.clear();
                        self.refresh();
                    }
                } else {
                    self.open_source();
                }
            }
            Action::ToggleCode => return self.toggle_code(),
            Action::NextHole => return self.jump_to_hole(true, layout),
            Action::PrevHole => return self.jump_to_hole(false, layout),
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
                let (mut block, mut display) = self.location(p)?;
                let delta = if m == Motion::Up { -1 } else { 1 };
                // Lines without stops (a result being shown) are passed over.
                loop {
                    let (b, d) = layout.vertical(&self.view, block, display, delta)?;
                    if let Some(i) = self.view.nearest(b, d) {
                        return stop(i);
                    }
                    (block, display) = (b, d);
                }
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
                    // Places at the same spot (around hidden markers) cross nothing.
                    if a.block == b.block && a.display == b.display {
                        return Some(ZERO_WIDTH);
                    }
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
                while crossed(i).is_some_and(|c| c == ZERO_WIDTH || word(c)) {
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
        let edge = self.edge();
        // The structural view has a single cursor selecting slots.
        let kind = if self.structure.is_some() && kind == MotionKind::Extend { MotionKind::Move } else { kind };
        // In a structure the arrows move through the tree.
        let arrow = matches!(m, Motion::Left | Motion::Right | Motion::Up | Motion::Down);
        let structural = kind == MotionKind::Move && arrow && self.structure.is_some() && self.selections.len() == 1;
        if structural && let Some((p, edge)) = self.struct_motion(m, edge) {
            self.set_caret(p);
            if let (Some(sv), Pos::Slot(s)) = (self.structure.as_mut(), p) {
                sv.edge = edge.map(|e| (s, e));
            }
            self.refresh();
        } else {
            self.flat_motion(m, kind, layout);
        }
        self.normalize();
        let forward = match (before.and_then(|p| self.order(p)), self.cursor().and_then(|p| self.order(p))) {
            (Some(a), Some(b)) => b >= a,
            _ => true,
        };
        self.settle(forward);
    }

    /// Where an arrow takes the cursor of a structure, and on which edge of
    /// the slot it is then. Left and Right go to the previous and next
    /// sibling, stopping first right before (Left) or after (Right) the
    /// selected expression; past the first or the last sibling they go to
    /// the parent. Up goes to the parent and Down to the first child. From
    /// the cell itself, Left, Up and Right leave it. In a token, Left and
    /// Right move through its text until its ends, where it is committed.
    /// `None`: the motion is not structural (it moves through the stops).
    fn struct_motion(&mut self, m: Motion, edge: Option<Edge>) -> Option<(Pos, Option<Edge>)> {
        let cell = self.structure.as_ref()?.cell;
        let (slot, edge) = match self.cursor()? {
            Pos::Token(o) => {
                let len = self.structure.as_ref()?.token.as_ref()?.text.len();
                let edge = match m {
                    Motion::Left => o == 0,
                    Motion::Right => o >= len,
                    _ => true,
                };
                if !edge {
                    return None;
                }
                self.commit_token();
                self.refresh();
                self.normalize();
                // Leaving the token's end is leaving the slot past its edge.
                let past = match m {
                    Motion::Right => Some(Edge::After),
                    Motion::Left => Some(Edge::Before),
                    _ => None,
                };
                match self.cursor()? {
                    Pos::Slot(s) => (s, past),
                    _ => return None,
                }
            }
            Pos::Slot(s) => (s, edge),
            _ => return None,
        };
        let g = self.engine.graph();
        let slots = &self.view.slots;
        let parent = if slot == Slot::Node(cell) { None } else { structure::displayed_parent(g, slots, slot) };
        let here = Some(Pos::Slot(slot));
        // The stops of the cell, to leave it.
        let inside = |s: &&crate::view::Stop| s.cell == cell && is_structural(s.pos);
        let first = self.view.stops.iter().position(|s| inside(&s));
        let last = self.view.stops.iter().rposition(|s| inside(&s));
        let before = first.and_then(|i| i.checked_sub(1)).and_then(|i| self.view.stops.get(i)).map(|s| s.pos);
        let after = last.and_then(|i| self.view.stops.get(i + 1)).map(|s| s.pos);
        let plain = |p: Option<Pos>| p.map(|p| (p, None));
        if m == Motion::Down {
            return plain(structure::displayed_children(g, slots, slot).first().map(|c| Pos::Slot(*c)).or(here));
        }
        let Some(parent) = parent else {
            return match m {
                Motion::Left | Motion::Up => plain(before.or(here)),
                _ => plain(after.or(here)),
            };
        };
        // Expressions have edges, where text can be typed next to them.
        let edges = matches!(slot, Slot::Node(_))
            && !structure::is_hole(g, slot)
            && matches!(structure::family(g, slot), Family::Expr | Family::CellExpr);
        match (m, edge) {
            (Motion::Up, _) => plain(Some(Pos::Slot(parent))),
            (Motion::Right, None) if edges => Some((Pos::Slot(slot), Some(Edge::After))),
            (Motion::Left, None) if edges => Some((Pos::Slot(slot), Some(Edge::Before))),
            (Motion::Right, Some(Edge::Before)) | (Motion::Left, Some(Edge::After)) => plain(here),
            _ => {
                let siblings = structure::displayed_children(g, slots, parent);
                let next = siblings.iter().position(|s| *s == slot).and_then(|i| match m {
                    Motion::Right => siblings.get(i + 1),
                    _ => i.checked_sub(1).and_then(|j| siblings.get(j)),
                });
                plain(Some(Pos::Slot(*next.unwrap_or(&parent))))
            }
        }
    }

    /// The edge of its slot the main cursor is at (`None`: on the slot).
    pub fn edge(&self) -> Option<Edge> {
        match (self.cursor(), self.structure.as_ref()?.edge) {
            (Some(Pos::Slot(s)), Some((e, edge))) if e == s => Some(edge),
            _ => None,
        }
    }

    /// A motion through the stops of the view.
    fn flat_motion(&mut self, m: Motion, kind: MotionKind, layout: &dyn Layout) {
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
            Pos::Before { node, offset } => {
                e.engine.text_cell(node).is_some_and(|t| t.marks.iter().any(|m| m.is_line() && m.start == offset)) && e.order(p).is_some()
            }
            Pos::Text { node, at } => {
                e.engine.text_cell(node).is_some_and(|t| at.offset <= t.text.len() && t.text.is_char_boundary(at.offset))
                    && e.order(p).is_some()
            }
            Pos::Cell(c) => (e.engine.cell_index(c).is_some() || e.is_embed(c)) && e.order(p).is_some(),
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
        if let Some(sv) = self.structure.as_mut() {
            sv.edge = None;
        }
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
                if self.engine.cell_index(c).is_some() || self.is_embed(c) {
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
            Pos::Text { node, at } => {
                if let Some(after) = self.text_insert(node, at, t) {
                    let here = Pos::Text { node, at };
                    self.map(|q| if q == here { Pos::Text { node, at: after } } else { q });
                }
            }
            Pos::Before { node, offset } => {
                // A plain line before the formatted one; a line break only
                // makes it, the cursor staying before the formatted line.
                if self.edit_text(node, |rt| rt.line_before(offset)).is_none() {
                    return;
                }
                if t == "\n" {
                    return;
                }
                let start = Pos::Text { node, at: sw_graph::text::At::new(offset, 0) };
                let moved = Pos::Before { node, offset: offset + 1 };
                self.map(|q| if q == moved { start } else { q });
                self.insert_at(start, t);
            }
            Pos::Gap(after) => {
                // Text started between cells is a new text cell there.
                let index = match after {
                    None => 0,
                    Some(c) => match self.engine.cell_index(c) {
                        Some(i) => i + 1,
                        None => return,
                    },
                };
                let cell = self.engine.detached(|g| g.add(Node::TextItem(sw_graph::text::RichText::default())));
                self.engine.insert_cells(index, &[cell]);
                let start = Pos::Text { node: cell, at: sw_graph::text::At::default() };
                self.map(|q| if q == p { start } else { q });
                self.insert_at(start, t);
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
            (Pos::Text { node, at: x }, Pos::Text { node: n2, at: y }) if node == n2 => {
                let (x, y) = if y < x { (y, x) } else { (x, y) };
                if x.offset < y.offset {
                    self.text_delete(node, x, y.offset);
                }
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
            (Pos::Text { node: a, .. }, Pos::Text { node: b, .. }) if a == b => return self.delete_between(lo, hi),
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
        // The same for text cells.
        let mut texts: Vec<(NodeId, sw_graph::text::At, sw_graph::text::At)> = vec![];
        for st in &self.view.stops[i..=j] {
            if let Pos::Text { node, at } = st.pos {
                match texts.iter_mut().find(|r| r.0 == node) {
                    Some(r) => {
                        r.1 = r.1.min(at);
                        r.2 = r.2.max(at);
                    }
                    None => texts.push((node, at, at)),
                }
            }
        }
        for (node, x, y) in texts {
            self.delete_between(Pos::Text { node, at: x }, Pos::Text { node, at: y });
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
        // Before a formatted line, deleting forward is as at its start;
        // backward, it deletes what is before the line, the cursor staying
        // before it.
        if !backward {
            self.map(|q| match q {
                Pos::Before { node, offset } => Pos::Text { node, at: sw_graph::text::At::new(offset, 0) },
                q => q,
            });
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
                Pos::Text { node, at } => {
                    self.text_delete_at(node, at, backward);
                    None
                }
                Pos::Before { node, offset } => {
                    if let Some(p) = self.delete_before_line(node, offset) {
                        self.selections[i] = Selection::caret(p);
                    }
                    None
                }
                Pos::Cell(_) | Pos::Gap(_) | Pos::Slot(_) | Pos::Token(_) => None,
            };
            if let Some(o) = other {
                self.delete_between(s.head, o);
            }
        }
        self.refresh();
        self.normalize();
    }

    /// Backspace before the formatted line at `offset` of a text: deletes
    /// the end of the line before it (an empty line, all of it), the cursor
    /// staying before the formatted line.
    fn delete_before_line(&mut self, node: NodeId, offset: usize) -> Option<Pos> {
        use sw_graph::text::At;
        let t = self.engine.text_cell(node)?;
        if offset == 0 {
            return None;
        }
        let len = t.text.len();
        let bytes = t.text.as_bytes();
        let empty = offset == 1 || bytes[offset - 2] == b'\n';
        if empty {
            self.text_delete(node, At::new(offset - 1, 0), offset);
        } else {
            self.text_delete_at(node, At::new(offset - 1, 0), true);
        }
        let removed = len - self.engine.text_cell(node).map_or(len, |t| t.text.len());
        Some(Pos::Before { node, offset: offset - removed })
    }

    // ------------------------------------------------------------ source

    fn open_cell(&mut self, cell: CellId, at_start: bool) {
        let (buffer, markup) = self.cell_text(cell);
        let offset = if at_start { 0 } else { buffer.len() };
        self.source = Some(SourceView { cell, buffer, error: None, markup });
        self.set_caret(Pos::Source(offset));
        self.refresh();
    }

    /// Opens the source of the cell under the main cursor (prose included).
    fn open_source(&mut self) {
        let Some(p) = self.cursor() else { return };
        let Some(cell) = self.cell_of(p) else { return };
        let (buffer, markup) = self.cell_text(cell);
        // Keep the cursor at the same text when it was inside a prose literal.
        let offset = match p {
            Pos::Text { node, at } => self.engine.text_cell(node).map(|t| {
                let (before, _) = markup::split_rich(t, at.offset);
                sw_syntax::markup::print_rich(self.engine.graph(), &before).len().min(buffer.len())
            }),
            Pos::Prose { node, offset } => self.prose_text(node).and_then(|text| {
                let literal = format!("/*{}*/", sw_syntax::escape_prose(&text));
                let at = buffer.find(&literal)?;
                Some(at + 2 + sw_syntax::escape_prose(&text[..offset.min(text.len())]).len())
            }),
            _ => None,
        };
        self.source = Some(SourceView { cell, buffer, error: None, markup });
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
        let after = if self.engine.cell_index(cell).is_some() || self.is_embed(cell) { Some(cell) } else { prev };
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
        use sw_graph::text::At;
        // Code embedded in text: right after it.
        if let Some(c) = cell
            && self.engine.cell_index(c).is_none()
        {
            return self.after_embed(c);
        }
        let next = match cell {
            None => 0,
            Some(c) => self.engine.cell_index(c)? + 1,
        };
        if let Some(&n) = self.engine.items().get(next)
            && self.engine.text_cell(n).is_some()
        {
            return Some(Pos::Text { node: n, at: At::default() });
        }
        if let Some(c) = cell
            && let Some(t) = self.engine.text_cell(c)
        {
            return Some(Pos::Text { node: c, at: At::new(t.text.len(), 0) });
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
            } else {
                self.remove_embed(src.cell);
            }
        } else if src.error.is_some() {
            self.status = "the source did not parse; the last valid version was kept".into();
        }
        Some(src.cell)
    }

    /// The text of a cell for its source: formatted text with its markup,
    /// anything else as code; and whether it is markup.
    fn cell_text(&self, cell: CellId) -> (String, bool) {
        let g = self.engine.graph();
        match g.get(cell) {
            Node::TextItem(_) => (sw_syntax::markup::markup_text(g, cell), true),
            n if !n.is_item() => (sw_syntax::print_node(g, cell), false),
            _ => (sw_syntax::print_item(g, cell), false),
        }
    }

    /// Applies the source buffer to its cell when it parses.
    fn reparse(&mut self) {
        let Some(src) = self.source.as_mut() else { return };
        let Some(index) = self.engine.cell_index(src.cell) else {
            // Code embedded in text: an expression.
            let cell = src.cell;
            let buffer = src.buffer.clone();
            if !self.is_embed(cell) {
                self.source = None;
                return self.refresh();
            }
            let error = if buffer.trim().is_empty() {
                Some("empty (closing the source removes it)".to_string())
            } else {
                match self.engine.detached(|g| sw_syntax::parse_expr(g, &buffer)) {
                    Ok(e) => {
                        let edit = self.engine.graph().replace_with(cell, e);
                        self.engine.apply(edit);
                        None
                    }
                    Err(e) => Some(e.to_string()),
                }
            };
            if let Some(src) = self.source.as_mut() {
                src.error = error;
            }
            return self.refresh();
        };
        if src.buffer.trim().is_empty() {
            src.error = Some("empty (closing the source removes the cell)".into());
        } else if src.markup {
            let buffer = src.buffer.clone();
            let parsed = self.engine.detached(|g| sw_syntax::markup::parse_document_items(g, &buffer));
            let error = match parsed.as_deref() {
                Ok([item]) => {
                    let edit = self.engine.graph().replace_with(self.engine.items()[index], *item);
                    self.engine.apply(edit);
                    None
                }
                Ok(_) => Some("this text is more than one piece of formatted text".to_string()),
                Err(e) => Some(e.to_string()),
            };
            if let Some(src) = self.source.as_mut() {
                src.error = error;
            }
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
        if self.engine.cell_index(src.cell).is_none() && !self.is_embed(src.cell) {
            self.source = None;
            return;
        }
        let (buffer, markup) = self.cell_text(src.cell);
        let len = buffer.len();
        self.source = Some(SourceView { cell: src.cell, buffer, error: None, markup });
        self.map(|q| match q {
            Pos::Source(o) => Pos::Source(o.min(len)),
            q => q,
        });
    }

    /// Selects the next hole of the open cell after the cursor (`forward`)
    /// or the one before it, going around the cell; without another hole,
    /// goes to the next (or previous) leaf, leaving the cell past its ends.
    /// False outside a structure.
    fn jump_to_hole(&mut self, forward: bool, layout: &dyn Layout) -> bool {
        if self.structure.is_none() {
            return false;
        }
        if matches!(self.cursor(), Some(Pos::Token(_))) {
            self.commit_token();
            self.refresh();
            self.normalize();
        }
        let Some(Pos::Slot(here)) = self.cursor() else { return false };
        // Slots in document order (enclosing ones first).
        let g = self.engine.graph();
        let slots: Vec<Slot> = self.view.slots.iter().map(|r| r.slot).collect();
        let at = slots.iter().position(|s| *s == here);
        let holes: Vec<usize> = (0..slots.len()).filter(|&i| Some(i) != at && structure::is_hole(g, slots[i])).collect();
        let next = match (forward, at) {
            (true, Some(at)) => holes.iter().find(|&&i| i > at).or(holes.first()),
            (false, Some(at)) => holes.iter().rev().find(|&&i| i < at).or(holes.last()),
            (true, None) => holes.first(),
            (false, None) => holes.last(),
        };
        match next {
            Some(&i) => {
                self.set_caret(Pos::Slot(slots[i]));
                self.refresh();
                self.normalize();
                self.settle(forward);
            }
            // No other hole: through the leaves in order, into the
            // selected node and out of the cell past its ends.
            None => {
                self.flat_motion(if forward { Motion::Right } else { Motion::Left }, MotionKind::Move, layout);
                self.normalize();
                self.settle(forward);
            }
        }
        true
    }

    /// Sets the cells of code whose code is hidden (only their result shows).
    pub fn set_hidden_code(&mut self, cells: Vec<CellId>) {
        for c in self.engine.items().to_vec() {
            self.engine.set_closed(c, cells.contains(&c));
        }
        self.refresh();
        self.normalize();
    }

    /// Closes the code of the cell under the cursor while it is not edited
    /// (only its result shows), or opens it again: an edit of the document,
    /// saved with it (`<pre closed>`) and undone as any other.
    fn toggle_code(&mut self) -> bool {
        let cell = match (self.source.as_ref(), self.structure.as_ref()) {
            (Some(s), _) => Some(s.cell),
            (_, Some(s)) => Some(s.cell),
            _ => self.cursor().and_then(|p| self.cell_of(p)),
        };
        let Some(cell) = cell.filter(|c| self.engine.text_cell(*c).is_none() && self.engine.cell_index(*c).is_some()) else {
            self.status = "there is no code here".into();
            return false;
        };
        let closed = self.engine.closed().contains(&cell);
        self.engine.set_closed(cell, !closed);
        self.refresh();
        self.normalize();
        true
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
        // Inside the text of a text cell, the text is split there and the
        // code goes between its two halves (at its start, before it).
        if self.source.is_none()
            && self.structure.is_none()
            && let Some(Pos::Text { node, at }) = self.cursor()
            && let Some(t) = self.engine.text_cell(node)
            && at.offset < t.text.len()
        {
            let cell = if at.offset == 0 {
                let Some(index) = self.engine.cell_index(node) else { return };
                if self.engine.insert_items(index, "?;").is_err() {
                    return;
                }
                self.engine.items()[index]
            } else {
                let Some(cell) = self.split_text(node, at.offset, "?;") else { return };
                cell
            };
            let Node::ExprItem(hole) = *self.engine.graph().get(cell) else { return };
            self.structure = Some(StructView { cell, token: None, edge: None });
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
        self.structure = Some(StructView { cell, token: None, edge: None });
        self.set_caret(Pos::Slot(Slot::Node(hole)));
        self.refresh();
    }

    // --------------------------------------------------------- structure

    /// Opens a cell for structural editing, selecting its first slot (or its
    /// last one, coming back).
    fn open_structure(&mut self, cell: CellId, at_start: bool) {
        self.structure = Some(StructView { cell, token: None, edge: None });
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
        if self.is_embed(sv.cell) && matches!(self.engine.graph().get(sv.cell), Node::Hole) {
            self.remove_embed(sv.cell);
        }
        Some(sv.cell)
    }

    /// After undo/redo: the structure follows its cell, and the cursor stays
    /// in it.
    fn resync_structure(&mut self) {
        let Some(cell) = self.structure.as_ref().map(|s| s.cell) else { return };
        if self.engine.cell_index(cell).is_none() && !self.is_embed(cell) {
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
        if let Some(edge) = t.edge {
            // Text typed next to the slot is read with the slot's own.
            let text = t.text.trim();
            if !text.is_empty() {
                let own = self.own_text(t.origin);
                let src = match edge {
                    Edge::Before => format!("{text} {own}"),
                    Edge::After => format!("{own} {text}"),
                };
                if let Err(e) = self.fill(t.origin, &src, false, false) {
                    self.status = format!("`{src}`: {e}");
                }
            }
            self.engine.merge_undo(t.undo_mark);
            self.map(|q| if matches!(q, Pos::Token(_)) { Pos::Slot(t.origin) } else { q });
            return true;
        }
        // What was typed is already in the slot, unless it does not parse:
        // then the slot gets back what it held.
        let slot = match &t.error {
            Some(e) => {
                self.restore(&t.original);
                self.status = format!("`{}`: {e}", t.text.trim());
                t.origin
            }
            None if t.text.trim().is_empty() => t.origin,
            None => t.slot,
        };
        self.engine.merge_undo(t.undo_mark);
        self.map(|q| if matches!(q, Pos::Token(_)) { Pos::Slot(slot) } else { q });
        true
    }

    /// Drops what is being typed, giving the slot back what it held.
    fn drop_token(&mut self) -> Option<Token> {
        let t = self.structure.as_mut().and_then(|s| s.token.take())?;
        self.restore(&t.original);
        self.map(|q| if matches!(q, Pos::Token(_)) { Pos::Slot(t.origin) } else { q });
        Some(t)
    }

    /// Replaces a slot with `src` read as what the slot holds (an expression,
    /// a pattern, a type, a name; an item at the top of a cell). With `wrap`,
    /// what the slot held goes into the first hole of `src` (with `reuse`,
    /// when the holes of `src` match its parts, they fill them instead: see
    /// [`Editor::reuse_children`]). Returns the node
    /// that changed (the slot's node, or the cell when an item replaced it).
    fn fill(&mut self, slot: Slot, src: &str, wrap: bool, reuse: bool) -> Result<NodeId, String> {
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
        if wrap && reuse && self.reuse_children(n, root) {
            // The template took the place of what the slot held, with its children.
        } else if wrap {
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

    /// When the holes of a template (`root`, detached) match the children of
    /// what a slot holds (`n`) one for one, a name for each name and a node
    /// for each node, fills them with those children: one construct replaces
    /// another keeping its parts (`let f = …` expanded with `let rec ? = ?`
    /// gives `let rec f = …`; `a + b` with `? * ?` gives `a * b`). Returns
    /// whether it did.
    fn reuse_children(&mut self, n: NodeId, root: NodeId) -> bool {
        let g = self.engine.graph();
        let old = match g.get(n) {
            Node::ExprItem(e) => *e,
            Node::Hole => return false,
            _ => n,
        };
        let children = structure::child_slots(g, old);
        let holes = structure::holes(g, root);
        let same_kinds = children.iter().zip(&holes).all(|(c, h)| matches!((c, h), (Slot::Node(_), Slot::Node(_)) | (Slot::Name(..), Slot::Name(..))));
        if children.is_empty() || children.len() != holes.len() || !same_kinds {
            return false;
        }
        for (child, hole) in children.into_iter().zip(holes) {
            let g = self.engine.graph();
            let edit = match (child, hole) {
                (Slot::Node(c), Slot::Node(h)) => Edit::Replace { id: h, node: g.get(c).clone() },
                (Slot::Name(o, i), Slot::Name(owner, j)) => {
                    let name = structure::name_of(g, o, i).unwrap_or_default();
                    match structure::with_name(g, owner, j, &name) {
                        Ok(node) => Edit::Replace { id: owner, node },
                        Err(_) => continue,
                    }
                }
                _ => unreachable!("kinds were checked"),
            };
            self.engine.apply(edit);
        }
        true
    }

    /// A slot's text, to be read again with text typed next to it: in
    /// parentheses unless it is a leaf, so that it stays one operand.
    fn own_text(&self, slot: Slot) -> String {
        let g = self.engine.graph();
        let text = sw_syntax::print_node(g, slot_node(slot));
        if structure::is_leaf(g, slot) { text } else { format!("({text})") }
    }

    /// Selects the first hole of a node, or the node itself.
    fn select_in(&mut self, node: NodeId) {
        let slot = structure::first_hole(self.engine.graph(), node).unwrap_or(Slot::Node(node));
        self.set_caret(Pos::Slot(slot));
    }

    fn struct_insert(&mut self, head: Pos, t: &str) {
        let Some(sv) = self.structure.as_mut() else { return };
        if t == "\n" {
            // Enter commits what is being typed, and goes on to its first
            // hole; else it adds an element after the selected one (an
            // argument, an arm, a parameter…; not a cell: that is
            // `add_sibling` or `new_code_cell`).
            let typed = sv.token.is_some();
            if typed {
                self.commit_token();
                self.refresh();
            }
            let Some(Pos::Slot(slot)) = self.cursor() else { return };
            let g = self.engine.graph();
            match slot {
                Slot::Node(n) if typed && let Some(h) = structure::first_hole(g, n) => self.set_caret(Pos::Slot(h)),
                // A parameter: the next one.
                Slot::Name(owner, _) if matches!(g.get(owner), Node::Fn(..)) => {
                    self.add_sibling();
                }
                // Another name (a definition's, an import's): what is left
                // to fill of its owner.
                Slot::Name(owner, _) => {
                    if let Some(h) = structure::first_hole(g, owner) {
                        self.set_caret(Pos::Slot(h));
                    }
                }
                Slot::Node(n) => {
                    let cell = self.structure.as_ref().map(|s| s.cell);
                    if Some(n) != cell && g.parent(n) != cell {
                        self.add_sibling();
                    }
                }
            }
            return;
        }
        match head {
            Pos::Slot(slot) => {
                let cell = sv.cell;
                let g = self.engine.graph();
                let mut original = vec![(slot_node(slot), g.get(slot_node(slot)).clone())];
                if slot_node(slot) != cell {
                    original.push((cell, g.get(cell).clone()));
                }
                let undo_mark = self.engine.undo_mark();
                let edge = sv.edge.filter(|(s, _)| *s == slot).map(|(_, e)| e);
                let token = Token { slot, text: t.to_string(), error: None, origin: slot, original, undo_mark, edge };
                if let Some(sv) = self.structure.as_mut() {
                    sv.token = Some(token);
                }
                self.set_caret(Pos::Token(t.len()));
            }
            Pos::Token(o) => {
                let Some(tok) = sv.token.as_mut() else { return };
                let o = o.min(tok.text.len());
                tok.text.insert_str(o, t);
                self.set_caret(Pos::Token(o + t.len()));
            }
            _ => return,
        }
        self.preview_token();
    }

    /// Puts nodes back as they were.
    fn restore(&mut self, nodes: &[(NodeId, Node)]) {
        for (id, node) in nodes {
            if self.engine.graph().get(*id) != node {
                self.engine.apply(Edit::Replace { id: *id, node: node.clone() });
            }
        }
    }

    /// Reads what is being typed into its slot, so that the cell is
    /// evaluated with it. Text that cannot be read leaves the last version
    /// that could, and says why; empty text gives the slot back as it was.
    /// The token's edits undo as one step.
    fn preview_token(&mut self) {
        let Some(sv) = self.structure.as_ref() else { return };
        let cell = sv.cell;
        let Some(t) = sv.token.clone() else { return };
        // Text next to the slot is read with it when it is committed.
        if t.edge.is_some() {
            return;
        }
        let g = self.engine.graph();
        let last: Vec<(NodeId, Node)> = t.original.iter().map(|(id, _)| (*id, g.get(*id).clone())).collect();
        self.restore(&t.original);
        let result = if t.text.trim().is_empty() { Ok(None) } else { self.fill(t.origin, &t.text, false, false).map(Some) };
        let (slot, error) = match result {
            // An item replaced the cell: the text stands for all of it.
            Ok(Some(target)) if target == cell && matches!(t.origin, Slot::Node(n) if n != cell) => (Slot::Node(cell), None),
            Ok(_) => (t.origin, None),
            Err(e) => {
                self.restore(&last);
                (t.slot, Some(e))
            }
        };
        if let Some(tok) = self.structure.as_mut().and_then(|s| s.token.as_mut()) {
            tok.slot = slot;
            tok.error = error;
        }
        self.engine.merge_undo(t.undo_mark);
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
                    self.preview_token();
                }
                // Deleting past an empty token gives the slot back.
                None if tok.text.is_empty() => {
                    self.commit_token();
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
            let Some(i) = self.engine.cell_index(cell) else {
                // Code embedded in text goes away, the cursor where it was.
                self.structure = None;
                self.map(|q| if is_structural(q) { Pos::Cell(cell) } else { q });
                self.remove_embed(cell);
                self.refresh();
                self.normalize();
                return;
            };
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
        let Some(node) = structure::without_child(g, parent, slot) else {
            self.set_caret(Pos::Slot(Slot::Node(parent)));
            return;
        };
        // The element before it is selected (or else the first one left).
        let before = structure::displayed_children(g, &self.view.slots, Slot::Node(parent));
        let at = before.iter().position(|s| *s == slot).unwrap_or(0);
        self.engine.apply(Edit::Replace { id: parent, node });
        self.refresh();
        let after = structure::displayed_children(self.engine.graph(), &self.view.slots, Slot::Node(parent));
        let target = before[..at].iter().rev().find(|s| after.contains(s)).or(after.first());
        self.set_caret(Pos::Slot(target.copied().unwrap_or(Slot::Node(parent))));
    }

    /// Accepts the selected suggestion.
    fn expand(&mut self) -> bool {
        let suggestions = self.suggestions();
        let Some(e) = suggestions.get(self.suggestion.min(suggestions.len().saturating_sub(1))).cloned() else {
            return false;
        };
        // A name already typed in full has nothing to expand to.
        if !e.prose && self.typed_word().is_some_and(|(w, _)| *w == *e.template) {
            return false;
        }
        self.suggestion = 0;
        if e.markup {
            self.expand_markup(&e)
        } else if e.prose {
            self.expand_prose(&e)
        } else {
            self.expand_code(&e)
        }
    }

    /// Replaces the word typed before the caret with the expansion. With
    /// nothing else typed, the template goes over what the slot held (into
    /// its first hole); else it is spliced into the text, and a template that
    /// starts with a hole (`? * ?`) takes the text before the word as its
    /// first operand (`x *` gives `x * ?`), one that ends with a hole the text
    /// after it as its last. Typed right after a slot, the slot's text comes
    /// before what is typed (so `+` after `f(x)` gives `f(x) + ?`); typed right
    /// before it, after (`-` before `x` gives `? - x`).
    fn expand_code(&mut self, e: &Expansion) -> bool {
        let Some(Pos::Token(o)) = self.cursor() else { return false };
        let Some(t) = self.structure.as_ref().and_then(|s| s.token.as_ref()) else { return false };
        let text = t.text.clone();
        let own = t.edge.map(|edge| (edge, self.own_text(t.origin)));
        let o = o.min(text.len());
        let word = last_word(&text[..o]);
        let (mut before, mut after) = (text[..o - word.len()].to_string(), text[o..].to_string());
        match &own {
            Some((Edge::After, own)) => before = format!("{own} {before}"),
            Some((Edge::Before, own)) => after = format!("{after} {own}"),
            None => {}
        }
        let source = if before.trim().is_empty() && after.trim().is_empty() {
            None
        } else {
            let template = e.template.trim();
            let mut src = template.to_string();
            let left = template.starts_with('?') && !before.trim().is_empty();
            let right = template.ends_with('?') && !after.trim().is_empty() && (template.len() > 1 || !left);
            if left {
                src = src.replacen('?', before.trim(), 1);
            }
            if right {
                let at = src.rfind('?').expect("the template ends with a hole");
                src.replace_range(at..at + 1, after.trim());
            }
            let before = if left { "" } else { before.as_str() };
            let after = if right { "" } else { after.as_str() };
            Some(format!("{before}{src}{after}"))
        };
        // The text typed is not kept as it was: the slot gets back what it
        // held before it is filled.
        let Some(t) = self.drop_token() else { return false };
        let result = match &source {
            // Over the slot the expansion replaces it (keeping its parts when
            // they match).
            None => self.fill(t.origin, &e.template, true, true),
            Some(src) => self.fill(t.origin, src, false, false),
        };
        match result {
            Ok(target) => {
                self.engine.merge_undo(t.undo_mark);
                self.refresh();
                self.select_in(target);
            }
            Err(msg) => {
                self.status = format!("expansion `{}`: {msg}", e.name);
                self.set_caret(Pos::Token(t.text.len()));
                if let Some(sv) = self.structure.as_mut() {
                    sv.token = Some(t);
                }
                self.preview_token();
            }
        }
        self.refresh();
        self.normalize();
        true
    }

    /// Replaces `\word` before the caret with the expansion: in the text of
    /// the document see [`Editor::expand_in_text`]; in prose inside code the
    /// text becomes a `cat` of the text before, the expansion and the text after.
    fn expand_prose(&mut self, e: &Expansion) -> bool {
        if let Some(Pos::Text { node, at }) = self.cursor() {
            return self.expand_in_text(e, node, at);
        }
        let Some(Pos::Prose { node, offset }) = self.cursor() else { return false };
        let Some((word, true)) = self.typed_word() else { return false };
        let Some(text) = self.prose_text(node) else { return false };
        let start = offset - word.len() - 1;
        let (before, after) = (text[..start].to_string(), text[offset..].to_string());
        let item = match self.engine.detached(|g| sw_syntax::parse_item(g, &e.template)) {
            Ok(item) => item,
            Err(err) => {
                self.status = format!("expansion `{}`: {}", e.name, err.message);
                return true;
            }
        };
        // Prose in code: the text becomes a `cat` of the text before, the
        // expansion and the text after.
        let target = {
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
            self.structure = Some(StructView { cell, token: None, edge: None });
            self.set_caret(Pos::Slot(hole));
        } else if let Some(p) = self.after_cell(Some(cell_or(g, self.engine.doc(), target))) {
            self.set_caret(p);
        }
        self.refresh();
        self.normalize();
        true
    }

    /// `\word` expanded in text: an expression is embedded there, anything
    /// else (a definition) goes in a cell of its own, the text split around it.
    fn expand_in_text(&mut self, e: &Expansion, node: NodeId, at: sw_graph::text::At) -> bool {
        use sw_graph::text::At;
        let Some((word, true)) = self.typed_word() else { return false };
        let start = at.offset - word.len() - 1;
        let item = match self.engine.detached(|g| sw_syntax::parse_item(g, &e.template)) {
            Ok(item) => item,
            Err(err) => {
                self.status = format!("expansion `{}`: {}", e.name, err.message);
                return true;
            }
        };
        self.text_delete(node, At::new(start, 0), at.offset);
        let unit = match *self.engine.graph().get(item) {
            Node::ExprItem(expr) => {
                self.edit_text(node, |t| t.insert_embed(At::new(start, 0), expr).1);
                expr
            }
            _ => match self.split_text(node, start, &e.template) {
                Some(cell) => cell,
                None => return false,
            },
        };
        self.refresh();
        let g = self.engine.graph();
        if let Some(p) = structure::first_empty_prose(g, unit) {
            self.set_caret(Pos::Prose { node: p, offset: 0 });
        } else if let Some(hole) = structure::first_hole(g, unit) {
            self.structure = Some(StructView { cell: unit, token: None, edge: None });
            self.set_caret(Pos::Slot(hole));
        } else if let Some(p) = self.after_cell(Some(unit)) {
            self.set_caret(p);
        }
        self.refresh();
        self.normalize();
        true
    }

    /// Whether a node is code embedded in text.
    fn is_embed(&self, n: NodeId) -> bool {
        let g = self.engine.graph();
        g.try_get(n).is_some() && g.parent(n).is_some_and(|p| matches!(g.get(p), Node::TextItem(_)))
    }

    /// Selects the node enclosing the selected slot.
    fn select_parent(&mut self) -> bool {
        let Some(cell) = self.structure.as_ref().map(|s| s.cell) else { return false };
        if matches!(self.cursor(), Some(Pos::Token(_))) {
            self.commit_token();
            self.refresh();
        }
        let Some(Pos::Slot(slot)) = self.cursor() else { return false };
        if slot == Slot::Node(cell) {
            return false;
        }
        let Some(parent) = structure::displayed_parent(self.engine.graph(), &self.view.slots, slot) else { return false };
        self.set_caret(Pos::Slot(parent));
        self.refresh();
        true
    }

    /// Replaces the call enclosing the cursor with its argument that holds
    /// the cursor (`italic(/*x*/)` becomes `/*x*/`).
    fn unwrap(&mut self) -> bool {
        if self.unwrap_markup() {
            self.refresh();
            self.normalize();
            return true;
        }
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
        self.structure = Some(StructView { cell: new, token: None, edge: None });
        self.set_caret(Pos::Slot(Slot::Node(hole)));
        self.refresh();
        true
    }

    // -------------------------------------------------------------- host

    /// Enters another document (a file that does not exist yet is a new,
    /// empty document); this one is kept as it is until `return()`.
    fn visit(&mut self, path: &Path) {
        let engine = match Editor::engine_for(path) {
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
        self.status = format!("visiting {}", sw_core::docs::short_name(path));
    }

    /// Whether `path` names the document being edited.
    fn is_this(&self, path: &Path) -> bool {
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        self.name.as_deref().is_some_and(|n| n == path || canon(n) == canon(path))
    }

    /// Goes to a place of a document: of another one, entering it (like
    /// `visit`), or of this one, remembering where the cursors were.
    fn goto(&mut self, doc: Option<&Path>, loc: &sw_core::docs::Location, layout: &dyn Layout) -> bool {
        match doc {
            Some(path) if !self.is_this(path) => {
                let depth = self.depth();
                self.visit(path);
                if self.depth() == depth {
                    return false;
                }
            }
            _ => {
                self.jumps.push((self.selections.clone(), self.primary));
            }
        }
        match self.place_of(loc) {
            Some(p) => {
                self.motion(Motion::To(p), MotionKind::Move, layout);
                true
            }
            None => {
                self.status = format!("no place {} in {}", sw_core::docs::Target { doc: None, loc: loc.clone() }, self.short_name());
                true
            }
        }
    }

    /// The document's name, as links name it.
    pub fn short_name(&self) -> String {
        self.name.as_deref().map_or("(no file)".into(), sw_core::docs::short_name)
    }

    /// Where a place of this document is.
    fn place_of(&self, loc: &sw_core::docs::Location) -> Option<Pos> {
        use sw_core::docs::Location;
        let text_at = |cell: CellId, chars: usize| {
            let t = self.engine.text_cell(cell)?;
            let offset = t.text.char_indices().nth(chars).map_or(t.text.len(), |(i, _)| i);
            Some(Pos::Text { node: cell, at: sw_graph::text::At::new(offset, 0) })
        };
        let cell_at = |index: usize, chars: Option<usize>| {
            let cell = *self.engine.items().get(index)?;
            match self.engine.text_cell(cell) {
                Some(_) => text_at(cell, chars.unwrap_or(0)),
                None => Some(Pos::Cell(cell)),
            }
        };
        match loc {
            Location::Start if self.engine.items().is_empty() => Some(Pos::Gap(None)),
            Location::Start => cell_at(0, None),
            Location::Cell(i, chars) => cell_at(*i, *chars),
            Location::Anchor(name) => {
                let unit = self.engine.anchors().into_iter().find(|(n, _)| &**n == name)?.1;
                let item = self.engine.item_of_unit(unit);
                if item == unit {
                    return Some(Pos::Cell(unit));
                }
                // Code in the text: where it is in the text.
                let t = self.engine.text_cell(item)?;
                let k = t.embeds.iter().position(|&e| e == unit)?;
                let (offset, _) = t.text.match_indices(sw_graph::text::EMBED).nth(k)?;
                Some(Pos::Text { node: item, at: sw_graph::text::At::new(offset, 0) })
            }
        }
    }

    /// The link target of the main cursor's place (`notes@2.14`).
    fn here(&self) -> Option<sw_core::docs::Target> {
        use sw_core::docs::{Location, Target};
        let cell_loc = |cell: CellId| -> Option<Location> {
            let item = self.engine.item_of_unit(cell);
            let index = self.engine.cell_index(item)?;
            if item == cell {
                return Some(Location::Cell(index, None));
            }
            let t = self.engine.text_cell(item)?;
            let k = t.embeds.iter().position(|&e| e == cell)?;
            let (offset, _) = t.text.match_indices(sw_graph::text::EMBED).nth(k)?;
            Some(Location::Cell(index, Some(t.text[..offset].chars().count())))
        };
        let loc = match self.cursor()? {
            Pos::Before { node, offset } => {
                let t = self.engine.text_cell(node)?;
                Location::Cell(self.engine.cell_index(node)?, Some(t.text[..offset.min(t.text.len())].chars().count()))
            }
            Pos::Text { node, at } => {
                let t = self.engine.text_cell(node)?;
                Location::Cell(self.engine.cell_index(node)?, Some(t.text[..at.offset.min(t.text.len())].chars().count()))
            }
            Pos::Cell(c) => cell_loc(c)?,
            Pos::Slot(_) | Pos::Token(_) | Pos::Source(_) => {
                let cell = self.structure.as_ref().map(|s| s.cell).or(self.source.as_ref().map(|s| s.cell))?;
                cell_loc(cell)?
            }
            Pos::Gap(Some(c)) => Location::Cell(self.engine.cell_index(c)? + 1, None),
            Pos::Gap(None) | Pos::Prose { .. } => Location::Start,
        };
        Some(Target { doc: Some(self.short_name()), loc })
    }

    /// Makes the main selection's text a link to `target`; without a
    /// selection, inserts the target as a link to itself.
    fn make_link(&mut self, target: &str) -> bool {
        let Some(sel) = self.selections.get(self.primary).copied() else { return false };
        let (Pos::Text { node, at: a }, Pos::Text { node: n2, at: b }) = (sel.anchor, sel.head) else {
            self.status = "a link is made of text".into();
            return false;
        };
        if node != n2 {
            return false;
        }
        let (mut start, mut end) = (a.offset.min(b.offset), a.offset.max(b.offset));
        if start == end {
            let Some(after) = self.text_insert(node, b, target) else { return false };
            (start, end) = (b.offset, after.offset);
        }
        let kind = sw_graph::Markup::Link(sw_graph::LinkTarget::new(target));
        let mut done = false;
        self.edit_text(node, |t| {
            done = t.wrap(start, end, kind);
            sw_graph::text::Shift::None
        });
        if !done {
            self.status = "a link is text of one line, in no other link".into();
        }
        self.refresh();
        self.normalize();
        done
    }

    /// Checks or unchecks the checklist item at a place of the text (the
    /// main cursor's, when `None`).
    fn toggle_check(&mut self, at: Option<Pos>) -> bool {
        let (node, offset) = match at.or(self.cursor()) {
            Some(Pos::Text { node, at }) => (node, at.offset),
            Some(Pos::Before { node, offset }) => (node, offset),
            _ => return false,
        };
        let Some(t) = self.engine.text_cell(node) else { return false };
        let Some(i) = t.line_mark(offset.min(t.text.len())) else { return false };
        let sw_graph::Markup::Check { indent, done } = t.marks[i].kind else { return false };
        let start = t.marks[i].start;
        self.edit_text(node, |t| {
            t.set_line(start, sw_graph::Markup::Check { indent, done: !done });
            sw_graph::text::Shift::None
        });
        self.refresh();
        true
    }

    /// Copies the link target of the main cursor's place (`notes@2.14`).
    fn link_here(&mut self) -> bool {
        let Some(target) = self.here() else { return false };
        self.clipboard = target.to_string();
        self.copied = true;
        self.status = format!("copied a link to {target}");
        true
    }

    /// Edits the line asked for by a prompt, when the action is one that
    /// edits text: `None` for the others.
    fn prompt_edit(&mut self, action: &Action) -> Option<bool> {
        let p = self.prompt.as_mut()?;
        let prev = |s: &str, i: usize| s[..i].char_indices().next_back().map(|(j, _)| j);
        let next = |s: &str, i: usize| s[i..].chars().next().map(|c| i + c.len_utf8());
        match action {
            Action::Insert(t) if !t.contains('\n') => {
                p.text.insert_str(p.cursor, t);
                p.cursor += t.len();
            }
            Action::Paste => {
                let t = self.clipboard.replace('\n', " ");
                let p = self.prompt.as_mut()?;
                p.text.insert_str(p.cursor, &t);
                p.cursor += t.len();
            }
            Action::DeleteBackward => match prev(&p.text, p.cursor) {
                Some(j) => {
                    p.text.replace_range(j..p.cursor, "");
                    p.cursor = j;
                }
                None => return Some(false),
            },
            Action::DeleteForward => match next(&p.text, p.cursor) {
                Some(j) => p.text.replace_range(p.cursor..j, ""),
                None => return Some(false),
            },
            Action::Move(m) => {
                p.cursor = match m {
                    Motion::Left => prev(&p.text, p.cursor).unwrap_or(0),
                    Motion::Right => next(&p.text, p.cursor).unwrap_or(p.text.len()),
                    Motion::LineStart | Motion::DocStart => 0,
                    Motion::LineEnd | Motion::DocEnd => p.text.len(),
                    _ => return None,
                }
            }
            _ => return None,
        }
        Some(true)
    }

    /// Leaves this document for the one it was visited from, or quits from
    /// the first one. Unsaved changes of the document left are dropped.
    fn go_back(&mut self, layout: &dyn Layout) {
        // Back from a jump inside this document first.
        if let Some((selections, primary)) = self.jumps.pop() {
            match selections.get(primary).map(|s| s.head) {
                Some(p) => {
                    self.motion(Motion::To(p), MotionKind::Move, layout);
                    if self.cursor() == Some(p) {
                        self.selections = selections;
                        self.primary = primary;
                        self.normalize();
                    }
                }
                None => {
                    self.selections.clear();
                    self.settle(true);
                }
            }
            return;
        }
        let Some(parent) = self.parent.take() else {
            self.quit = true;
            return;
        };
        self.engine.end_group();
        let mut parent = *parent;
        std::mem::swap(&mut parent.messages, &mut self.messages);
        let left = self.short_name();
        *self = parent;
        self.status = format!("back from {left}");
        // The document left may have been saved: what uses it follows.
        if self.engine.files_changed() {
            self.refresh();
        }
    }

    /// Gives the document another name: it is saved there from now on, and
    /// its relative names are found next to it.
    fn rename(&mut self, name: &Path) {
        use sw_core::docs::{in_docs_dir, short_name};
        let old = self.name.clone();
        if old.as_deref().is_some_and(|o| short_name(o) == "first") {
            self.status = "the first document keeps its name".into();
            return;
        }
        if self.is_this(name) {
            return;
        }
        if sw_core::files::exists(name) {
            self.status = format!("cannot rename: {} already exists", short_name(name));
            return;
        }
        self.name = Some(name.to_path_buf());
        self.engine.set_base_dir(sw_core::files::dir_of(name));
        self.refresh();
        // Saved under its new name; its file in ~/sw under the old one goes.
        self.save();
        if !self.status.starts_with("saved") {
            return;
        }
        if let Some(old) = old.filter(|o| in_docs_dir(o) && in_docs_dir(name) && sw_core::files::exists(o))
            && let Err(e) = sw_core::files::remove(&old)
        {
            self.status = format!("cannot remove {}: {e}", old.display());
            return;
        }
        self.status = format!("renamed to {}", short_name(name));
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
        let path = path.clone();
        let body = self.engine.body();
        let now = sw_core::docs::now();
        if self.engine.meta("creation").is_none() {
            self.engine.set_meta("creation", &now);
        }
        let changed = body != self.saved;
        let old = self.engine.meta("modification").map(str::to_string);
        if changed {
            self.engine.set_meta("modification", &now);
        }
        self.status = match sw_core::files::write(&path, self.engine.source().as_bytes()) {
            Ok(()) => {
                self.saved = body;
                format!("saved {}", sw_core::docs::short_name(&path))
            }
            Err(e) => {
                match old {
                    Some(t) => self.engine.set_meta("modification", &t),
                    None if changed => self.engine.remove_meta("modification"),
                    None => {}
                }
                format!("cannot save {}: {e}", path.display())
            }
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
    /// it comes: what reads the file follows it.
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

/// The word at the end of `text`: a name (letters, digits, `_`, `.`) or an
/// operator; empty after a space.
fn last_word(text: &str) -> &str {
    let name = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
    let op = |c: char| "+-*/%=<>!&|^~".contains(c);
    let Some(last) = text.chars().next_back() else { return "" };
    let class: &dyn Fn(char) -> bool = if name(last) {
        &name
    } else if op(last) {
        &op
    } else {
        return "";
    };
    let start = text.char_indices().rev().take_while(|(_, c)| class(*c)).last().map_or(text.len(), |(i, _)| i);
    &text[start..]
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
