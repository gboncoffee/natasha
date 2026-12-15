//! Editor state and the execution of editing actions.
//!
//! The editor is the *kernel* of editing: it keeps the selections (several
//! cursors, each possibly selecting text), keeps them valid across edits and
//! undo, and runs the actions keys and clicks are bound to (see `keys`).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use natasha_doc::docs::{self, Location, Target};
use natasha_doc::editorconfig::{Charset, EndOfLine};
use natasha_doc::files::Kind;
use natasha_doc::semantics::{self, LineIndex};
use natasha_doc::text::{Anchor, At, Mark, RichText};
use natasha_doc::{Document, Markup, Name, files, format, site, tags, tangle};
use natasha_syntax::Lang;

use crate::action::{Action, FindMode, Motion, PromptKind};
use crate::fuzzy::{self, Match};
use crate::view::{BlockKind, Pos, View, build, revealed_marks};

mod code;
mod directory;
mod disk;
mod find;
mod fold;
mod line;
mod menu;
mod results;
mod rhyme;
mod shell;
mod structure;
mod text;

pub use directory::{Listing, Row};
pub use find::Find;
pub use line::LineEdit;
pub use menu::{Menu, MenuItem};
use line::Edited;

/// A line of text asked for (`prompt`), with what it can
/// be completed to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub kind: PromptKind,
    pub text: String,
    /// The cursor in `text` (a byte offset).
    pub cursor: usize,
    /// Where the selection in `text` started, when some of it is selected.
    pub anchor: Option<usize>,
    /// What the text could be, as typed so far (fuzzily), best first.
    pub matches: Vec<Match>,
    /// Index of the selected match, the answer (`None`: the text as typed
    /// is; see `Prompt::chooses_best`).
    pub selected: Option<usize>,
    /// The names of the documents (but this one), the last changed first.
    names: Vec<String>,
    /// The texts of their first titles, by name, shown and matched with them.
    titles: std::collections::HashMap<String, String>,
}

impl Prompt {
    pub fn question(&self) -> &'static str {
        self.kind.question()
    }

    /// The path being typed, completed a directory at a time (see
    /// `docs::path_entries`): the whole line, asked for a path or a
    /// directory; asked for a document, a new name or a target, when it is
    /// one (`/…`, `~/…`, `./…`, `../…`, before any `#` or `@` of a target).
    pub fn path_typed(&self) -> Option<&str> {
        let t = self.text.as_str();
        let path = ["/", "~", "./", "../"].iter().any(|p| t.starts_with(p));
        match self.kind {
            PromptKind::Image | PromptKind::Tangle | PromptKind::DefaultTangle | PromptKind::TangleDir | PromptKind::RunIn | PromptKind::Export => Some(t),
            PromptKind::Open | PromptKind::Rename if path => Some(t),
            PromptKind::LinkTo if path && !t.contains(['#', '@']) => Some(t),
            _ => None,
        }
    }

    /// Whether the best match is chosen as the line is typed (see
    /// `PromptKind::chooses_best`): not once a path is typed (see
    /// `path_typed`), which any text can be (a directory to list, as
    /// typed: `~/src/`).
    pub fn chooses_best(&self) -> bool {
        self.kind.chooses_best() && self.path_typed().is_none()
    }

    /// The selected match, if any.
    pub fn choice(&self) -> Option<&str> {
        self.selected.and_then(|i| self.matches.get(i)).map(|m| m.text.as_str())
    }
}

/// Languages offered for blocks of code (besides those of the document).
const LANGUAGES: &[&str] = &[
    "sh", "bash", "c", "cpp", "css", "diff", "go", "haskell", "html", "java", "javascript", "json", "lua", "markdown", "python",
    "ruby", "rust", "sql", "systemverilog", "text", "toml", "typescript", "yaml",
];

/// What the file of an editor holds, as it was opened (see `files::Kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opened {
    /// A document of Natasha.
    Document,
    /// A file of text: one block of code, which it never leaves.
    Text(TextFile),
    /// A picture: shown, not edited.
    Image,
    /// A directory: listed (see `directory`).
    Directory,
}

/// How a file of text was written, to be written so again, and the line of
/// code each of its lines is (in the language of its extension).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TextFile {
    /// Its lines end with `\r\n`.
    crlf: bool,
    /// It starts with a byte order mark.
    bom: bool,
    /// Its last line ends with a line break.
    final_newline: bool,
    line: Markup,
}

/// The whole document open as its markup, edited as text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceView {
    pub buffer: String,
    /// Why the buffer does not read as a document (the document keeps its
    /// last valid version).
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

/// Formatting started by its name after a backslash (`\bold`, then `Tab`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Expansion {
    pub name: &'static str,
    /// What it makes: `bold`, `italic`, `link`, `image`, `code`, `block`,
    /// `verse`, `quote`, `anchor`, `heading1`…`heading6`, `bullet`,
    /// `numbered` or `check`; of a template of code, what it is (`if cond
    /// { … }`).
    pub kind: &'static str,
    /// It is a template of code, started by its name with no backslash
    /// (see `natasha_syntax::templates`).
    pub code: bool,
}

pub const EXPANSIONS: &[Expansion] = &[
    Expansion { name: "bold", kind: "bold", code: false },
    Expansion { name: "italic", kind: "italic", code: false },
    Expansion { name: "link", kind: "link", code: false },
    Expansion { name: "image", kind: "image", code: false },
    Expansion { name: "code", kind: "code", code: false },
    Expansion { name: "block", kind: "block", code: false },
    Expansion { name: "verse", kind: "verse", code: false },
    Expansion { name: "quote", kind: "quote", code: false },
    Expansion { name: "anchor", kind: "anchor", code: false },
    Expansion { name: "tag", kind: "tag", code: false },
    Expansion { name: "title", kind: "heading1", code: false },
    Expansion { name: "h1", kind: "heading1", code: false },
    Expansion { name: "h2", kind: "heading2", code: false },
    Expansion { name: "h3", kind: "heading3", code: false },
    Expansion { name: "h4", kind: "heading4", code: false },
    Expansion { name: "h5", kind: "heading5", code: false },
    Expansion { name: "h6", kind: "heading6", code: false },
    Expansion { name: "item", kind: "bullet", code: false },
    Expansion { name: "numbered", kind: "numbered", code: false },
    Expansion { name: "check", kind: "check", code: false },
];

/// An edit of the text, undone and redone as one step.
#[derive(Clone, Debug)]
struct Change {
    /// Bytes `start..start + old.len()` became `new`.
    start: usize,
    old: String,
    new: String,
    old_marks: Vec<Mark>,
    new_marks: Vec<Mark>,
    old_anchors: Vec<Anchor>,
    new_anchors: Vec<Anchor>,
    /// The selections before and after it, with the main one.
    before: (Vec<Selection>, usize),
    after: (Vec<Selection>, usize),
    /// The holes of templates before and after it.
    holes_before: Vec<structure::Hole>,
    holes_after: Vec<structure::Hole>,
}

/// What changed from one text to another, when anything did.
fn diff(a: &RichText, b: &RichText) -> Option<(usize, String, String)> {
    if a == b {
        return None;
    }
    let (x, y) = (a.text.as_bytes(), b.text.as_bytes());
    let mut p = x.iter().zip(y).take_while(|(c, d)| c == d).count();
    while !a.text.is_char_boundary(p) || !b.text.is_char_boundary(p) {
        p -= 1;
    }
    let max = x.len().min(y.len()) - p;
    let mut s = x.iter().rev().zip(y.iter().rev()).take(max).take_while(|(c, d)| c == d).count();
    while !a.text.is_char_boundary(x.len() - s) || !b.text.is_char_boundary(y.len() - s) {
        s -= 1;
    }
    Some((p, a.text[p..x.len() - s].to_string(), b.text[p..y.len() - s].to_string()))
}

/// The text and the selections before the action (or the typing) being done.
struct Group {
    base: RichText,
    selections: Vec<Selection>,
    primary: usize,
    holes: Vec<structure::Hole>,
    /// It is typing: more typing joins it.
    typing: bool,
}

pub struct Editor {
    pub doc: Document,
    selections: Vec<Selection>,
    /// Index of the main selection (the one scrolling follows).
    primary: usize,
    pub source: Option<SourceView>,
    /// The source buffer changed during the current action.
    source_dirty: bool,
    /// Index of the selected suggestion (see [`Editor::suggestions`]).
    suggestion: usize,
    /// The document's name: the file it is saved to.
    pub name: Option<PathBuf>,
    pub status: String,
    pub quit: bool,
    view: Rc<View>,
    /// The document this one was visited from, kept as it was: `return()`
    /// goes back to it.
    parent: Option<Box<Editor>>,
    /// Text copied or cut; the host keeps it in sync with the system's
    /// clipboard (see `copied`).
    pub clipboard: String,
    /// Set when text was copied: the host puts the clipboard on the system's.
    pub copied: bool,
    /// A URL a link was followed to: the host opens it (in a browser).
    pub open_url: Option<String>,
    /// Marks whose markers are shown (the cursors are on them).
    reveal: Vec<usize>,
    /// The line asked for, while it is.
    pub prompt: Option<Prompt>,
    /// Where the cursors were before each jump inside this document:
    /// `return()` goes back to them first.
    jumps: Vec<(Vec<Selection>, usize)>,
    /// The document's text when it was opened or last saved: saving it
    /// changed updates its `modification` time. Set with `set_saved`.
    saved: String,
    /// The document as it was when told whether it changed since saved,
    /// and what was told: told again once it is another (or saved).
    modified_seen: RefCell<Option<(Document, bool)>>,
    undo: Vec<Change>,
    redo: Vec<Change>,
    group: Option<Group>,
    /// The panel of the outline and backlinks shows.
    pub panel: bool,
    /// The menu of what can be done where the pointer was right clicked
    /// (see `menu`): the host shows it there, and runs the action of the
    /// item chosen.
    pub menu: Option<Menu>,
    /// The block of shell running whose output this document is (see
    /// `shell`).
    live: Option<shell::Live>,
    /// The block of shell to run once the tangle directory asked for is
    /// answered (an offset of a line of it).
    pending_run: Option<usize>,
    /// The tasks listed while one to run is asked for (see `shell`).
    tasks: Vec<shell::Listed>,
    /// Documents to show in windows of their own (an entry of a directory
    /// opened in one, the output of a block of shell run): the host opens
    /// them, each with its editor, unless a window open shows the file
    /// already (see `stand_for`).
    pub windows: Vec<Editor>,
    /// Where its file was asked to show, when it was opened in a window of
    /// its own (see `open_window`): a window showing the file already goes
    /// there in its place (see `stand_for`).
    asked_at: Option<Location>,
    /// What was found of the blocks of code (their highlights, their
    /// `.editorconfig`), kept from one view to the next.
    code: code::CodeCache,
    /// The selections are on nodes of code (see `structure`): the arrows
    /// go through its tree.
    on_nodes: bool,
    /// The action being run keeps the selections on nodes.
    nodes_kept: bool,
    /// The holes of the templates expanded, to fill (see `structure`).
    holes: Vec<structure::Hole>,
    /// What its file holds: a document, text or a picture.
    opened: Opened,
    /// A file followed to that is neither a document, text nor a picture:
    /// the host opens it with the program the system has for it
    /// (`files::open_externally`).
    pub open_file: Option<PathBuf>,
    /// The directory listed, when it is one.
    listing: Option<Box<Listing>>,
    /// Hidden entries show in directories listed.
    show_hidden: bool,
    /// Entries being copied, moved or deleted, apart from the window.
    job: Option<directory::Job>,
    /// The find bar (see `find`), once shown.
    pub find: Option<Find>,
    /// What a search in files found, when it shows it (see `results`).
    results: Option<Box<results::Results>>,
    /// The search in files running, apart from the window.
    searching: Option<results::Searching>,
    /// The rhymes being found, apart from the window (see `rhyme`).
    rhyming: Option<rhyme::Rhyming>,
    /// The sections offered to go to (see `PromptKind::Section`): what each
    /// is offered as, and its target (`#next-steps`).
    sections: Vec<(String, String)>,
    /// Its file as it was read or written last (see `disk`).
    disk: Option<files::Stamp>,
    /// When its file was last looked at.
    disk_checked: Option<std::time::Instant>,
}

