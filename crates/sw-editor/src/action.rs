//! What keys and clicks do: editing actions.

/// Where a cursor goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    LineStart,
    LineEnd,
    DocStart,
    DocEnd,
    WordLeft,
    WordRight,
    /// In a verse, to the start of the syllable (of the one before, when
    /// there already).
    SyllableLeft,
    /// In a verse, to the start of the next syllable.
    SyllableRight,
    /// To the start of the paragraph (of the one before, when there
    /// already): see `Editor::paragraph_starts`.
    ParagraphUp,
    /// To the start of the next paragraph (the end of the document after
    /// the last one).
    ParagraphDown,
    To(crate::view::Pos),
}

/// Where the selections on nodes of code go (see `Action::Node`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NodeMotion {
    /// To the node around each.
    Parent,
    /// To the first node in each.
    Child,
    /// To the node after each (past the last, the one around).
    Next,
    /// To the node before each (past the first, the one around).
    Prev,
}

/// A line of text asked for, and what it is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PromptKind {
    /// A document to open (`Open: `).
    Open,
    /// The document's new name (`Name: `).
    Rename,
    /// The target of a link to make (`Link to: `).
    LinkTo,
    /// The path of the file of an image to make (`Image: `).
    Image,
    /// The language of a block of code to start (`Language: `).
    Language,
    /// The name of an anchor to add (`Anchor: `).
    Anchor,
    /// A tag to give to (or take from) the title, the block of code or the
    /// document (`Tag: `, see `sw_doc::tags`).
    Tag,
    /// The name of a command to run (`Command: `, see `keys::COMMANDS`).
    Command,
    /// The file a block of code is tangled to (`Tangle to: `).
    Tangle,
    /// The document's default language of blocks of code (`Default language: `).
    DefaultLanguage,
    /// The document's default file to tangle blocks of code to (`Default tangle to: `).
    DefaultTangle,
    /// The directory the document's blocks of code are tangled in (`Tangle directory: `).
    TangleDir,
    /// The directory the document's blocks of code are tangled in, and its
    /// blocks of shell run in, asked for to run one (`Tangle directory: `).
    RunIn,
    /// The directory to export the document and those it links to in, as
    /// a website (`Export to: `).
    Export,
    /// Whether to delete the document (`Delete the document? (y/n) `), a
    /// question of yes or no (see [`PromptKind::is_yes_no`]).
    DeleteDocument,
    /// The template of code to wrap the selection in (`Wrap in: `).
    Wrap,
}

