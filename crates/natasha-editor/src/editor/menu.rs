//! The menu of a right click: what can be done with what was clicked (a
//! link, an image, a checklist item, a title, a block of code, a verse, the
//! text selected) and where (in the text, in its markup or outside of it).
//!
//! A right click places the cursor where it is, inside the formatting of
//! the character clicked, unless it is on the text selected (which stays
//! selected); outside the text, it leaves no cursor, as any click there.
//! The editor then has the menu ([`Editor::menu`]): the host shows it and
//! runs the action of the item chosen.

use natasha_doc::docs::{self, Location, Target};
use natasha_doc::{Markup, Name, semantics, verse};

use super::text::{Tagged, Unwrapped};
use super::{Editor, Layout};
use crate::action::{Action, Motion};
use crate::keys::{command, command_key};
use crate::view::Pos;

/// An item of the menu of a right click: what it says, what it runs and
/// the key that runs it too, if any.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub label: &'static str,
    pub action: Action,
    pub key: Option<&'static str>,
}

/// A menu: its groups of items, a line between each two.
pub type Menu = Vec<Vec<MenuItem>>;

/// An item running an action of its own (a link's target, a path).
fn item(label: &'static str, action: Action) -> MenuItem {
    MenuItem { label, action, key: None }
}

/// An item running a command (see `keys::COMMANDS`), with its key.
fn run(label: &'static str, name: &str) -> MenuItem {
    let action = command(name).unwrap_or_else(|| panic!("no command {name}"));
    MenuItem { label, action, key: command_key(name) }
}

impl Editor {
    /// A right click at a place (`None`: outside the text): the cursor goes
    /// there, unless the place is in the text selected, and `menu` is what
    /// can be done there. Nothing while a line is asked for.
    pub(super) fn right_click(&mut self, at: Option<Pos>, layout: &dyn Layout) -> bool {
        if self.prompt.is_some() {
            return false;
        }
        match at {
            Some(p) if self.in_selection(p) => {}
            Some(p) => self.run(&Action::Move(Motion::To(p)), layout),
            None => self.run(&Action::NoCursor, layout),
        }
        self.menu = Some(self.context_menu());
        true
    }

    /// The place of a right click on character `display` of `block`: right
    /// before it, inside the formatting holding it (the last place there);
    /// the nearest one when there is none.
    pub(super) fn place_clicked(&self, block: usize, display: usize) -> Option<Pos> {
        let stops = &self.view.stops;
        let end = stops.partition_point(|s| (s.block, s.display) <= (block, display));
        match end.checked_sub(1).map(|i| stops[i]) {
            Some(s) if (s.block, s.display) == (block, display) => Some(s.pos),
            _ => self.pos_at(block, display),
        }
    }

    /// The place where the text of the `k`-th image of `block` starts (see
    /// `ViewBlock::images`), inside it.
    pub(super) fn image_place(&self, block: usize, k: usize) -> Option<Pos> {
        let offsets = || {
            self.view.stops.iter().filter(|s| s.block == block).filter_map(|s| match s.pos {
                Pos::Text(a) => Some(a.offset),
                _ => None,
            })
        };
        let (lo, hi) = (offsets().min()?, offsets().max()?);
        let t = &self.doc.text;
        let start = t.marks.iter().filter(|m| matches!(m.kind, Markup::Image(..)) && m.start < m.end && lo <= m.start && m.start < hi).nth(k)?.start;
        Some(Pos::Text(natasha_doc::text::At::new(start, t.max_depth(start))))
    }

    /// Whether a place is in the text of a selection (or at its ends).
    fn in_selection(&self, p: Pos) -> bool {
        let Some(i) = self.order(p) else { return false };
        self.selections.iter().filter(|s| !s.is_empty()).any(|s| {
            let (lo, hi) = self.ordered(*s);
            self.order(lo).is_some_and(|a| a <= i) && self.order(hi).is_some_and(|b| i <= b)
        })
    }

    /// What can be done where the cursors are: with the text selected, at
    /// the main cursor, in the markup, or, without a cursor, with the
    /// document.
    pub(super) fn context_menu(&self) -> Menu {
        if self.listing.is_some() {
            return self.listing_menu();
        }
        let groups = if self.source.is_some() {
            vec![self.editing(), vec![run("Close Markup", "toggle-markup")]]
        } else if self.selections.is_empty() {
            self.document_menu()
        } else if self.selections.iter().any(|s| !s.is_empty()) {
            vec![self.editing(), self.formats(), self.code_items()]
        } else {
            self.place_menu()
        };
        // Not what a picture or a file of text refuses.
        let groups = groups.into_iter().map(|g| g.into_iter().filter(|i| self.refused(&i.action).is_none()).collect::<Vec<_>>());
        groups.filter(|g| !g.is_empty()).collect()
    }