/// A place typed to go to: a line (`12`, `12.5`, `@12`) or an anchor
/// (`#ideas`), as a target of this document (`@12`, `#ideas`).
fn place_typed(text: &str) -> Option<String> {
    let t = text.trim();
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let line = |s: &str| match s.split_once('.') {
        Some((l, c)) => digits(l) && digits(c),
        None => digits(s),
    };
    if let Some(rest) = t.strip_prefix('@') {
        return line(rest).then(|| t.to_string());
    }
    if t.len() > 1 && t.starts_with('#') {
        return Some(t.to_string());
    }
    line(t).then(|| format!("@{t}"))
}

/// What word motions cross between two places at the same spot.
const ZERO_WIDTH: char = '\u{200B}';

fn prev_boundary(s: &str, i: usize) -> Option<usize> {
    s[..i].char_indices().next_back().map(|(j, _)| j)
}

fn next_boundary(s: &str, i: usize) -> Option<usize> {
    s[i..].chars().next().map(|c| i + c.len_utf8())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MotionKind {
    Move,
    Extend,
    Add,
}

impl Editor {
    pub fn new(doc: Document, name: Option<PathBuf>) -> Editor {
        Editor::opened_as(doc, name, Opened::Document)
    }

    /// An editor of what a file holds, opened as it is.
    fn opened_as(doc: Document, name: Option<PathBuf>, opened: Opened) -> Editor {
        let mut e = Editor {
            doc,
            selections: vec![],
            primary: 0,
            source: None,
            source_dirty: false,
            suggestion: 0,
            name,
            status: String::new(),
            quit: false,
            view: Rc::default(),
            parent: None,
            clipboard: String::new(),
            copied: false,
            open_url: None,
            reveal: vec![],
            prompt: None,
            jumps: vec![],
            saved: String::new(),
            modified_seen: RefCell::new(None),
            undo: vec![],
            redo: vec![],
            group: None,
            panel: false,
            menu: None,
            live: None,
            pending_run: None,
            tasks: vec![],
            windows: vec![],
            asked_at: None,
            code: Default::default(),
            on_nodes: false,
            nodes_kept: false,
            holes: vec![],
            opened,
            open_file: None,
            listing: None,
            show_hidden: false,
            job: None,
            find: None,
            results: None,
            searching: None,
            rhyming: None,
            sections: vec![],
            disk: None,
            disk_checked: None,
        };
        if matches!(opened, Opened::Document | Opened::Text(_)) {
            e.disk = e.name.as_deref().and_then(files::Stamp::of);
        }
        e.set_saved(e.content());
        // No cursor until one is placed (a click, a key); but an empty
        // document (or file of text) has nothing to click: it can be typed
        // into at once. A picture has no text.
        let empty = match opened {
            Opened::Document => e.doc.text.text.is_empty() && e.doc.text.marks.is_empty(),
            Opened::Text(_) => e.doc.text.text.is_empty(),
            Opened::Image | Opened::Directory => false,
        };
        if empty {
            e.selections = vec![Selection::caret(Pos::Text(At::default()))];
        }
        e.refresh();
        e
    }

    /// A document from its source, without a file (for tests).
    pub fn from_source(src: &str) -> Result<Editor, String> {
        Ok(Editor::new(Document::parse(src).map_err(|e| e.to_string())?, None))
    }

    /// Opens a file as what it holds (see `files::Kind`): a document, a
    /// file of text (one block of code), a picture or a directory (listed).
    /// A document or a file of text that does not exist yet is a new,
    /// empty one. A file of anything else is not opened.
    pub fn open_or_new(path: &Path) -> Result<Editor, String> {
        let name = Some(path.to_path_buf());
        match files::kind(path) {
            Kind::Document => {
                let doc = if files::exists(path) {
                    Document::open(path)?
                } else {
                    let mut d = Document::default();
                    d.set_meta("creation", &docs::now());
                    d
                };
                Ok(Editor::new(doc, name))
            }
            Kind::Text => Editor::open_text(path),
            Kind::Image if files::exists(path) => Ok(Editor::opened_as(Document::default(), name, Opened::Image)),
            Kind::Image => Err("no such picture".into()),
            Kind::Directory => Ok(Editor::open_directory_at(path)),
            Kind::Other => Err("it is neither text nor a picture".into()),
        }
    }

    /// Opens a file of text (a new, empty one when it does not exist): its
    /// lines are one block of code, in the language of its extension.
    fn open_text(path: &Path) -> Result<Editor, String> {
        let mut file = TextFile { crlf: false, bom: false, final_newline: true, line: Markup::Pre { lang: Name::new(""), tangle: Name::new(""), tags: Name::new("") } };
        let mut text = String::new();
        if files::exists(path) {
            text = files::read_text(path)?;
            file.bom = text.starts_with('\u{FEFF}');
            if file.bom {
                text.remove(0);
            }
            file.crlf = text.contains("\r\n");
            if file.crlf {
                text = text.replace("\r\n", "\n");
            }
            file.final_newline = text.ends_with('\n');
            if file.final_newline {
                text.pop();
            }
        }
        let lang = Lang::from_path(path).map_or("", Lang::name);
        file.line = Markup::Pre { lang: Name::new(lang), tangle: Name::new(""), tags: Name::new("") };
        let doc = Document { meta: Default::default(), text: RichText::code(text, file.line) };
        Ok(Editor::opened_as(doc, Some(path.to_path_buf()), Opened::Text(file)))
    }

    /// Whether it edits a file of text (one block of code), not a document.
    pub fn is_text_file(&self) -> bool {
        matches!(self.opened, Opened::Text(_))
    }

    /// The file of the picture it shows, when it shows one (it has no text).
    pub fn image(&self) -> Option<&Path> {
        self.name.as_deref().filter(|_| self.opened == Opened::Image)
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    /// The view, shared: the same one (`Rc::ptr_eq`) until it is computed
    /// again, after anything changed it (the text, the cursors, what
    /// shows); what draws it can keep what it made of it till then.
    pub fn shared_view(&self) -> Rc<View> {
        self.view.clone()
    }

    /// Recomputes the view (and which markers show).
    fn refresh(&mut self) {
        self.prune_holes();
        let positions: Vec<Pos> = self.selections.iter().flat_map(|s| [s.head, s.anchor]).collect();
        self.reveal = revealed_marks(&self.doc.text, &positions);
        let cursors: Vec<usize> = positions
            .iter()
            .filter_map(|p| match p {
                Pos::Text(a) => Some(a.offset),
                _ => None,
            })
            .collect();
        let code = self.code_view();
        // A file of text is its block of code: no place is out of it.
        let gaps = !self.is_text_file();
        self.view = Rc::new(build(&self.doc.text, self.source.as_ref(), &self.reveal, &cursors, &code, gaps));
        self.refind();
    }

    /// The directory of the document, where the names of its links are
    /// found (`~/nat`, for a document without a file).
    pub fn base_dir(&self) -> PathBuf {
        if let Some(l) = &self.listing {
            return l.dir.clone();
        }
        self.name.as_deref().and_then(files::dir_of).unwrap_or_else(docs::docs_dir)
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

    /// The selected text of every selection, one per line.
    pub fn selected_text(&self) -> String {
        let mut parts = vec![];
        for s in &self.selections {
            let (lo, hi) = self.ordered(*s);
            let text = match (self.offset_of(lo), self.offset_of(hi)) {
                (Some(a), Some(b)) if a < b => match lo {
                    Pos::Source(_) => self.source.as_ref().map_or(String::new(), |src| src.buffer[a..b].to_string()),
                    _ => self.doc.text.text[a..b].to_string(),
                },
                _ => continue,
            };
            parts.push(text);
        }
        parts.join("\n")
    }

    /// The byte offset of a position in its text.
    fn offset_of(&self, p: Pos) -> Option<usize> {
        match p {
            Pos::Text(a) => Some(a.offset),
            Pos::Before(o) | Pos::After(o) | Pos::Source(o) => Some(o),
        }
    }

    /// Expansions offered for `\word` typed at the main cursor; an exact
    /// match comes first. In code, the template whose name is the word
    /// typed before the cursor.
    pub fn suggestions(&self) -> Vec<Expansion> {
        if let Some((t, _)) = self.code_template() {
            return vec![Expansion { name: t.name, kind: t.doc, code: true }];
        }
        let Some(word) = self.typed_word() else { return vec![] };
        let mut out: Vec<Expansion> = EXPANSIONS.iter().copied().filter(|e| self.applies(e)).collect();
        out.sort_by_key(|e| e.name != word);
        out
    }

    /// Index of the selected suggestion in [`Editor::suggestions`].
    pub fn suggestion_index(&self) -> usize {
        self.suggestion
    }

    /// The word typed after a backslash at the main cursor, in text (not code).
    fn typed_word(&self) -> Option<String> {
        let sel = self.selections.get(self.primary)?;
        let Pos::Text(at) = sel.head else { return None };
        if !sel.is_empty() || self.doc.text.in_code(at) {
            return None;
        }
        let before = self.doc.text.text.get(..at.offset)?;
        let bs = before.rfind('\\')?;
        let word = &before[bs + 1..];
        word.chars().all(|c| c.is_alphanumeric() || c == '_').then(|| word.to_string())
    }

    /// Order of a position in the document (index of its stop).
    fn order(&self, p: Pos) -> Option<usize> {
        self.view.locate(p)
    }

    /// The document's name, as links name it (a directory's, with a `/`).
    pub fn short_name(&self) -> String {
        if let Some(r) = &self.results {
            return format!("search {}", r.query.describe());
        }
        let name = self.name.as_deref().map_or("(no file)".into(), docs::short_name);
        if self.listing.is_some() && !name.ends_with('/') { format!("{name}/") } else { name }
    }

    /// How many documents were visited to reach this one.
    pub fn depth(&self) -> usize {
        self.parent.as_ref().map_or(0, |p| 1 + p.depth())
    }

    /// Whether the document changed since it was opened or saved.
    pub fn modified(&self) -> bool {
        // What a search found changed only in the lines it found.
        if self.results.is_some() {
            return self.results_changed();
        }
        // Writing the document out takes long (comparing it, not): once
        // for each document it is.
        if let Some((doc, modified)) = &*self.modified_seen.borrow()
            && *doc == self.doc
        {
            return *modified;
        }
        let modified = self.content() != self.saved;
        *self.modified_seen.borrow_mut() = Some((self.doc.clone(), modified));
        modified
    }

    /// Takes `content` as the document as it was saved last.
    fn set_saved(&mut self, content: String) {
        self.saved = content;
        *self.modified_seen.get_mut() = None;
    }

    /// Sets a metadata of the document (empty: removes it).
    fn set_meta(&mut self, key: &str, value: &str) {
        if value.is_empty() {
            self.doc.remove_meta(key);
        } else {
            self.doc.set_meta(key, value);
        }
    }

    /// What the document says, to tell whether it changed: its text and its
    /// metadata, but for the times it was created and changed.
    fn content(&self) -> String {
        if self.opened != Opened::Document {
            return self.doc.text.text.clone();
        }
        let meta: format::Metadata = self.doc.meta.iter().filter(|(k, _)| k != "creation" && k != "modification").cloned().collect();
        format!("{}{}", format::print_metadata(&meta), self.doc.body())
    }

    // ------------------------------------------------------------- input

    /// Delivers a key press: runs what it is bound to. Returns whether it is bound.
    pub fn key(&mut self, name: &str, layout: &dyn Layout) -> bool {
        // A field of the find bar takes some keys first.
        if let Some(f) = self.find.as_ref().filter(|_| self.find_focused() && self.prompt.is_none())
            && let Some(a) = crate::keys::find_binding(name, f.focus.expect("focused"), f.mode)
        {
            self.run(&a, layout);
            return true;
        }
        match crate::keys::binding(name) {
            Some(a) => {
                self.run(&a, layout);
                true
            }
            None => false,
        }
    }

    /// The position for character `display` of `block`.
    fn pos_at(&self, block: usize, display: usize) -> Option<Pos> {
        Some(self.view.stops[self.view.nearest(block, display)?].pos)
    }

    /// Delivers a click on character `display` of `block`. `button` is named
    /// like keys (`"Left"`, `"Shift+Left"`, `"Right"`…) and `count` is 2 or 3
    /// for double and triple clicks. A click places the cursor (on a link,
    /// follows it; on a checklist item's box, checks it), a double click
    /// selects the word and a triple click the line; Shift+click selects up
    /// to it, Alt+click adds a cursor. A right click shows the menu of what
    /// can be done there (see `menu`).
    pub fn pointer(&mut self, button: &str, count: u32, block: usize, display: usize, layout: &dyn Layout) -> bool {
        // The document has the keys again.
        self.unfocus_find();
        if button == "Right" {
            let at = self.place_clicked(block, display);
            return at.is_some() && self.right_click(at, layout);
        }
        if button == "Left"
            && count == 1
            && let Some(action) = self.view.button_at(block, display).cloned()
        {
            self.run(&action, layout);
            return true;
        }
        self.pointer_near(button, count, block, display, layout)
    }

    /// Delivers a click near character `display` of `block` but not on its
    /// text (in the space between blocks): as a click there, except that it
    /// presses no button (a link is not followed, a box not checked).
    pub fn pointer_near(&mut self, button: &str, count: u32, block: usize, display: usize, layout: &dyn Layout) -> bool {
        // The document has the keys again.
        self.unfocus_find();
        use Action::*;
        let Some(p) = self.pos_at(block, display) else { return false };
        let action = match (button, count) {
            ("Left", 2) => Seq(vec![Move(Motion::To(p)), Move(Motion::WordRight), Extend(Motion::WordLeft)]),
            ("Left", 3) => Seq(vec![Move(Motion::To(p)), Move(Motion::LineStart), Extend(Motion::LineEnd)]),
            ("Left", _) => Move(Motion::To(p)),
            ("Shift+Left", _) => Extend(Motion::To(p)),
            ("Alt+Left", _) => AddCursor(Motion::To(p)),
            ("Right", _) => return self.right_click(Some(p), layout),
            _ => return false,
        };
        self.run(&action, layout);
        true
    }

    /// Delivers a click on the picture of the `image`-th image of `block`
    /// (see `ViewBlock::images`): a right click is on the image (the menu
    /// of what can be done with it shows). Other clicks are not delivered.
    pub fn pointer_image(&mut self, button: &str, block: usize, image: usize, layout: &dyn Layout) -> bool {
        if button != "Right" {
            return false;
        }
        let at = self.image_place(block, image);
        at.is_some() && self.right_click(at, layout)
    }

    /// Delivers a click on the `i`-th match of the line asked for (see
    /// `Prompt::matches`): it answers with it, as `Enter` with it chosen.
    pub fn pointer_match(&mut self, button: &str, i: usize, layout: &dyn Layout) -> bool {
        let Some(p) = self.prompt.as_mut().filter(|p| button == "Left" && i < p.matches.len()) else { return false };
        p.selected = Some(i);
        self.run(&Action::Submit, layout);
        true
    }

    /// Delivers a click on character `index` of the text of the line asked
    /// for (its end, past it): its cursor goes there.
    pub fn pointer_prompt(&mut self, button: &str, index: usize) -> bool {
        let Some(p) = self.prompt.as_mut().filter(|_| button == "Left") else { return false };
        p.cursor = p.text.char_indices().nth(index).map_or(p.text.len(), |(o, _)| o);
        p.anchor = None;
        true
    }

    /// Chooses the match `steps` after the one chosen of the line asked for
    /// (before it, when negative), stopping at the first and the last: the
    /// wheel of the mouse turned over them (with none chosen, turned down,
    /// from the first). Whether the choice changed.
    pub fn scroll_matches(&mut self, steps: i32) -> bool {
        let Some(p) = self.prompt.as_mut().filter(|p| !p.matches.is_empty()) else { return false };
        let to = match p.selected {
            None if steps <= 0 => return false,
            None => steps as i64 - 1,
            Some(i) => i as i64 + steps as i64,
        };
        let to = Some(to.clamp(0, p.matches.len() as i64 - 1) as usize);
        std::mem::replace(&mut p.selected, to) != to
    }

    /// Delivers a click on the `i`-th suggestion offered at the main cursor
    /// (see `suggestions`): it is taken, as `Tab` takes the one selected.
    pub fn pointer_suggestion(&mut self, button: &str, i: usize, layout: &dyn Layout) -> bool {
        if button != "Left" || i >= self.suggestions().len() {
            return false;
        }
        self.suggestion = i;
        self.run(&Action::Expand, layout);
        true
    }

    /// Delivers a drag of the mouse with `button` held (named like clicks)
    /// from character `from` to `to`, each `(block, display)`: it selects.
    pub fn drag(&mut self, button: &str, from: (usize, usize), to: (usize, usize), layout: &dyn Layout) -> bool {
        // The document has the keys again.
        self.unfocus_find();
        let (Some(a), Some(b)) = (self.pos_at(from.0, from.1), self.pos_at(to.0, to.1)) else { return false };
        let action = match button {
            "Left" => Action::Seq(vec![Action::Move(Motion::To(a)), Action::Extend(Motion::To(b))]),
            "Shift+Left" => Action::Extend(Motion::To(b)),
            _ => return false,
        };
        self.run(&action, layout);
        true
    }

    /// Delivers a click past the end of the text (below it): as a click on
    /// its last place (after a block of code or a verse, when it ends with
    /// one). `button` is named like clicks.
    pub fn pointer_end(&mut self, button: &str, layout: &dyn Layout) -> bool {
        // The document has the keys again.
        self.unfocus_find();
        let Some(p) = self.view.stops.last().map(|s| s.pos) else { return false };
        let action = match button {
            "Left" => Action::Move(Motion::To(p)),
            "Shift+Left" => Action::Extend(Motion::To(p)),
            "Alt+Left" => Action::AddCursor(Motion::To(p)),
            "Right" => return self.right_click(Some(p), layout),
            _ => return false,
        };
        self.run(&action, layout);
        true
    }

    /// Delivers a click outside the document's text: it leaves no cursor
    /// (a right click shows the menu of what can be done with the document).
    pub fn pointer_outside(&mut self, button: &str, _count: u32, layout: &dyn Layout) -> bool {
        // The document has the keys again.
        self.unfocus_find();
        if button == "Right" {
            return self.right_click(None, layout);
        }
        if button != "Left" {
            return false;
        }
        self.run(&Action::NoCursor, layout);
        true
    }

    /// Runs an action; all its edits undo as one step (consecutive typing too).
    pub fn run(&mut self, action: &Action, layout: &dyn Layout) {
        let typing = matches!(action, Action::Insert(t) if !t.contains('\n')) && self.prompt.is_none() && !self.find_focused();
        let grouped = action.edits() && !matches!(action, Action::Undo | Action::Redo);
        if grouped {
            if !(typing && self.group.as_ref().is_some_and(|g| g.typing)) {
                self.close_group();
                self.group = Some(Group {
                    base: self.doc.text.clone(),
                    selections: self.selections.clone(),
                    primary: self.primary,
                    holes: self.holes.clone(),
                    typing,
                });
            }
        } else {
            self.close_group();
        }
        // The text before an edit, for its verses to be scanned as they are
        // typed (see `natasha_doc::verse::rescan`).
        let verses = self.doc.text.marks.iter().any(|m| m.is_line() && m.kind.is_verse());
        let unscanned = (grouped && verses && self.source.is_none() && !self.doc.manual_scansion()).then(|| self.doc.text.clone());
        self.nodes_kept = false;
        self.exec(action, layout);
        self.keep_code();
        if !self.nodes_kept {
            self.on_nodes = false;
        }
        if std::mem::take(&mut self.source_dirty) {
            self.reparse();
        }
        if let Some(before) = unscanned
            && self.source.is_none()
        {
            self.edit_text(|t| natasha_doc::verse::rescan(&before, t));
        }
        if action.edits() && self.source.is_none() {
            self.settle_verses();
        }
        if self.source.is_none() && !self.doc.read_only() {
            self.prune_empty_spans();
        }
        // No cursor where nothing shows (gone there by a link).
        self.reveal_cursors();
        if !typing {
            self.close_group();
        }
        self.refresh();
    }

    /// Ends the edits of an undo step: what changed is one step.
    fn close_group(&mut self) {
        let Some(g) = self.group.take() else { return };
        let Some((start, old, new)) = diff(&g.base, &self.doc.text) else { return };
        self.undo.push(Change {
            start,
            old,
            new,
            old_marks: g.base.marks,
            new_marks: self.doc.text.marks.clone(),
            old_anchors: g.base.anchors,
            new_anchors: self.doc.text.anchors.clone(),
            before: (g.selections, g.primary),
            after: (self.selections.clone(), self.primary),
            holes_before: g.holes,
            holes_after: self.holes.clone(),
        });
        self.redo.clear();
    }

    /// Undoes (or redoes) a step. False when there is none.
    fn undo(&mut self, redo: bool) -> bool {
        self.close_group();
        let Some(c) = (if redo { self.redo.pop() } else { self.undo.pop() }) else {
            self.status = format!("nothing to {}", if redo { "redo" } else { "undo" });
            return false;
        };
        let t = &mut self.doc.text;
        let (from, to, marks, anchors, sels, holes) = if redo {
            (&c.old, &c.new, &c.new_marks, &c.new_anchors, &c.after, &c.holes_after)
        } else {
            (&c.new, &c.old, &c.old_marks, &c.old_anchors, &c.before, &c.holes_before)
        };
        t.text.replace_range(c.start..c.start + from.len(), to);
        t.marks = marks.clone();
        t.anchors = anchors.clone();
        (self.selections, self.primary) = sels.clone();
        self.holes = holes.clone();
        if let Some(src) = &mut self.source {
            src.buffer = self.doc.source();
            src.error = None;
            let len = src.buffer.len();
            self.selections = vec![Selection::caret(Pos::Source(len))];
            self.primary = 0;
        }
        if redo {
            self.undo.push(c);
        } else {
            self.redo.push(c);
        }
        self.refresh();
        self.normalize();
        true
    }

    /// Runs an action; returns false when it did not apply (nothing to
    /// expand, nothing asked…), for [`Action::Either`].
    fn exec(&mut self, action: &Action, layout: &dyn Layout) -> bool {
        // A question of yes or no is answered by what is typed.
        if let Some(applied) = self.yes_no(action, layout) {
            return applied;
        }
        // While a line is asked for, editing actions edit it.
        if self.prompt.is_some()
            && let Some(applied) = self.prompt_edit(action)
        {
            return applied;
        }
        // While a field of the find bar is typed in, editing actions edit it.
        if let Some(applied) = self.find_edit(action) {
            return applied;
        }
        // In a directory listed, keys go through its entries.
        if let Some(applied) = self.directory_action(action, layout) {
            return applied;
        }
        // The output of a block of shell running is edited only where what
        // it reads is typed.
        if let Some(applied) = self.live_input(action) {
            return applied;
        }
        // What a search in files found is edited only in its lines, and
        // saved to their files.
        if let Some(applied) = self.results_input(action) {
            return applied;
        }
        // A document tagged read_only is not edited, but to untag it.
        if action.changes_document() && self.doc.read_only() && !matches!(action, Action::Tag(t) if t.trim() == tags::READ_ONLY) {
            self.status = format!("the document is read-only (untag it {} to edit it)", tags::READ_ONLY);
            return false;
        }
        // A picture is only shown, and a file of text only its code.
        if let Some(why) = self.refused(action) {
            self.status = why.into();
            return false;
        }
        match action {
            Action::Seq(xs) => xs.iter().for_each(|a| {
                self.exec(a, layout);
                self.refresh();
            }),
            Action::Either(a, b) => return self.exec(a, layout) || self.exec(b, layout),
            Action::Insert(t) => {
                self.unfold_for(action);
                self.type_text(t);
            }
            // Reaching into what is folded, it only unfolds it.
            Action::DeleteBackward | Action::DeleteForward if self.unfold_for(action) => {}
            Action::DeleteBackward | Action::DeleteForward => self.delete(*action == Action::DeleteBackward),
            Action::Move(m) => self.motion(*m, MotionKind::Move, layout),
            Action::Extend(m) => self.motion(*m, MotionKind::Extend, layout),
            Action::AddCursor(m) => self.motion(*m, MotionKind::Add, layout),
            Action::NoCursor => {
                self.selections.clear();
                self.primary = 0;
                self.settle();
            }
            Action::SingleCursor => {
                if let Some(s) = self.selections.get(self.primary).copied() {
                    self.selections = vec![s];
                    self.primary = 0;
                }
            }
            Action::Undo => return self.undo(false),
            Action::Redo => return self.undo(true),
            Action::Save => self.save(),
            Action::Quit => self.quit = true,
            // A URL is out of Natasha: the host opens it.
            Action::Goto(target) if docs::is_url(target) => {
                let url = target.trim().to_string();
                self.status = format!("opened {url}");
                self.open_url = Some(url);
                return true;
            }
            // Clicked: to another file, in a window of its own.
            Action::GotoInWindow(target) => {
                let elsewhere = match docs::resolve_target(target, Some(&self.base_dir())) {
                    Ok((Some(path), loc)) if !docs::is_url(target) && !self.is_this(&path) => Some((path, loc)),
                    _ => None,
                };
                return match elsewhere {
                    Some((path, loc)) => self.open_window(&path, &loc, layout),
                    None => self.exec(&Action::Goto(target.clone()), layout),
                };
            }
            Action::Goto(target) => match docs::resolve_target(target, Some(&self.base_dir())) {
                Ok((doc, loc)) => return self.goto(doc.as_deref(), &loc, layout),
                Err(e) => {
                    self.status = e;
                    return false;
                }
            },
            Action::Prompt(kind) => self.ask(*kind),
            Action::Submit | Action::SubmitTyped => {
                let Some(p) = self.prompt.take() else { return false };
                let place = place_typed(&p.text);
                // A question of yes or no is answered as chosen, however.
                let text = match p.choice() {
                    Some(c) if *action == Action::Submit || p.kind.is_yes_no() => c.to_string(),
                    _ => p.text,
                };
                let a = match p.kind {
                    PromptKind::Open => Action::OpenDocument(text),
                    PromptKind::Rename => Action::Rename(text),
                    PromptKind::LinkTo => Action::MakeLink(text),
                    PromptKind::Image => Action::MakeImage(text),
                    PromptKind::Language => Action::MakeBlock(text),
                    PromptKind::Anchor => Action::AddAnchor(text),
                    PromptKind::Tag => Action::Tag(text),
                    PromptKind::Tangle => Action::SetTangle(text),
                    PromptKind::DefaultLanguage => Action::SetDefaultLanguage(text),
                    PromptKind::DefaultTangle => Action::SetDefaultTangle(text),
                    PromptKind::TangleDir => Action::SetTangleDir(text),
                    PromptKind::RunIn => Action::RunIn(text),
                    PromptKind::Wrap => Action::Wrap(text),
                    PromptKind::Export => Action::Export(text),
                    PromptKind::DeleteDocument if text == "yes" => Action::DeleteDocument,
                    PromptKind::DeleteDocument => {
                        self.status = "not deleted".into();
                        return true;
                    }
                    PromptKind::NewDirectory => Action::NewDirectory(text),
                    PromptKind::NewFile => Action::NewFile(text),
                    PromptKind::DeleteFiles if text == "yes" => Action::DeleteFiles,
                    PromptKind::DeleteFiles => {
                        self.status = "not deleted".into();
                        return true;
                    }
                    PromptKind::Task => Action::RunTask(text),
                    PromptKind::Section => match place {
                        Some(place) => Action::Goto(place),
                        None => match self.sections.iter().find(|(label, _)| *label == text) {
                            Some((_, target)) => Action::Goto(target.clone()),
                            None => {
                                self.status = format!("no section {}", text.trim());
                                return true;
                            }
                        },
                    },
                    PromptKind::ShellCommand => Action::RunShellCommand(text),
                    PromptKind::Command => match crate::keys::command(&text) {
                        Some(a) => a,
                        None => {
                            self.status = format!("no command {}", text.trim());
                            return true;
                        }
                    },
                };
                // The line asked for is answered, whatever comes of it: the
                // key answering it does nothing else.
                self.exec(&a, layout);
                return true;
            }
            Action::Cancel => return self.prompt.take().is_some(),
            Action::NewDocument => self.visit(&docs::anonymous_name()),
            Action::OpenDocument(name) => {
                let name = name.trim();
                if name.is_empty() {
                    return false;
                }
                // As a link of the document names it: a name is one of ~/nat,
                // a relative path is next to the document.
                let path = docs::doc_path(name, Some(&self.base_dir()));
                return self.goto(Some(&path), &Location::Start, layout);
            }
            Action::Rename(name) => {
                let name = name.trim();
                if name.is_empty() {
                    return false;
                }
                let mut path = docs::doc_path(name, Some(&self.base_dir()));
                if path.extension().is_none() {
                    path.set_extension("nat");
                }
                self.rename(&path);
            }
            Action::DeleteDocument => return self.delete_document(),
            Action::MakeLink(target) => return self.make_link(target),
            Action::MakeImage(path) => return self.make_image(path),
            Action::MakeSpan(kind) => return self.make_span(*kind),
            Action::CopyText(text) => {
                self.clipboard = text.clone();
                self.copied = true;
                self.status = format!("copied {text}");
            }
            Action::MakeBlock(lang) => return self.make_block(lang),
            Action::AddAnchor(name) => return self.add_anchor(name),
            Action::LinkHere => return self.link_here(),
            Action::ToggleCheck(at) => return self.toggle_check(*at),
            Action::ToggleFold(at) => return self.toggle_fold(*at),
            Action::UnfoldAll => return self.unfold_all(),
            Action::TogglePanel => self.panel = !self.panel,
            Action::Tangle => return self.tangle(),
            Action::RunBlock(at) => return self.run_block(*at),
            Action::RunIn(dir) => return self.run_in(dir),
            Action::RunTask(label) => return self.run_task(label),
            Action::RunShellCommand(command) => return self.run_shell_command(command),
            Action::Interrupt => return self.interrupt(),
            Action::SendEof => return self.send_eof(),
            Action::Export(dir) => return self.export(dir),
            Action::Tag(tag) => return self.tag(tag),
            Action::SetTangle(target) => return self.set_tangle(target),
            Action::ToggleTangleOnSave => {
                let on = self.doc.meta(tangle::ON_SAVE) == Some("yes");
                if on {
                    self.doc.remove_meta(tangle::ON_SAVE);
                } else {
                    self.doc.set_meta(tangle::ON_SAVE, "yes");
                }
                self.status = if on { "saving no longer tangles" } else { "saving tangles too" }.into();
            }
            Action::SetDefaultLanguage(lang) => {
                let lang = lang.trim();
                self.status = match lang {
                    "" => "no default language".into(),
                    l => format!("the default language is {l}"),
                };
                self.set_meta(tangle::LANG, lang);
            }
            Action::SetDefaultTangle(file) => {
                let file = file.trim();
                self.status = match file {
                    "" | tangle::NO => "blocks of code are not tangled by default".into(),
                    f => format!("blocks of code are tangled to {f} by default"),
                };
                self.set_meta(tangle::TANGLE, if file == tangle::NO { "" } else { file });
            }
            Action::SetTangleDir(dir) => {
                let dir = dir.trim();
                self.status = match dir {
                    "" => "blocks of code are tangled next to the document".into(),
                    d => format!("blocks of code are tangled in {d}"),
                };
                self.set_meta(tangle::DIR, dir);
            }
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
                self.unfold_for(action);
                let t = self.clipboard.clone();
                self.insert(&t);
            }
            Action::Return => self.go_back(layout),
            Action::ToggleSource => {
                if self.source.is_some() {
                    self.close_source();
                } else {
                    self.open_source();
                }
            }
            Action::Expand => return self.expand(),
            Action::Indent => return self.indent(),
            Action::Dedent => return self.dedent(),
            Action::NextSuggestion | Action::PrevSuggestion => {
                let n = self.suggestions().len();
                if n == 0 {
                    return false;
                }
                self.suggestion = if *action == Action::NextSuggestion { (self.suggestion + 1) % n } else { (self.suggestion + n - 1) % n };
            }
            Action::Unwrap => return self.unwrap(),
            Action::SelectNode => return self.select_node(),
            Action::Node(m) => return self.node_motion(*m),
            Action::DeleteNode => return self.delete_node(),
            Action::AddSibling => return self.add_sibling(),
            Action::Raise => return self.raise(),
            Action::SwapNode(forward) => return self.swap_node(*forward),
            Action::Wrap(name) => return self.wrap(name),
            Action::NextHole | Action::PrevHole => return self.goto_hole(*action == Action::NextHole),
            Action::JoinSyllables => return self.join_syllables(),
            Action::ScanVerse => return self.scan_verses(),
            Action::ToggleAutoScansion => return self.toggle_auto_scansion(),
            Action::Rhymes => return self.rhymes(),
            Action::OpenDirectory => return self.open_directory(layout),
            Action::CopyPath => return self.copy_path(),
            // Only in a directory listed, which takes them first (see
            // `directory_action`).
            Action::OpenEntry
            | Action::OpenInWindow
            | Action::ToggleEntry(_)
            | Action::OpenWithSystem
            | Action::ToggleHidden
            | Action::NewDirectory(_)
            | Action::NewFile(_)
            | Action::Trash
            | Action::DeleteFiles => return false,
            Action::Find(_)
            | Action::FindNext
            | Action::FindPrevious
            | Action::ReplaceOne
            | Action::ReplaceAll
            | Action::SelectAllMatches
            | Action::ToggleFindOption(_)
            | Action::FocusFind(_)
            | Action::CloseFind
            | Action::SearchFiles(_) => return self.find_action(action).unwrap_or(false),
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
                // Lines without stops are passed over.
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
            Motion::SyllableLeft | Motion::SyllableRight => {
                let Pos::Text(at) = p else { return None };
                let t = &self.doc.text;
                let o = match m {
                    Motion::SyllableLeft => natasha_doc::verse::prev_syllable(t, at.offset),
                    _ => natasha_doc::verse::next_syllable(t, at.offset),
                }?;
                // Past the markers there: before the stress, in the syllable.
                Some(Pos::Text(At::new(o, t.max_depth(o))))
            }
            Motion::ParagraphUp | Motion::ParagraphDown => {
                let i = here?;
                let starts = self.paragraph_starts();
                let to = if m == Motion::ParagraphUp {
                    starts.into_iter().rev().find(|&s| s < i).unwrap_or(0)
                } else {
                    starts.into_iter().find(|&s| s > i).unwrap_or(n.checked_sub(1)?)
                };
                stop(to)
            }
            Motion::To(p) => self.order(p).map(|_| p),
        }
    }

    /// Where the paragraphs start, as indices of stops, in order: the start
    /// of the text of each paragraph, title or list item with text (empty
    /// ones are passed over), and, in a block of code, a verse or the
    /// markup, of each line with text that is its first or follows an empty
    /// one (a stanza, a run of code, a paragraph of markup).
    fn paragraph_starts(&self) -> Vec<usize> {
        let stops = &self.view.stops;
        let mut out = vec![];
        let mut i = 0;
        while i < stops.len() {
            let b = stops[i].block;
            let end = i + stops[i..].iter().take_while(|s| s.block == b).count();
            let block = &self.view.blocks[b];
            let text: Vec<char> = block.text().chars().collect();
            let blank = |from: usize| text[from.min(text.len())..].iter().take_while(|c| **c != '\n').all(|c| c.is_whitespace());
            let first = |pred: &dyn Fn(&crate::view::Stop) -> bool| (i..end).find(|&k| pred(&stops[k]));
            match block.kind {
                BlockKind::Paragraph | BlockKind::Quote | BlockKind::Line(..) => {
                    // Past the place before a title or an item, and its marker.
                    if let Some(k) = first(&|s| matches!(s.pos, Pos::Text(_)))
                        && !blank(stops[k].display)
                    {
                        out.push(k);
                    }
                }
                BlockKind::Pre { .. } | BlockKind::Verse { .. } | BlockKind::Source => {
                    let mut after_blank = true;
                    let mut d = 0;
                    loop {
                        let is_blank = blank(d);
                        if !is_blank
                            && after_blank
                            && let Some(k) = first(&|s| s.display == d)
                        {
                            out.push(k);
                        }
                        after_blank = is_blank;
                        match text[d.min(text.len())..].iter().position(|c| *c == '\n') {
                            Some(j) => d += j + 1,
                            None => break,
                        }
                    }
                }
                BlockKind::Gap | BlockKind::Error => {}
            }
            i = end;
        }
        out
    }

    fn motion(&mut self, m: Motion, kind: MotionKind, layout: &dyn Layout) {
        match kind {
            // Without cursors, a motion starts one: where it leads from the
            // start of the document (from its end for Left and Up).
            MotionKind::Move | MotionKind::Extend if self.selections.is_empty() => {
                let n = self.view.stops.len();
                let at = match m {
                    Motion::Left | Motion::Up | Motion::ParagraphUp => n.checked_sub(1).and_then(|i| self.view.stops.get(i)),
                    _ => self.view.stops.first(),
                }
                .map(|s| s.pos);
                let to = match m {
                    Motion::Left | Motion::Right | Motion::Up | Motion::Down | Motion::ParagraphUp | Motion::ParagraphDown => at,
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
                    self.selections.push(Selection::caret(p));
                    self.primary = self.selections.len() - 1;
                }
            }
        }
        self.normalize();
        self.settle();
    }

    /// A selection's ends in document order.
    fn ordered(&self, s: Selection) -> (Pos, Pos) {
        match (self.order(s.anchor), self.order(s.head)) {
            (Some(a), Some(h)) if h < a => (s.head, s.anchor),
            _ => (s.anchor, s.head),
        }
    }

    /// Whether a position exists.
    fn valid(&self, p: Pos) -> bool {
        let t = &self.doc.text;
        let ok = match p {
            Pos::Source(o) => self.source.as_ref().is_some_and(|s| o <= s.buffer.len() && s.buffer.is_char_boundary(o)),
            Pos::Before(o) => t.marks.iter().any(|m| m.is_line() && m.start == o),
            // The end of the last line of a block of code or a verse.
            Pos::After(o) => {
                t.line_kind(o).is_some_and(natasha_doc::Markup::is_block)
                    && t.line_end(o) == o
                    && (o >= t.text.len() || t.line_kind(o + 1) != t.line_kind(o))
            }
            Pos::Text(at) => at.offset <= t.text.len() && t.text.is_char_boundary(at.offset),
        };
        ok && self.order(p).is_some()
    }

    /// Drops selections whose positions no longer exist and merges
    /// overlapping ones, keeping track of the main one.
    fn normalize(&mut self) {
        let primary = self.selections.get(self.primary).copied();
        let mut sels: Vec<(usize, usize, Selection)> = self
            .selections
            .iter()
            .filter(|s| self.valid(s.anchor) && self.valid(s.head))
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
        self.primary = if self.selections.is_empty() { 0 } else { new_primary.unwrap_or(self.selections.len() - 1) };
    }

    fn set_caret(&mut self, p: Pos) {
        self.selections = vec![Selection::caret(p)];
        self.primary = 0;
    }

    /// Without a cursor, nothing is being edited: an open source closes.
    fn settle(&mut self) {
        if self.selections.is_empty() && self.source.is_some() {
            self.finish_source();
        }
    }

    /// Applies `f` to every position of every selection.
    fn map(&mut self, f: impl Fn(Pos) -> Pos) {
        for s in &mut self.selections {
            s.anchor = f(s.anchor);
            s.head = f(s.head);
        }
    }

    // -------------------------------------------------------------- host

    /// Enters another document, file of text, picture or directory
    /// (listed; a document or a file of text that does not exist yet is a
    /// new, empty one); this one is kept as it is until `return()`. A file
    /// of anything else is opened by the host, with the program the system
    /// has for it (see `open_file`).
    fn visit(&mut self, path: &Path) {
        match files::kind(path) {
            Kind::Other => {
                self.status = format!("opened {} with xdg-open", docs::short_name(path));
                self.open_file = Some(path.to_path_buf());
                return;
            }
            _ => {}
        }
        match Editor::open_or_new(path) {
            Ok(child) => {
                self.enter(child);
                self.status = format!("visiting {}", docs::short_name(path));
            }
            Err(e) => self.status = format!("cannot visit {}: {e}", path.display()),
        }
    }

    /// Opens a file in a window of its own (see `windows`), as `visit`
    /// enters it here, at a place of it (as `goto` goes there); hidden
    /// entries of a directory shown there as here. A file of anything else
    /// is opened by the host, with the program the system has for it.
    fn open_window(&mut self, path: &Path, loc: &Location, layout: &dyn Layout) -> bool {
        if files::kind(path) == Kind::Other {
            self.status = format!("opened {} with xdg-open", docs::short_name(path));
            self.open_file = Some(path.to_path_buf());
            return true;
        }
        let mut window = match Editor::open_or_new(path) {
            Ok(w) => w,
            Err(e) => {
                self.status = format!("cannot open {}: {e}", path.display());
                return false;
            }
        };
        window.hidden_as(self.show_hidden);
        // A picture, a directory have no places.
        if window.image().is_none() && window.listing.is_none() {
            match window.place_of(loc) {
                Some(p) => window.motion(Motion::To(p), MotionKind::Move, layout),
                None => window.status = format!("no place {} in {}", Target { doc: None, loc: loc.clone() }, window.short_name()),
            }
        }
        window.asked_at = Some(loc.clone());
        self.windows.push(window);
        self.status = format!("opened {} in a new window", docs::short_name(path));
        true
    }

    /// Stands for an editor asked for in a window of its own (one of
    /// another editor's `windows`, a file opened in one) when this one
    /// shows its file, the host raising this window in place of opening
    /// one: goes to the place it was asked at, as a link to it followed
    /// here would (back returns), unless that is no place but its start;
    /// its status says so. Whether it does.
    pub fn stand_for(&mut self, other: &Editor, layout: &dyn Layout) -> bool {
        let (Some(loc), Some(path)) = (&other.asked_at, other.name.as_deref()) else { return false };
        if !self.is_this(path) {
            return false;
        }
        self.status = "raised in place of a new window".into();
        // A picture, a directory have no places.
        if *loc != Location::Start && self.image().is_none() && self.listing.is_none() {
            self.run(&Action::Goto(Target { doc: None, loc: loc.clone() }.to_string()), layout);
        }
        true
    }

    /// Enters the document of another editor; this one is kept as it is
    /// until `return()`.
    fn enter(&mut self, child: Editor) {
        // The edits of the action that visits stay with this document.
        self.close_group();
        let carried = self.carried();
        let parent = std::mem::replace(self, child);
        self.parent = Some(Box::new(parent));
        self.carry(carried);
    }

    /// Replaces this editor by another one (the document it was visited
    /// from, another one), which goes on with the clipboard (and what else
    /// goes on: see `directory::Carried`).
    fn replace_by(&mut self, next: Editor) {
        let carried = self.carried();
        *self = next;
        self.carry(carried);
    }

    /// Whether `path` names the document being edited.
    fn is_this(&self, path: &Path) -> bool {
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        self.name.as_deref().is_some_and(|n| n == path || canon(n) == canon(path))
    }

    /// Goes to a place of a document: of another one, entering it (like
    /// `visit`), or of this one, remembering where the cursors were.
    fn goto(&mut self, doc: Option<&Path>, loc: &Location, layout: &dyn Layout) -> bool {
        match doc {
            Some(path) if !self.is_this(path) => {
                let depth = self.depth();
                self.visit(path);
                if self.depth() == depth {
                    return false;
                }
                // A picture, a directory have no places.
                if self.image().is_some() || self.listing.is_some() {
                    return true;
                }
            }
            _ => self.jumps.push((self.selections.clone(), self.primary)),
        }
        match self.place_of(loc) {
            Some(p) => {
                self.motion(Motion::To(p), MotionKind::Move, layout);
                true
            }
            None => {
                self.status = format!("no place {} in {}", Target { doc: None, loc: loc.clone() }, self.short_name());
                true
            }
        }
    }

    /// Where a place of this document is.
    fn place_of(&self, loc: &Location) -> Option<Pos> {
        let t = &self.doc.text;
        let offset = match loc {
            Location::Start => 0,
            Location::Line(l, c) => LineIndex::new(&t.text).offset(&t.text, *l, *c)?,
            Location::Anchor(name) => semantics::anchor_offset(t, name)?,
        };
        Some(Pos::Text(At::new(offset, 0)))
    }

    /// The link target of the main cursor's place (`notes@2.14`).
    fn here(&self) -> Option<Target> {
        let t = &self.doc.text.text;
        let lines = LineIndex::new(t);
        let loc = match self.cursor()? {
            Pos::Before(o) => Location::Line(lines.line(o), None),
            Pos::Text(At { offset: o, .. }) | Pos::After(o) => {
                let (l, c) = lines.line_col(t, o);
                Location::Line(l, Some(c))
            }
            Pos::Source(_) => Location::Start,
        };
        Some(Target { doc: Some(self.short_name()), loc })
    }

    /// Copies the link target of the main cursor's place (`notes@2.14`).
    fn link_here(&mut self) -> bool {
        let Some(target) = self.here() else { return false };
        self.clipboard = target.to_string();
        self.copied = true;
        self.status = format!("copied a link to {target}");
        true
    }

    /// Asks for a line of text: the prompt starts empty, offering what it
    /// can be.
    pub(crate) fn ask(&mut self, kind: PromptKind) {
        if kind == PromptKind::Task {
            self.tasks = self.list_tasks();
            if self.tasks.is_empty() {
                self.status = "no tasks here nor in the documents linking here (blocks of shell tagged task)".into();
                return;
            }
        }
        let named = match kind {
            PromptKind::Open | PromptKind::LinkTo => {
                let me = self.name.as_deref().map(docs::short_name);
                // Its links as they are, saved or not.
                let links = semantics::links(&self.doc.text);
                docs::names(self.name.as_deref(), Some(&links)).into_iter().filter(|(n, _)| Some(n) != me.as_ref()).collect()
            }
            // The tasks by their names, shown with their links.
            PromptKind::Task => self.tasks.iter().map(|l| (l.label.clone(), Some(l.link.clone()))).collect(),
            PromptKind::ShellCommand => shell::history().into_iter().map(|c| (c, None)).collect(),
            // The titles, each shown with those it is under.
            PromptKind::Section => {
                let sections = self.section_list();
                self.sections = sections.iter().map(|(label, target, _)| (label.clone(), target.clone())).collect();
                sections.into_iter().map(|(label, _, under)| (label, (!under.is_empty()).then_some(under))).collect()
            }
            _ => vec![],
        };
        let names = named.iter().map(|(n, _)| n.clone()).collect();
        let titles = match kind {
            // What each tag does, shown and matched with it.
            PromptKind::Tag => self.tag_candidates().into_iter().collect(),
            // What each template makes.
            PromptKind::Wrap => self.templates_here().iter().map(|t| (t.name.to_string(), t.doc.to_string())).collect(),
            _ => named.into_iter().filter_map(|(n, t)| Some((n, t?))).collect(),
        };
        // Renaming an entry of a directory starts from its name.
        let (text, cursor) = match kind {
            PromptKind::Rename => self.rename_start().unwrap_or_default(),
            _ => Default::default(),
        };
        self.prompt = Some(Prompt { kind, text, cursor, anchor: None, matches: vec![], selected: None, names, titles });
        self.complete();
        // The section of the cursor is chosen first.
        if kind == PromptKind::Section
            && let Some(o) = self.cursor().and_then(|p| self.offset_of(p))
        {
            let at = semantics::outline(&self.doc.text).iter().rposition(|h| h.offset <= o);
            if let (Some(p), Some(i)) = (self.prompt.as_mut(), at) {
                p.selected = Some(i);
            }
        }
    }

    /// The sections of the document to go to, in order: what each is
    /// offered as (its title; with its line, when another has the same),
    /// its target (`#next-steps`) and the titles it is under (`Editing ›
    /// Code`).
    fn section_list(&self) -> Vec<(String, String, String)> {
        let mut out: Vec<(String, String, String, usize)> = vec![];
        let mut around: Vec<(u8, String)> = vec![];
        for h in semantics::outline(&self.doc.text) {
            while around.last().is_some_and(|(l, _)| *l >= h.level) {
                around.pop();
            }
            let text = if h.text.trim().is_empty() { "(untitled)".to_string() } else { h.text.trim().to_string() };
            let under = around.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>().join(" \u{203A} ");
            around.push((h.level, text.clone()));
            out.push((text, format!("#{}", h.slug), under, h.line));
        }
        let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for o in &out {
            *seen.entry(o.0.clone()).or_default() += 1;
        }
        out.into_iter().map(|(t, target, under, line)| (if seen[&t] > 1 { format!("{t} (@{line})") } else { t }, target, under)).collect()
    }

    /// What the prompt's text can be, of its kind: documents to open; to
    /// link to, documents and the places of this one, or, after `#`, the
    /// places of the document named before it; languages of code.
    fn candidates(&self, p: &Prompt) -> Vec<String> {
        match p.kind {
            PromptKind::Open => p.names.clone(),
            PromptKind::LinkTo if p.text.contains('@') => vec![],
            PromptKind::LinkTo => {
                let places = |doc: &str| -> Vec<String> {
                    let t = if doc.is_empty() {
                        Some(self.doc.text.clone())
                    } else {
                        Document::open(&docs::doc_path(doc, Some(&self.base_dir()))).ok().map(|d| d.text)
                    };
                    t.map(|t| semantics::anchors(&t).into_iter().map(|(a, _)| format!("{doc}#{a}")).collect()).unwrap_or_default()
                };
                match p.text.split_once('#') {
                    Some((doc, _)) => places(doc),
                    None => p.names.iter().cloned().chain(places("")).collect(),
                }
            }
            PromptKind::Language | PromptKind::DefaultLanguage => {
                // The document's language first: chosen unless another is typed.
                let mut langs: Vec<String> = self.doc.meta(tangle::LANG).map(str::to_string).into_iter().collect();
                langs.extend(semantics::code_blocks(&self.doc.text).into_iter().map(|b| b.lang));
                langs.retain(|l| !l.trim().is_empty());
                langs.extend(LANGUAGES.iter().map(|l| l.to_string()));
                let mut seen = std::collections::HashSet::new();
                langs.retain(|l| seen.insert(l.clone()));
                langs
            }
            PromptKind::Command => crate::keys::COMMANDS.iter().map(|(name, _, _)| name.to_string()).collect(),
            // The document's file, those of its blocks, then none.
            PromptKind::Tangle | PromptKind::DefaultTangle => {
                let mut files: Vec<String> = self.doc.meta(tangle::TANGLE).map(str::to_string).into_iter().collect();
                files.extend(semantics::code_blocks(&self.doc.text).into_iter().map(|b| b.tangle).filter(|f| f != tangle::NO));
                files.push(tangle::NO.to_string());
                files.retain(|f| !f.trim().is_empty());
                let mut seen = std::collections::HashSet::new();
                files.retain(|f| seen.insert(f.clone()));
                files
            }
            // The pictures are offered as its path is typed (see `complete`).
            PromptKind::Image => vec![],
            // The directory it has.
            PromptKind::TangleDir => self.doc.meta(tangle::DIR).map(str::to_string).into_iter().collect(),
            // It has none: the home directory first.
            PromptKind::RunIn => vec!["~".into()],
            // The directory it was exported to.
            PromptKind::Export => self.doc.meta(site::DIR).map(str::to_string).into_iter().collect(),
            // No first: chosen until another answer is.
            PromptKind::DeleteDocument | PromptKind::DeleteFiles => vec!["no".into(), "yes".into()],
            PromptKind::Tag => self.tag_candidates().into_iter().map(|(t, _)| t).collect(),
            PromptKind::Wrap => self.template_names(),
            // Those listed when it was asked (the commands run, the last first).
            PromptKind::Task | PromptKind::ShellCommand => p.names.clone(),
            PromptKind::Rename | PromptKind::Anchor | PromptKind::NewDirectory | PromptKind::NewFile => vec![],
            // A line or an anchor typed is no title.
            PromptKind::Section if place_typed(&p.text).is_some() => vec![],
            PromptKind::Section => p.names.clone(),
        }
    }

    /// Matches the prompt's text again: the best match is selected, unless
    /// the text typed is the answer (see `Prompt::chooses_best`).
    ///
    /// A path typed (see `Prompt::path_typed`) is completed a directory at
    /// a time: the entries of the directory it names so far are offered
    /// (after what its kind offers, if it is only a path), matched by the
    /// name typed in it.
    fn complete(&mut self) {
        let Some(p) = self.prompt.as_ref() else { return };
        let mut matches = vec![];
        if p.path_typed().is_none() || !matches!(p.kind, PromptKind::Open | PromptKind::LinkTo) {
            let candidates = self.candidates(p);
            matches = fuzzy::rank(&p.text, candidates.iter().map(|c| (c, p.titles.get(c))));
        }
        // What is offered first is chosen while nothing is typed.
        let offered = !matches.is_empty();
        if let Some(typed) = p.path_typed() {
            let (base, want) = self.path_base(p.kind);
            let (dir, names) = docs::path_entries(typed, &base, want);
            let shift = dir.chars().count();
            for m in fuzzy::rank(&typed[dir.len()..], names.iter().map(|n| (n, None))) {
                let text = format!("{dir}{}", m.text);
                if !matches.iter().any(|x: &Match| x.text == text) {
                    matches.push(Match { text, positions: m.positions.iter().map(|i| i + shift).collect(), ..m });
                }
            }
        }
        let p = self.prompt.as_mut().unwrap();
        p.selected = (!matches.is_empty() && (p.chooses_best() || (p.text.is_empty() && offered))).then_some(0);
        p.matches = matches;
    }

    /// Where the relative paths answered to a prompt are (the document's
    /// directory; the files tangled to, in its tangle directory), and what
    /// they can be.
    fn path_base(&self, kind: PromptKind) -> (PathBuf, docs::Entries) {
        use docs::Entries;
        match kind {
            PromptKind::Tangle | PromptKind::DefaultTangle => {
                let dir = tangle::dir(self.name.as_deref(), &self.doc.meta).ok().flatten();
                (dir.unwrap_or_else(|| self.base_dir()), Entries::All)
            }
            PromptKind::Image => (self.base_dir(), Entries::Images),
            PromptKind::TangleDir | PromptKind::RunIn | PromptKind::Export => (self.base_dir(), Entries::Dirs),
            _ => (self.base_dir(), Entries::All),
        }
    }

    /// What an action does while a question of yes or no is asked (`None`:
    /// what it does otherwise, like choosing an answer or giving it): typing
    /// answers it, `y` yes and anything else no; nothing edits it.
    fn yes_no(&mut self, action: &Action, layout: &dyn Layout) -> Option<bool> {
        let p = self.prompt.as_mut().filter(|p| p.kind.is_yes_no())?;
        let answer = match action {
            Action::Insert(t) if t.eq_ignore_ascii_case("y") => "yes",
            Action::Insert(_) | Action::Paste => "no",
            // Tab does nothing (rather than type spaces, which would answer it).
            Action::Expand => return Some(true),
            Action::DeleteBackward | Action::DeleteForward | Action::Dedent => return Some(false),
            Action::Move(m) if !matches!(m, Motion::Up | Motion::Down) => return Some(false),
            _ => return None,
        };
        p.selected = Some(p.matches.iter().position(|m| m.text == answer).unwrap_or(0));
        Some(self.exec(&Action::Submit, layout))
    }

    /// Edits the line asked for by a prompt, when the action is one that
    /// edits text or chooses among its matches: `None` for the others.
    fn prompt_edit(&mut self, action: &Action) -> Option<bool> {
        let p = self.prompt.as_mut()?;
        let mut changed = true;
        match action {
            // A line has no paragraphs to go through.
            Action::Move(Motion::ParagraphUp | Motion::ParagraphDown) | Action::Extend(Motion::ParagraphUp | Motion::ParagraphDown) => {
                return Some(false);
            }
            Action::Insert(_) | Action::Paste | Action::DeleteBackward | Action::DeleteForward | Action::Move(_) | Action::Extend(_)
                if !matches!(action, Action::Move(Motion::Up | Motion::Down)) =>
            {
                let mut line = LineEdit { text: std::mem::take(&mut p.text), cursor: p.cursor, anchor: p.anchor };
                let edited = line.apply(action, &self.clipboard);
                (p.text, p.cursor, p.anchor) = (line.text, line.cursor, line.anchor);
                match edited? {
                    Edited::Text => {}
                    Edited::Cursor => changed = false,
                    Edited::Nothing => return Some(false),
                }
            }
            // A line has no indentation (Tab completes it, below), nor
            // structure.
            Action::Indent
            | Action::Dedent
            | Action::SelectNode
            | Action::Node(_)
            | Action::DeleteNode
            | Action::AddSibling
            | Action::Raise
            | Action::SwapNode(_)
            | Action::NextHole
            | Action::PrevHole => return Some(false),
            // Tab completes the text to the selected match (the first, when
            // none is).
            Action::Expand => {
                let Some(c) = p.choice().or(p.matches.first().map(|m| m.text.as_str())).map(str::to_string) else { return Some(true) };
                p.cursor = c.len();
                p.anchor = None;
                p.text = c;
            }
            Action::Move(Motion::Up | Motion::Down) | Action::NextSuggestion | Action::PrevSuggestion => {
                let n = p.matches.len();
                if n == 0 {
                    return Some(false);
                }
                let next = matches!(action, Action::Move(Motion::Down) | Action::NextSuggestion);
                // The matches one after the other, and, but for a question
                // of yes or no, none (the text as typed) between the last
                // and the first.
                let places = if p.kind.is_yes_no() { n } else { n + 1 };
                let at = p.selected.unwrap_or(n);
                let to = if next { (at + 1) % places } else { (at + places - 1) % places };
                p.selected = (to < n).then_some(to);
                changed = false;
            }
            _ => return None,
        }
        if changed {
            self.complete();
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
                    self.settle();
                }
            }
            return;
        }
        let Some(parent) = self.parent.take() else {
            self.quit = true;
            return;
        };
        let left = self.short_name();
        self.replace_by(*parent);
        self.status = format!("back from {left}");
    }

    /// Gives the document another name: it is saved there from now on, and
    /// its relative names are found next to it.
    fn rename(&mut self, name: &Path) {
        use docs::{in_docs_dir, short_name};
        let old = self.name.clone();
        if old.as_deref().is_some_and(|o| short_name(o) == "first") {
            self.status = "the first document keeps its name".into();
            return;
        }
        if self.is_this(name) {
            return;
        }
        if files::exists(name) {
            self.status = format!("cannot rename: {} already exists", short_name(name));
            return;
        }
        self.name = Some(name.to_path_buf());
        // Saved under its new name; its file in ~/nat under the old one goes.
        self.save();
        if !self.status.starts_with("saved") {
            return;
        }
        if let Some(old) = old.filter(|o| in_docs_dir(o) && in_docs_dir(name) && files::exists(o))
            && let Err(e) = files::remove(&old)
        {
            self.status = format!("cannot remove {}: {e}", old.display());
            return;
        }
        self.status = format!("renamed to {}", short_name(name));
    }

    /// Deletes the document: its file goes (it has none until saved), and
    /// the editor leaves it for the document it was visited from, or the
    /// first one. The first document is not deleted.
    fn delete_document(&mut self) -> bool {
        let name = self.short_name();
        if self.name.as_deref().is_some_and(|n| docs::short_name(n) == "first") {
            self.status = "the first document is not deleted".into();
            return false;
        }
        if let Some(path) = self.name.clone().filter(|p| files::exists(p))
            && let Err(e) = files::remove(&path)
        {
            self.status = format!("cannot delete {name}: {e}");
            return false;
        }
        let next = match self.parent.take() {
            Some(parent) => *parent,
            None => match Editor::open_or_new(&docs::first()) {
                Ok(e) => e,
                Err(e) => {
                    self.status = format!("deleted {name}, but cannot open the first document: {e}");
                    return true;
                }
            },
        };
        self.replace_by(next);
        self.status = format!("deleted {name}");
        true
    }

    fn save(&mut self) {
        if let Opened::Text(file) = self.opened {
            return self.save_text(file);
        }
        if std::mem::take(&mut self.source_dirty) {
            self.reparse();
        }
        let Some(path) = self.name.clone() else {
            self.status = "no file to save to".into();
            return;
        };
        let content = self.content();
        let now = docs::now();
        if self.doc.meta("creation").is_none() {
            self.doc.set_meta("creation", &now);
        }
        let changed = content != self.saved;
        let old = self.doc.meta("modification").map(str::to_string);
        if changed {
            self.doc.set_meta("modification", &now);
        }
        self.status = match files::write(&path, self.doc.source().as_bytes()) {
            Ok(()) => {
                self.set_saved(content);
                self.disk = files::Stamp::of(&path);
                format!("saved {}", docs::short_name(&path))
            }
            Err(e) => {
                match old {
                    Some(t) => self.doc.set_meta("modification", &t),
                    None if changed => self.doc.remove_meta("modification"),
                    None => {}
                }
                format!("cannot save {}: {e}", path.display())
            }
        };
        if self.status.starts_with("saved") && self.doc.meta(tangle::ON_SAVE) == Some("yes") {
            let saved = std::mem::take(&mut self.status);
            self.tangle();
            self.status = format!("{saved}; {}", self.status);
        }
    }

    /// Writes the blocks of code of the document (as it is, saved or not)
    /// to the files they are tangled to, with those of the documents
    /// sharing them (see `natasha_doc::tangle`).
    fn tangle(&mut self) -> bool {
        if std::mem::take(&mut self.source_dirty) {
            self.reparse();
        }
        let files = match tangle::tangle(&[(self.name.clone(), self.doc.clone())]) {
            Ok(f) => f,
            Err(e) => {
                self.status = format!("cannot tangle: {e}");
                return false;
            }
        };
        if files.is_empty() {
            self.status = "nothing to tangle".into();
            return false;
        }
        if let Some((_, Err(e))) = files.iter().find(|(_, r)| r.is_err()) {
            self.status = format!("cannot tangle: {e}");
            return false;
        }
        let unchanged = files.iter().filter(|(_, r)| *r == Ok(tangle::Outcome::Unchanged)).count();
        let n = files.len();
        self.status = format!("tangled {n} file{}", if n == 1 { "" } else { "s" });
        if unchanged > 0 {
            self.status.push_str(&format!(" ({unchanged} unchanged)"));
        }
        true
    }

    /// Exports the document (as it is, saved or not) and those it links to
    /// as a website (see `natasha_doc::site`) in the directory `dir` (relative to
    /// the document's; empty: its `export-dir`), which becomes its
    /// `export-dir`.
    fn export(&mut self, dir: &str) -> bool {
        if std::mem::take(&mut self.source_dirty) {
            self.reparse();
        }
        let dir = match dir.trim() {
            "" => self.doc.meta(site::DIR).unwrap_or_default().to_string(),
            d => d.to_string(),
        };
        if dir.is_empty() {
            self.status = "no directory to export to".into();
            return false;
        }
        let Some(path) = self.name.clone() else {
            self.status = "cannot export: the document has no file".into();
            return false;
        };
        let out = match dir.strip_prefix("~/") {
            Some(rest) => docs::home().join(rest),
            None => files::resolve(Some(&self.base_dir()), &dir),
        };
        match site::export(&path, &self.doc, &out) {
            Ok(report) => {
                // Kept for the next time, unless the document is read-only.
                if !self.doc.read_only() {
                    self.set_meta(site::DIR, &dir);
                }
                self.status = format!("exported {} to {dir}", report.summary());
                true
            }
            Err(e) => {
                self.status = format!("cannot export: {e}");
                false
            }
        }
    }

    /// Writes a file of text as it was written (its line ends, its byte
    /// order mark, a line break after its last line), unless the
    /// `.editorconfig` files over it say otherwise (see
    /// `natasha_doc::editorconfig`).
    fn save_text(&mut self, file: TextFile) {
        let Some(path) = self.name.clone() else {
            self.status = "no file to save to".into();
            return;
        };
        let mut config = natasha_doc::editorconfig::of(&path);
        if config.end_of_line.is_none() && file.crlf {
            config.end_of_line = Some(EndOfLine::CrLf);
        }
        if config.charset.is_none() && file.bom {
            config.charset = Some(Charset::Utf8Bom);
        }
        let mut text = self.doc.text.text.clone();
        if file.final_newline && !text.is_empty() {
            text.push('\n');
        }
        let written = config.encode(&text).and_then(|bytes| files::write(&path, &bytes).map_err(|e| e.to_string()));
        self.status = match written {
            Ok(()) => {
                self.set_saved(self.content());
                self.disk = files::Stamp::of(&path);
                format!("saved {}", docs::short_name(&path))
            }
            Err(e) => format!("cannot save {}: {e}", path.display()),
        };
    }

    /// Why an action is not done on what the editor holds when it is not a
    /// document (`None`: it is done): a picture is only shown, a file of
    /// text is only its code (no markup, no metadata, no blocks but its
    /// own), and a directory is not edited (what it takes is taken first:
    /// see `directory_action`). What is done in a directory listed is done
    /// nowhere else.
    pub(crate) fn refused(&self, action: &Action) -> Option<&'static str> {
        use Action::*;
        let listing_only = matches!(action, OpenEntry | OpenInWindow | ToggleEntry(_) | OpenWithSystem | ToggleHidden | NewDirectory(_) | NewFile(_) | Trash | DeleteFiles)
            || matches!(action, Prompt(PromptKind::NewDirectory | PromptKind::NewFile | PromptKind::DeleteFiles));
        if listing_only && self.opened != Opened::Directory {
            return Some("only in a directory listed");
        }
        let not_a_document = matches!(
            action,
            ToggleSource | Rename(_) | DeleteDocument | Tangle | RunBlock(_) | RunIn(_) | Export(_) | ToggleTangleOnSave | Tag(_) | ToggleAutoScansion
        ) || matches!(action, Prompt(k) if !matches!(k, PromptKind::Open | PromptKind::Command | PromptKind::Wrap | PromptKind::Task | PromptKind::ShellCommand | PromptKind::Section));
        match self.opened {
            Opened::Document => None,
            Opened::Directory => {
                let asks = matches!(
                    action,
                    Prompt(
                        PromptKind::Open
                            | PromptKind::Command
                            | PromptKind::Rename
                            | PromptKind::NewDirectory
                            | PromptKind::NewFile
                            | PromptKind::DeleteFiles
                            | PromptKind::Task
                            | PromptKind::ShellCommand
                    )
                );
                let edits = action.changes_document() || not_a_document || matches!(action, Save | LinkHere | Prompt(_));
                (edits && !asks).then_some("a directory is not edited, its entries are")
            }
            Opened::Image => {
                let finds = matches!(action, Find(FindMode::Find | FindMode::Replace) | FindNext | FindPrevious | SelectAllMatches | Prompt(PromptKind::Section));
                let edits = action.changes_document() || not_a_document || finds || matches!(action, Save | LinkHere | Prompt(PromptKind::Wrap));
                edits.then_some("a picture is only shown, not edited")
            }
            Opened::Text(_) => {
                let markup = matches!(
                    action,
                    SetTangle(_)
                        | SetDefaultLanguage(_)
                        | SetDefaultTangle(_)
                        | SetTangleDir(_)
                        | MakeLink(_)
                        | MakeImage(_)
                        | MakeSpan(_)
                        | MakeBlock(_)
                        | AddAnchor(_)
                        | ToggleCheck(_)
                        | ToggleFold(_)
                        | UnfoldAll
                        | Unwrap
                );
                (not_a_document || markup).then_some("a file of text is only its code, with no markup")
            }
        }
    }

    /// Keeps a file of text one block of code, whatever was done: each of
    /// its lines a line of it, nothing else formatted.
    fn keep_code(&mut self) {
        if let Opened::Text(file) = self.opened
            && !self.doc.text.is_code(file.line)
        {
            let text = std::mem::take(&mut self.doc.text.text);
            self.doc.text = RichText::code(text, file.line);
        }
    }
}