impl PromptKind {
    pub fn question(self) -> &'static str {
        match self {
            PromptKind::Open => "Open: ",
            PromptKind::Rename => "Name: ",
            PromptKind::LinkTo => "Link to: ",
            PromptKind::Image => "Image: ",
            PromptKind::Language => "Language: ",
            PromptKind::Anchor => "Anchor: ",
            PromptKind::Tag => "Tag: ",
            PromptKind::Command => "Command: ",
            PromptKind::Tangle => "Tangle to: ",
            PromptKind::DefaultLanguage => "Default language: ",
            PromptKind::DefaultTangle => "Default tangle to: ",
            PromptKind::TangleDir | PromptKind::RunIn => "Tangle directory: ",
            PromptKind::Export => "Export to: ",
            PromptKind::DeleteDocument => "Delete the document? (y/n) ",
            PromptKind::Wrap => "Wrap in: ",
        }
    }

    /// Whether the best match is chosen as the line is typed: the answer is
    /// one to choose among (a document, a target, a command, a language, a
    /// tag). Otherwise (a path, a directory or a new name, which any text
    /// can be), the first match is chosen only while nothing is typed (what
    /// is offered first, the default), and the line as typed answers until
    /// a match is chosen (`Down`, `Tab`).
    pub fn chooses_best(self) -> bool {
        !matches!(
            self,
            PromptKind::Image
                | PromptKind::Tangle
                | PromptKind::DefaultTangle
                | PromptKind::TangleDir
                | PromptKind::RunIn
                | PromptKind::Export
                | PromptKind::Rename
        )
    }

    /// Whether it asks a question of yes or no rather than a line of text:
    /// its answers are `no` (chosen at first) and `yes`; `y` answers yes at
    /// once, and `n` or anything else typed, no.
    pub fn is_yes_no(self) -> bool {
        matches!(self, PromptKind::DeleteDocument)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// Insert text at every cursor (replacing selected text).
    Insert(String),
    DeleteBackward,
    DeleteForward,
    /// Move every cursor, dropping selections.
    Move(Motion),
    /// Move the head of every selection, keeping its anchor.
    Extend(Motion),
    /// Add a cursor where the motion takes the main cursor; it becomes the main one.
    AddCursor(Motion),
    /// Keep only the main cursor.
    SingleCursor,
    /// Remove every cursor: nothing is being edited.
    NoCursor,
    Undo,
    Redo,
    Save,
    Quit,
    /// Open the whole document as its markup, or close it.
    ToggleSource,
    /// Accept the selected suggestion: format the text as `\name` says.
    Expand,
    /// In a block of code, a level of indentation at every cursor, or one
    /// more for every line selected (see `sw_doc::editorconfig`); elsewhere,
    /// two spaces.
    Indent,
    /// In a block of code, a level of indentation less for every line of a
    /// cursor or selected.
    Dedent,
    NextSuggestion,
    PrevSuggestion,
    /// Remove the innermost formatting around the cursor (a span, an
    /// anchor, the line's).
    Unwrap,
    /// In a verse, join the syllable of every cursor with the one before
    /// it: remove the separator between them.
    JoinSyllables,
    /// In code, select the node at every cursor (the smallest holding its
    /// selection), or, on nodes, the one around each: the selections are
    /// then on nodes (see `Action::Node`).
    SelectNode,
    /// On nodes of code, select others: around, in or beside them. Does
    /// not apply when the selections are not on nodes (or, going up, when
    /// nothing is around them).
    Node(NodeMotion),
    /// On nodes of code, delete them with the separators of their lists.
    DeleteNode,
    /// On nodes of code, start another after each, past the separator of
    /// its list.
    AddSibling,
    /// In code, replace what is around the node selected (or at the
    /// cursor) with it.
    Raise,
    /// On nodes of code, swap each with the one after it (`true`) or
    /// before it.
    SwapNode(bool),
    /// In code, wrap the selection in the template of a name (see
    /// `sw_syntax::templates`).
    Wrap(String),
    /// In a block of code, select the next hole of a template in it.
    NextHole,
    /// In a block of code, select the hole of a template before.
    PrevHole,
    /// Run the first action; when it does not apply, the second one.
    Either(Box<Action>, Box<Action>),
    Seq(Vec<Action>),
    Copy,
    Cut,
    Paste,
    /// Follow a link to a target (`notes#ideas`).
    Goto(String),
    /// Go back to where the last link was followed from (or quit).
    Return,
    /// Start an anonymous document and enter it.
    NewDocument,
    OpenDocument(String),
    Rename(String),
    /// Delete the document (its file, when it has one) and leave it for the
    /// one it was visited from, or the first one.
    DeleteDocument,
    /// Make the selected text a link to a target (or insert the target as one).
    MakeLink(String),
    /// Make the selected text an image of the file at a path (or insert the
    /// path as one).
    MakeImage(String),
    /// Make the selected text a span of a kind: bold, italic or code (code
    /// holds no other span: the bold and italic in it go).
    MakeSpan(sw_doc::Markup),
    /// Copy a text (where a link goes, the path of an image).
    CopyText(String),
    /// Make the line of the cursor a block of code in a language.
    MakeBlock(String),
    /// Add an anchor of a name at the cursor.
    AddAnchor(String),
    /// Ask for a line of text.
    Prompt(PromptKind),
    /// Run what the line asked for is for, with its selected match (the
    /// text as typed when none matches).
    Submit,
    /// Run what the line asked for is for, with the text as typed.
    SubmitTyped,
    /// Drop the line asked for.
    Cancel,
    /// Copy a link to the main cursor's place (`notes@2.14`).
    LinkHere,
    /// Check or uncheck the checklist item at an offset (the cursor's, when `None`).
    ToggleCheck(Option<usize>),
    /// Fold or unfold the line holding others at an offset (see
    /// `sw_doc::folds`); the cursor's, when `None`: its line, folded, opens,
    /// or else the innermost one holding it folds.
    ToggleFold(Option<usize>),
    /// Unfold every line folded.
    UnfoldAll,
    /// Show or hide the panel of the document's outline and backlinks.
    TogglePanel,
    /// Write the blocks of code to the files they are tangled to.
    Tangle,
    /// Run the block of shell at an offset (the cursor's, when `None`) in
    /// the document's tangle directory (asked for, when it has none): its
    /// output goes, as it is printed, to a new document (`shell/<time>`),
    /// shown in a window of its own (see `sw_doc::shell`).
    RunBlock(Option<usize>),
    /// Set the document's tangle directory (empty: none, and nothing runs),
    /// then run the block of shell that asked for it.
    RunIn(String),
    /// Set the file the block of code of the cursor is tangled to (`no`:
    /// none; empty: the document's default).
    SetTangle(String),
    /// Tangle the document whenever it is saved, or stop.
    ToggleTangleOnSave,
    /// Set the document's default language of blocks of code (empty: none).
    SetDefaultLanguage(String),
    /// Set the document's default file to tangle blocks of code to (empty
    /// or `no`: none).
    SetDefaultTangle(String),
    /// Set the directory the files the document's blocks of code are
    /// tangled to are relative to (empty: the document's own).
    SetTangleDir(String),
    /// Give a tag to the title or the block of code of the main cursor, or
    /// else to the document; take it away when it has it.
    Tag(String),
    /// Export the document and those it links to as a website, in a
    /// directory (empty: the document's `export-dir`), which becomes its
    /// `export-dir`.
    Export(String),
}

