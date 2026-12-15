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
    /// document (`Tag: `, see `natasha_doc::tags`).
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
    /// The name of a directory to make, in a directory listed (`New
    /// directory: `).
    NewDirectory,
    /// The name of a file to make and open, in a directory listed (`New
    /// file: `).
    NewFile,
    /// Whether to delete the entries selected of a directory listed for
    /// good, rather than move them to the trash, a question of yes or no.
    DeleteFiles,
    /// The task to run, of those of the document and of the documents
    /// linking to it (`Task: `, see `natasha_doc::shell::tasks`).
    Task,
    /// A shell command to run (`Shell command: `), the last ones offered.
    ShellCommand,
    /// A section of the document to go to (`Go to: `): its titles offered,
    /// or a line (`12`, `@12.5`) or an anchor (`#ideas`) typed.
    Section,
}

/// What the find bar is for (see `editor::find`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FindMode {
    /// Finding in the document.
    Find,
    /// Finding in the document and replacing what is found.
    Replace,
    /// Searching the files: the documents of `~/nat`, or the directory of
    /// the document (see `natasha_doc::search::Scope`).
    Files,
}

/// A field of the find bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FindField {
    /// What is searched for.
    Query,
    /// What replaces it.
    Replace,
}

/// An option of the find bar, on or off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FindOption {
    /// Capitals and small letters are told apart.
    Case,
    /// Only whole words match.
    Word,
    /// The query is a regular expression.
    Regex,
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
            PromptKind::NewDirectory => "New directory: ",
            PromptKind::NewFile => "New file: ",
            PromptKind::DeleteFiles => "Delete for good? (y/n) ",
            PromptKind::Task => "Task: ",
            PromptKind::ShellCommand => "Shell command: ",
            PromptKind::Section => "Go to: ",
        }
    }

    /// Whether the best match is chosen as the line is typed: the answer is
    /// one to choose among (a document, a target, a command, a language, a
    /// tag). Otherwise (a path, a directory or a new name, which any text
    /// can be), the first match is chosen only while nothing is typed (what
    /// is offered first, the default), and the line as typed answers until
    /// a match is chosen (`Down`, `Tab`): so too, asked for a document or
    /// a target, once a path is typed (see `Prompt::chooses_best`).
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
                | PromptKind::NewDirectory
                | PromptKind::NewFile
                | PromptKind::ShellCommand
        )
    }

    /// Whether it asks a question of yes or no rather than a line of text:
    /// its answers are `no` (chosen at first) and `yes`; `y` answers yes at
    /// once, and `n` or anything else typed, no.
    pub fn is_yes_no(self) -> bool {
        matches!(self, PromptKind::DeleteDocument | PromptKind::DeleteFiles)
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
    /// more for every line selected (see `natasha_doc::editorconfig`); elsewhere,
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
    /// Scan the verse of every cursor automatically (see
    /// `natasha_doc::scansion`), in place of whatever scansion its lines had.
    ScanVerse,
    /// Tag the document `manual_scansion`, so that its verses are scanned
    /// by hand only, not as they are typed; or untag it.
    ToggleAutoScansion,
    /// Find the rhymes of the word selected, or of the word at the cursor
    /// (or the last before it on its line), in the dictionary of `~/nat`
    /// (see `natasha_doc::rhymes`), and show them in a new window.
    Rhymes,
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
    /// `natasha_syntax::templates`).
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
    /// Follow a link to a target in a window of its own (see
    /// `Editor::windows`), as clicking it does; a place of this document
    /// is gone to here, and a URL is opened by the host, as by `Goto`.
    GotoInWindow(String),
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
    MakeSpan(natasha_doc::Markup),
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
    /// `natasha_doc::folds`); the cursor's, when `None`: its line, folded, opens,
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
    /// shown in a window of its own (see `natasha_doc::shell`).
    RunBlock(Option<usize>),
    /// Set the document's tangle directory (empty: none, and nothing runs),
    /// then run the block of shell that asked for it.
    RunIn(String),
    /// Run the task listed (see `PromptKind::Task`) by a name: one of the
    /// document as `RunBlock` does, one of a document linking to it in that
    /// one's tangle directory (or else its own directory).
    RunTask(String),
    /// Run a shell command (by `$SHELL`) in the document's tangle directory
    /// (or else its own; in a directory listed, in it): its output goes to a
    /// new document, as that of a block of shell.
    RunShellCommand(String),
    /// Interrupt the block of shell running whose output the document is
    /// (as `Ctrl+C` on a terminal).
    Interrupt,
    /// End the input of the block of shell running whose output the
    /// document is (as `Ctrl+D` on a terminal), what was typed sent first.
    SendEof,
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
    /// List the directory of the document (selecting it); in a directory
    /// listed, the one holding it (selecting the one left).
    OpenDirectory,
    /// Copy the path of the document's file; in a directory listed, those
    /// of the entries selected, one a line.
    CopyPath,
    /// In a directory listed (see `editor::directory`), open the entry of
    /// the cursor as `Ctrl+O` would: a document, a file of text, a
    /// picture, the listing of a directory, or, anything else, with the
    /// program the system has for it.
    OpenEntry,
    /// In a directory listed, open the entry of the cursor as `Ctrl+O`
    /// would, but in a window of its own (see `Editor::windows`); the
    /// directory stays in this one.
    OpenInWindow,
    /// In a directory listed, show the entries of a directory under it, or
    /// hide them: that of a line, or of the cursor's when `None`.
    ToggleEntry(Option<usize>),
    /// In a directory listed, open the entry of the cursor with the program
    /// the system has for it (`xdg-open`).
    OpenWithSystem,
    /// In a directory listed, show the hidden entries, or hide them.
    ToggleHidden,
    /// In a directory listed, make a directory of a name where pasting
    /// would put it.
    NewDirectory(String),
    /// In a directory listed, make an empty file of a name where pasting
    /// would put it, and open it.
    NewFile(String),
    /// In a directory listed, move the entries selected to the trash.
    Trash,
    /// In a directory listed, delete the entries selected for good.
    DeleteFiles,
    /// Show the find bar (see `editor::find`) for a mode, its query typed
    /// (all of it selected: what is selected in the document, or the last
    /// query).
    Find(FindMode),
    /// Select the next match of the find bar's query (after the main
    /// cursor, or the first one).
    FindNext,
    /// Select the match of the find bar's query before the main cursor (or
    /// the last one).
    FindPrevious,
    /// Replace the match selected with what the find bar says, and select
    /// the next one; without a match selected, select the next one.
    ReplaceOne,
    /// Replace every match of the find bar's query.
    ReplaceAll,
    /// A cursor selecting each match of the find bar's query.
    SelectAllMatches,
    /// Turn an option of the find bar on or off.
    ToggleFindOption(FindOption),
    /// Type in a field of the find bar.
    FocusFind(FindField),
    /// Hide the find bar, or leave the document its keys (while one of its
    /// fields has them).
    CloseFind,
    /// Search the files for the find bar's query: what is found shows in a
    /// window of its own, whose lines are edited and saved to their files
    /// (see `editor::results`); with its replacement (`true`), replaced
    /// there, to be saved.
    SearchFiles(bool),
}