    /// Cutting, copying (with text selected) and pasting, and selecting.
    fn editing(&self) -> Vec<MenuItem> {
        let mut out = vec![];
        if self.selections.iter().any(|s| !s.is_empty()) {
            out.extend([run("Cut", "cut"), run("Copy", "copy")]);
        }
        out.extend([run("Paste", "paste"), run("Select All", "select-all")]);
        out
    }

    /// The formatting the main selection's text can be given.
    fn formats(&self) -> Vec<MenuItem> {
        let spans = [
            (Markup::Bold, run("Bold", "make-bold")),
            (Markup::Italic, run("Italic", "make-italic")),
            (Markup::Code, run("Code", "make-code")),
            (Markup::Link(Name::new("?")), run("Make Link…", "make-link")),
            (Markup::Image(Name::new("?"), Name::new("")), run("Make Image…", "make-image")),
        ];
        spans.into_iter().filter(|(kind, _)| self.span_range(*kind).is_some()).map(|(_, i)| i).collect()
    }

    /// What can be done with the document, clicked outside of its text.
    fn document_menu(&self) -> Menu {
        let blocks = !semantics::code_blocks(&self.doc.text).is_empty();
        let panel = if self.panel { "Hide Outline and Backlinks" } else { "Show Outline and Backlinks" };
        vec![
            vec![
                run("New Document", "new-document"),
                run("Open…", "open-document"),
                run("Open Directory", "open-directory"),
                run("Rename…", "rename"),
                run("Save", "save"),
            ],
            [run("Tag Document…", "tag")].into_iter().chain(blocks.then(|| run("Tangle", "tangle"))).chain([run("Export HTML…", "export-html")]).collect(),
            [run(panel, "toggle-panel"), run("Edit Markup", "toggle-markup")]
                .into_iter()
                .chain(self.doc.text.marks.iter().any(|m| m.folded).then(|| run("Unfold All", "unfold-all")))
                .collect(),
            (self.depth() > 0 || !self.jumps.is_empty()).then(|| run("Back", "return")).into_iter().collect(),
        ]
    }

    /// What can be done in a directory listed (see `directory`): with the
    /// entry of the cursor (those selected), or, clicked on no entry, with
    /// the directory.
    fn listing_menu(&self) -> Menu {
        let Some(l) = self.listing() else { return vec![] };
        let paste = self.can_paste().then(|| run("Paste", "paste"));
        let make = [run("New Directory…", "new-directory"), run("New File…", "new-file")];
        let groups = match l.cursor_row().map(|i| &l.rows[i]) {
            Some(r) if !r.up => {
                let several = l.selected_count() > 1;
                let mut open = vec![run("Open", "open-entry"), run("Open in New Window", "open-in-window"), run("Open with System", "open-with-system")];
                if let Some(shown) = r.expanded {
                    open.push(run(if shown { "Hide Contents" } else { "Show Contents" }, "toggle-entry"));
                }
                let mut edit = vec![run("Cut", "cut"), run("Copy", "copy")];
                edit.extend(paste);
                edit.push(run(if several { "Copy Paths" } else { "Copy Path" }, "copy-path"));
                let rename = (!several).then(|| run("Rename…", "rename"));
                let remove = rename.into_iter().chain([run("Move to Trash", "move-to-trash"), run("Delete…", "delete-for-good")]).collect();
                vec![open, edit, remove, make.to_vec()]
            }
            // `..`, or no entry.
            up => {
                let hidden = if l.hidden { "Hide Hidden Entries" } else { "Show Hidden Entries" };
                vec![
                    up.into_iter().flat_map(|_| [run("Open", "open-entry"), run("Open in New Window", "open-in-window")]).chain(paste).chain(make).collect(),
                    vec![run(hidden, "toggle-hidden"), run("Parent Directory", "open-directory"), run("Select All", "select-all")],
                    vec![run("New Document", "new-document"), run("Open…", "open-document")],
                    (self.depth() > 0).then(|| run("Back", "return")).into_iter().collect(),
                ]
            }
        };
        groups.into_iter().filter(|g: &Vec<MenuItem>| !g.is_empty()).collect()
    }