impl Action {
    /// Whether it changes the document, its text or its metadata: what a
    /// document tagged `read_only` refuses (see `sw_doc::tags::READ_ONLY`).
    /// Not those running others (`Either`, `Seq`, `Submit`: what they run
    /// is asked in turn), nor those keeping no more than where the document
    /// went (`Export`, `RunIn`, which keep nothing in it then).
    pub fn changes_document(&self) -> bool {
        matches!(
            self,
            Action::Insert(_)
                | Action::DeleteBackward
                | Action::DeleteForward
                | Action::Undo
                | Action::Redo
                | Action::Expand
                | Action::Indent
                | Action::Dedent
                | Action::Unwrap
                | Action::JoinSyllables
                | Action::DeleteNode
                | Action::AddSibling
                | Action::Raise
                | Action::SwapNode(_)
                | Action::Wrap(_)
                | Action::Cut
                | Action::Paste
                | Action::MakeLink(_)
                | Action::MakeImage(_)
                | Action::MakeSpan(_)
                | Action::MakeBlock(_)
                | Action::AddAnchor(_)
                | Action::ToggleCheck(_)
                | Action::ToggleFold(_)
                | Action::UnfoldAll
                | Action::SetTangle(_)
                | Action::ToggleTangleOnSave
                | Action::SetDefaultLanguage(_)
                | Action::SetDefaultTangle(_)
                | Action::SetTangleDir(_)
                | Action::Tag(_)
        )
    }

    /// Whether it may change the text.
    pub fn edits(&self) -> bool {
        match self {
            Action::Move(_)
            | Action::Extend(_)
            | Action::AddCursor(_)
            | Action::SingleCursor
            | Action::Copy
            | Action::CopyText(_)
            | Action::NextSuggestion
            | Action::PrevSuggestion
            | Action::SelectNode
            | Action::Node(_)
            | Action::NextHole
            | Action::PrevHole
            | Action::LinkHere
            | Action::TogglePanel
            | Action::Tangle
            | Action::RunBlock(_)
            | Action::DeleteDocument
            | Action::Prompt(_)
            | Action::Cancel
            | Action::Save
            | Action::Quit => false,
            Action::Either(a, b) => a.edits() || b.edits(),
            Action::Seq(xs) => xs.iter().any(Action::edits),
            _ => true,
        }
    }
}