impl Action {
    /// Whether it changes the document, its text or its metadata: what a
    /// document tagged `read_only` refuses (see `natasha_doc::tags::READ_ONLY`).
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
                | Action::ScanVerse
                | Action::ToggleAutoScansion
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
                | Action::ReplaceOne
                | Action::ReplaceAll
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
            | Action::RunTask(_)
            | Action::RunShellCommand(_)
            | Action::Interrupt
            | Action::SendEof
            | Action::DeleteDocument
            | Action::Prompt(_)
            | Action::Cancel
            | Action::Save
            | Action::Quit
            | Action::OpenDirectory
            | Action::CopyPath
            | Action::GotoInWindow(_)
            | Action::OpenEntry
            | Action::OpenInWindow
            | Action::ToggleEntry(_)
            | Action::OpenWithSystem
            | Action::ToggleHidden
            | Action::NewDirectory(_)
            | Action::NewFile(_)
            | Action::Trash
            | Action::DeleteFiles
            | Action::Find(_)
            | Action::FindNext
            | Action::FindPrevious
            | Action::SelectAllMatches
            | Action::ToggleFindOption(_)
            | Action::FocusFind(_)
            | Action::CloseFind
            | Action::SearchFiles(_)
            | Action::Rhymes => false,
            Action::Either(a, b) => a.edits() || b.edits(),
            Action::Seq(xs) => xs.iter().any(Action::edits),
            _ => true,
        }
    }
}