    /// What can be done at the main cursor (no text selected): with what it
    /// is on, the text, its formatting and its place.
    fn place_menu(&self) -> Menu {
        let t = &self.doc.text;
        let p = self.cursor();
        // In the text, not before or after a line.
        let at = match p {
            Some(Pos::Text(at)) => Some(at),
            _ => None,
        };
        let offset = p.and_then(Editor::text_at).map(|a| a.offset);
        let mut thing = vec![];
        let link = at.and_then(|at| {
            t.spans_at(at).into_iter().find_map(|i| match t.marks[i].kind {
                Markup::Link(target) => Some(target.get().to_string()),
                _ => None,
            })
        });
        if let Some(target) = link {
            let url = docs::is_url(&target);
            thing.push(item(if url { "Open in Browser" } else { "Follow Link" }, Action::Goto(target.clone())));
            // To another file, in a window of its own too.
            let elsewhere = docs::resolve_target(&target, Some(&self.base_dir())).ok().and_then(|(doc, _)| doc).is_some_and(|d| !self.is_this(&d));
            if !url && elsewhere {
                thing.push(item("Follow Link in New Window", Action::GotoInWindow(target.clone())));
            }
            thing.push(item("Copy Link Target", Action::CopyText(target)));
        }
        match self.tagged() {
            Tagged::Image(i) => {
                if let Markup::Image(src, _) = t.marks[i].kind {
                    thing.push(item("Copy Image Path", Action::CopyText(src.get().to_string())));
                }
                thing.push(run("Tag Image…", "tag"));
            }
            Tagged::Title(s) => {
                if let Some(h) = semantics::outline(t).into_iter().find(|h| h.offset == s) {
                    // A document without a file is linked to from itself.
                    let target = Target { doc: self.name.as_ref().map(|_| self.short_name()), loc: Location::Anchor(h.slug) };
                    thing.push(item("Copy Link to Title", Action::CopyText(target.to_string())));
                }
                thing.push(run("Tag Title…", "tag"));
            }
            Tagged::Block(_) => {
                if self.in_shell_block() {
                    thing.push(run("Run Block", "run-block"));
                }
                thing.extend([run("Tangle Block To…", "tangle-to"), run("Tag Block…", "tag"), run("Tangle", "tangle")]);
                thing.extend(self.code_items());
            }
            Tagged::Document => {}
        }
        match offset.and_then(|o| t.line_kind(o)) {
            Some(Markup::Check { done, .. }) => thing.push(run(if done { "Uncheck" } else { "Check" }, "toggle-check")),
            Some(Markup::Verse { .. }) => {
                if at.is_some_and(|a| verse::separator_before(t, a.offset).is_some()) {
                    thing.push(run("Join Syllables", "join-syllables"));
                }
                thing.push(run("Scan Verse", "scan-verse"));
                thing.push(run("Rhymes", "rhymes"));
            }
            _ => {}
        }
        // What it is in, folded or not: its section, its nested items, its block.
        if let Some(f) = offset.and_then(|o| self.fold_at(o)) {
            let label = match (t.line_kind(f.line), f.folded) {
                (Some(Markup::Heading(..)), false) => "Fold Section",
                (Some(Markup::Heading(..)), true) => "Unfold Section",
                (Some(Markup::Pre { .. }), false) => "Fold Block",
                (Some(Markup::Pre { .. }), true) => "Unfold Block",
                (_, false) => "Fold Nested Items",
                (_, true) => "Unfold Nested Items",
            };
            thing.push(run(label, "toggle-fold"));
        }
        let mut format = vec![];
        if let Some(label) = self.unwrap_label() {
            format.push(run(label, "unwrap"));
        }
        if at.is_some_and(|a| !t.in_code(a)) && !matches!(self.tagged(), Tagged::Image(_)) {
            format.push(run("Add Anchor…", "anchor"));
        }
        vec![thing, self.editing(), format, vec![run("Copy Link Here", "link-here")]]
    }

    /// What can be done with the code of the main cursor by its structure
    /// (see `structure`): select its node, raise it, wrap it in a template.
    fn code_items(&self) -> Vec<MenuItem> {
        let mut out = vec![];
        if self.structured() {
            out.push(run("Select Node", "select-node"));
            if self.can_raise() {
                out.push(run("Raise", "raise"));
            }
            if !self.templates_here().is_empty() {
                out.push(run("Wrap In…", "wrap"));
            }
        }
        out
    }

    /// What `unwrap` would do at the main cursor, said as an item of a menu.
    fn unwrap_label(&self) -> Option<&'static str> {
        let t = &self.doc.text;
        Some(match self.unwrapped()? {
            Unwrapped::Span(i) => match t.marks[i].kind {
                Markup::Bold => "Remove Bold",
                Markup::Italic => "Remove Italic",
                Markup::Code => "Remove Code",
                Markup::Link(_) => "Remove Link",
                Markup::Image(..) => "Remove Image",
                _ => "Remove Formatting",
            },
            Unwrapped::Anchors(_) => "Remove Anchor",
            Unwrapped::Line(i) => match t.marks[i].kind {
                // It stays in its quote.
                Markup::Verse { quote: true } => "Make Quoted Paragraph",
                _ => "Make Plain Paragraph",
            },
        })
    }
}
