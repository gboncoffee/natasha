//! Keys: how they are named, shared by every host, and what each does.
//!
//! * A typed character is named by itself: `"a"`, `"A"`, `"ç"`, `" "`.
//! * Other keys have names: `Enter`, `Backspace`, `Delete`, `Tab`, `Escape`,
//!   `Left`, `Right`, `Up`, `Down`, `Home`, `End`, `PageUp`, `PageDown`,
//!   `Insert`, `F1`…`F35`.
//! * Modifiers are prefixes, in the order `Ctrl+`, `Alt+`, `Shift+`
//!   (`Shift+` only for named keys, since it already changes characters):
//!   `"Ctrl+S"`, `"Ctrl+Shift+Z"`, `"Shift+Left"`. A key of punctuation
//!   pressed with `Ctrl` or `Alt` is named by its key: `"Alt+Comma"` (`,`),
//!   `"Alt+Shift+Period"` (`.`).

use natasha_doc::Markup;

use crate::action::{Action, FindField, FindMode, FindOption, Motion, NodeMotion, PromptKind};

const NAMED: &[&str] = &[
    "Enter", "Backspace", "Delete", "Tab", "Escape", "Left", "Right", "Up", "Down", "Home", "End", "PageUp", "PageDown", "Insert",
];

fn is_named(key: &str) -> bool {
    NAMED.contains(&key) || (key.len() >= 2 && key.starts_with('F') && key[1..].chars().all(|c| c.is_ascii_digit()))
}

/// Name of a key press event, or `None` when the press is delivered as
/// typed text instead (a printable key without Ctrl/Alt).
///
/// `key` is the key's name as reported by the host (`"ArrowLeft"` is
/// accepted for `"Left"`); letters are expected uppercase.
pub fn key_event_name(key: &str, ctrl: bool, alt: bool, shift: bool) -> Option<String> {
    let key = key.strip_prefix("Arrow").unwrap_or(key);
    let named = is_named(key);
    if !named && !ctrl && !alt {
        return None;
    }
    let mut name = String::new();
    if ctrl {
        name.push_str("Ctrl+");
    }
    if alt {
        name.push_str("Alt+");
    }
    if shift && (named || ctrl || alt) {
        name.push_str("Shift+");
    }
    name.push_str(key);
    Some(name)
}


/// The keys and what each does: editing, moving, selecting (`Shift`),
/// several cursors (`Alt+Up`, `Alt+Down`, `Escape`), undo, saving,
/// documents and links. Every typed character inserts itself.
pub const KEYMAP: &[(&str, &str)] = &[
    ("Enter", "start a new paragraph (or answer the question asked, as chosen; on a node of code, start another after it)"),
    ("Ctrl+Enter", "answer the question asked as typed, not as chosen"),
    ("Tab", "format as the \\name typed says, or indent (in code: expand the template named, or go to the next hole, or indent as its .editorconfig says; complete an answer)"),
    ("Shift+Tab", "in code: go to the hole before, or dedent the line, or the lines selected"),
    ("Backspace / Delete", "delete (a marker: its formatting; a node of code: it, with its separator)"),
    (". / '", "in a verse: separate two syllables (a space too, once scanned) / stress the syllable (\\. and \\' type them)"),
    ("Arrows, Home, End", "move; with Shift, select; with Ctrl, by words (on a node of code: to the node around, in, before or after it)"),
    ("Ctrl+Up", "in code: select the node at the cursor (again: the one around it); the arrows then go through the tree"),
    ("Ctrl+Shift+Up / Ctrl+Shift+Down", "on a node of code: swap it with the one before / after it"),
    ("Alt+W", "in code: wrap the selection in a template"),
    ("PageUp / PageDown", "go to the start of the paragraph (or of the one before) / of the next one; with Shift, select"),
    ("Alt+, / Alt+.", "in a verse: go to the start of the syllable / of the next one (with Shift, select)"),
    ("Alt+Backspace", "in a verse: join the syllable with the one before"),
    ("Ctrl+Home / Ctrl+End", "go to the start / end of the document"),
    ("Alt+Up / Alt+Down", "add a cursor above / below"),
    ("Escape", "keep one cursor (or drop the question asked, or hide the find bar)"),
    ("Ctrl+Z / Ctrl+Y", "undo / redo"),
    ("Ctrl+S / Ctrl+Q", "save / close the window (the program ends with the last one)"),
    ("Ctrl+E", "open the document as its markup, or close it"),
    ("Ctrl+N / Ctrl+P", "choose the next / previous suggestion (Up / Down for answers)"),
    ("Ctrl+U", "remove the formatting around the cursor (in code: replace what is around the node with it)"),
    ("Ctrl+Backspace / Ctrl+Delete", "delete a word"),
    ("Ctrl+A / Ctrl+L", "select everything / the line"),
    ("Ctrl+Shift+K", "delete the line"),
    ("Ctrl+C / Ctrl+X / Ctrl+V", "copy / cut / paste"),
    ("Ctrl+T", "start a new document"),
    ("Ctrl+O", "open a document by name"),
    ("Ctrl+R / F2", "rename the document (in a directory: the entry)"),
    ("Ctrl+D", "list the directory of the document (in a directory: the one holding it)"),
    ("Ctrl+Shift+L", "copy a link to the cursor's place"),
    ("Ctrl+K", "make the selection a link"),
    ("Ctrl+Space", "check or uncheck the checklist item"),
    ("Ctrl+F / Ctrl+H", "find in the document / find and replace (in a directory, Ctrl+H: show or hide the hidden entries)"),
    ("F3 / Shift+F3", "select the next / previous match of what is found"),
    ("Ctrl+Shift+F", "search the files (the documents of ~/nat, or the document's directory): the lines found in a new window, edited there and saved to their files"),
    ("Ctrl+G", "go to a section of the document (or a line: 12)"),
    ("Ctrl+Shift+O", "show or hide the outline and backlinks"),
    ("Alt+Left", "go back where the last link was followed from"),
    ("Ctrl+Shift+T", "write the blocks of code to their files (tangle)"),
    ("Ctrl+Shift+Enter", "run the block of shell in the tangle directory, its output in a new window"),
    ("F5", "run a task: a block of shell tagged task, of the document or of one linking to it"),
    ("F6", "run a shell command, its output in a new window"),
    ("F7", "list the rhymes of the word at the cursor (or selected) in a new window, from the dictionary of ~/nat"),
    ("In the output of a block of shell running: Enter", "send the line typed at its end, for it to read"),
    ("Alt+X", "run a command by its name"),
    ("In the find bar: Enter / Shift+Enter", "select the next / previous match (in the replacement: replace it; searching files: search)"),
    ("In the find bar: Ctrl+Alt+Enter / Alt+Enter", "replace every match (searching files: search and replace there) / select every match, a cursor each"),
    ("In the find bar: Alt+C / Alt+W / Alt+R", "tell capitals apart / whole words only / a regular expression (on or off)"),
    ("In the find bar: Tab / Escape", "go to the other field / hide the bar"),
    ("In a directory: Up, Down, Home, End", "go through its entries; with Shift, select"),
    ("In a directory: Right / Left, Tab", "show / hide the entries of the directory under it"),
    ("In a directory: Enter, a letter", "open the entry, as Ctrl+O would / go to the next entry starting with it"),
    ("In a directory: Ctrl+Enter", "open the entry in a new window (as a click does)"),
    ("In a directory: Backspace", "list the directory holding it"),
    ("In a directory: Ctrl+C / Ctrl+X / Ctrl+V", "copy / cut / paste entries"),
    ("In a directory: Delete / Shift+Delete", "move the entries to the trash / delete them for good, once confirmed"),
    ("In a directory: Ctrl+Shift+N / Ctrl+H", "make a new directory / show or hide the hidden entries"),
];

/// The commands run by name (`Alt+X`): their names, their keys (if any) and
/// what they do.
pub const COMMANDS: &[(&str, &str, &str)] = &[
    ("save", "Ctrl+S", "save the document"),
    ("quit", "Ctrl+Q", "close the window (the program ends with the last one)"),
    ("undo", "Ctrl+Z", "undo"),
    ("redo", "Ctrl+Y", "redo"),
    ("new-document", "Ctrl+T", "start a new document"),
    ("open-document", "Ctrl+O", "open a document by name"),
    ("rename", "Ctrl+R", "rename the document"),
    ("delete-document", "", "delete the document, once confirmed"),
    ("open-directory", "Ctrl+D", "list the directory of the document (in a directory: the one holding it)"),
    ("copy-path", "", "copy the path of the document (in a directory: of the entries selected)"),
    ("open-entry", "Enter", "in a directory: open the entry, as Ctrl+O would"),
    ("open-in-window", "Ctrl+Enter", "in a directory: open the entry in a new window"),
    ("toggle-entry", "Tab", "in a directory: show or hide the entries of the directory under it"),
    ("open-with-system", "", "in a directory: open the entry with the program the system has for it"),
    ("new-directory", "Ctrl+Shift+N", "in a directory: make a new directory"),
    ("new-file", "", "in a directory: make a new file and open it"),
    ("move-to-trash", "Delete", "in a directory: move the entries selected to the trash"),
    ("delete-for-good", "Shift+Delete", "in a directory: delete the entries selected for good, once confirmed"),
    ("toggle-hidden", "Ctrl+H", "in a directory: show or hide the hidden entries"),
    ("tangle", "Ctrl+Shift+T", "write the blocks of code to their files (tangle)"),
    ("run-block", "Ctrl+Shift+Enter", "run the block of shell in the tangle directory, its output in a new window"),
    ("run-task", "F5", "run a task: a block of shell tagged task, of the document or of one linking to it"),
    ("run-shell-command", "F6", "run a shell command, its output in a new window"),
    ("rhymes", "F7", "list the rhymes of the word at the cursor (or selected) in a new window, from the dictionary of ~/nat (pt_BR.dic and pt_BR.aff)"),
    ("interrupt", "", "interrupt the block of shell running whose output the window shows (as Ctrl+C on a terminal)"),
    ("send-eof", "", "end the input of the block of shell running whose output the window shows (as Ctrl+D on a terminal)"),
    ("toggle-tangle-on-save", "", "tangle the document whenever it is saved, or stop"),
    ("export-html", "", "write the document and those it links to as pages of HTML"),
    ("return", "Alt+Left", "go back where the last link was followed from"),
    ("make-bold", "", "make the selection bold"),
    ("make-italic", "", "make the selection italic"),
    ("make-code", "", "make the selection code"),
    ("make-link", "Ctrl+K", "make the selection a link"),
    ("make-image", "", "make the selection an image of a file (or insert one)"),
    ("link-here", "Ctrl+Shift+L", "copy a link to the cursor's place"),
    ("find", "Ctrl+F", "find in the document"),
    ("replace", "Ctrl+H", "find and replace in the document"),
    ("find-next", "F3", "select the next match of what is found"),
    ("find-previous", "Shift+F3", "select the previous match of what is found"),
    ("replace-all", "", "replace every match of what is found"),
    ("select-all-matches", "", "select every match of what is found, a cursor each"),
    ("toggle-match-case", "", "find telling capitals apart, or not"),
    ("toggle-whole-word", "", "find whole words only, or not"),
    ("toggle-regex", "", "find a regular expression, or the text as typed"),
    ("search-in-files", "Ctrl+Shift+F", "search the files: the lines found in a new window, edited there and saved to their files"),
    ("go-to-section", "Ctrl+G", "go to a section of the document (or a line)"),
    ("code-block", "", "make the line a block of code"),
    ("tangle-to", "", "set the file the block of code is tangled to"),
    ("default-language", "", "set the document's default language of blocks of code"),
    ("default-tangle-to", "", "set the file the document's blocks of code are tangled to by default"),
    ("tangle-dir", "", "set the directory the document's blocks of code are tangled in"),
    ("anchor", "", "add an anchor at the cursor"),
    ("tag", "", "tag the title or the block of code, or else the document (a tag it has: untag it)"),
    ("toggle-check", "Ctrl+Space", "check or uncheck the checklist item"),
    ("unwrap", "Ctrl+U", "remove the formatting around the cursor"),
    ("toggle-markup", "Ctrl+E", "open the document as its markup, or close it"),
    ("toggle-panel", "Ctrl+Shift+O", "show or hide the outline and backlinks"),
    ("toggle-fold", "", "fold or unfold the title, list item or block of code the cursor is in"),
    ("unfold-all", "", "unfold everything folded"),
    ("copy", "Ctrl+C", "copy"),
    ("cut", "Ctrl+X", "cut"),
    ("paste", "Ctrl+V", "paste"),
    ("select-all", "Ctrl+A", "select everything"),
    ("select-line", "Ctrl+L", "select the line"),
    ("delete-line", "Ctrl+Shift+K", "delete the line"),
    ("indent", "Tab", "indent the line of code, or the lines selected (elsewhere, insert two spaces)"),
    ("dedent", "Shift+Tab", "in code: dedent the line, or the lines selected"),
    ("select-node", "Ctrl+Up", "in code: select the node at the cursor, or the one around the node selected"),
    ("select-parent", "Up", "on a node of code: select the one around it"),
    ("select-child", "Down", "on a node of code: select the first one in it"),
    ("previous-node", "Left", "on a node of code: select the one before it"),
    ("next-node", "Right", "on a node of code: select the one after it"),
    ("delete-node", "Backspace", "on a node of code: delete it, with its separator"),
    ("add-sibling", "Enter", "on a node of code: start another after it"),
    ("raise", "Ctrl+U", "in code: replace what is around the node with it"),
    ("move-node-up", "Ctrl+Shift+Up", "on a node of code: swap it with the one before it"),
    ("move-node-down", "Ctrl+Shift+Down", "on a node of code: swap it with the one after it"),
    ("wrap", "Alt+W", "in code: wrap the selection in a template"),
    ("next-hole", "Tab", "in code: select the next hole of a template"),
    ("previous-hole", "Shift+Tab", "in code: select the hole of a template before"),
    ("document-start", "Ctrl+Home", "go to the start of the document"),
    ("document-end", "Ctrl+End", "go to the end of the document"),
    ("previous-paragraph", "PageUp", "go to the start of the paragraph (or of the one before)"),
    ("next-paragraph", "PageDown", "go to the start of the next paragraph"),
    ("previous-syllable", "Alt+Comma", "in a verse: go to the start of the syllable (or of the one before)"),
    ("next-syllable", "Alt+Period", "in a verse: go to the start of the next syllable"),
    ("join-syllables", "Alt+Backspace", "in a verse: join the syllable with the one before"),
    ("scan-verse", "", "in a verse: scan it anew, automatically, in place of the scansion it has"),
    ("toggle-auto-scansion", "", "scan verses as they are typed, or by hand only (the document tagged manual_scansion)"),
    ("single-cursor", "", "keep only the main cursor"),
    ("run-command", "Alt+X", "run a command by its name"),
];

/// The menus of the window's menu bar: each a title and its items, a label
/// and the command it runs (see [`COMMANDS`]); an empty item separates.
pub const MENUS: &[(&str, &[(&str, &str)])] = &[
    (
        "File",
        &[
            ("New", "new-document"),
            ("Open…", "open-document"),
            ("Open Directory", "open-directory"),
            ("Rename…", "rename"),
            ("Delete…", "delete-document"),
            ("", ""),
            ("Save", "save"),
            ("", ""),
            ("Tangle", "tangle"),
            ("Tangle on Save", "toggle-tangle-on-save"),
            ("Run Block", "run-block"),
            ("Run Task…", "run-task"),
            ("Run Shell Command…", "run-shell-command"),
            ("Interrupt", "interrupt"),
            ("Send End of Input", "send-eof"),
            ("", ""),
            ("Export HTML…", "export-html"),
            ("", ""),
            ("Close Window", "quit"),
        ],
    ),
    (
        "Edit",
        &[
            ("Undo", "undo"),
            ("Redo", "redo"),
            ("", ""),
            ("Cut", "cut"),
            ("Copy", "copy"),
            ("Paste", "paste"),
            ("", ""),
            ("Select All", "select-all"),
            ("Select Line", "select-line"),
            ("Delete Line", "delete-line"),
            ("Keep One Cursor", "single-cursor"),
            ("", ""),
            ("Indent", "indent"),
            ("Dedent", "dedent"),
            ("", ""),
            ("Find…", "find"),
            ("Replace…", "replace"),
            ("Find Next", "find-next"),
            ("Find Previous", "find-previous"),
            ("Replace All", "replace-all"),
            ("Select All Matches", "select-all-matches"),
            ("", ""),
            ("Search in Files…", "search-in-files"),
            ("Rhymes", "rhymes"),
        ],
    ),
    (
        "Format",
        &[
            ("Bold", "make-bold"),
            ("Italic", "make-italic"),
            ("Code", "make-code"),
            ("Make Link…", "make-link"),
            ("Make Image…", "make-image"),
            ("Block of Code…", "code-block"),
            ("Tangle Block To…", "tangle-to"),
            ("Default Language…", "default-language"),
            ("Default Tangle To…", "default-tangle-to"),
            ("Tangle Directory…", "tangle-dir"),
            ("Anchor…", "anchor"),
            ("Tag…", "tag"),
            ("", ""),
            ("Check / Uncheck", "toggle-check"),
            ("Remove Formatting", "unwrap"),
            ("Join Syllables", "join-syllables"),
            ("Scan Verse", "scan-verse"),
            ("Automatic Scansion", "toggle-auto-scansion"),
        ],
    ),
    (
        "Code",
        &[
            ("Select Node", "select-node"),
            ("Select Parent", "select-parent"),
            ("Select Child", "select-child"),
            ("Previous Node", "previous-node"),
            ("Next Node", "next-node"),
            ("", ""),
            ("Delete Node", "delete-node"),
            ("Add Sibling", "add-sibling"),
            ("Raise", "raise"),
            ("Move Node Up", "move-node-up"),
            ("Move Node Down", "move-node-down"),
            ("", ""),
            ("Wrap In…", "wrap"),
            ("Next Hole", "next-hole"),
            ("Previous Hole", "previous-hole"),
        ],
    ),
    (
        "Go",
        &[
            ("Back", "return"),
            ("Go to Section…", "go-to-section"),
            ("Start of Document", "document-start"),
            ("End of Document", "document-end"),
            ("Previous Paragraph", "previous-paragraph"),
            ("Next Paragraph", "next-paragraph"),
            ("Previous Syllable", "previous-syllable"),
            ("Next Syllable", "next-syllable"),
            ("", ""),
            ("Copy Link Here", "link-here"),
        ],
    ),
    (
        "View",
        &[
            ("Markup", "toggle-markup"),
            ("Outline and Backlinks", "toggle-panel"),
            ("", ""),
            ("Fold / Unfold", "toggle-fold"),
            ("Unfold All", "unfold-all"),
            ("", ""),
            ("Run Command…", "run-command"),
            ("", ""),
            ("Hidden Files", "toggle-hidden"),
        ],
    ),
    (
        "Directory",
        &[
            ("Open", "open-entry"),
            ("Open in New Window", "open-in-window"),
            ("Open with System", "open-with-system"),
            ("Show / Hide Contents", "toggle-entry"),
            ("", ""),
            ("New Directory…", "new-directory"),
            ("New File…", "new-file"),
            ("", ""),
            ("Copy Path", "copy-path"),
            ("Move to Trash", "move-to-trash"),
            ("Delete…", "delete-for-good"),
        ],
    ),
];

/// The key of the command `name`, if it has one.
pub fn command_key(name: &str) -> Option<&'static str> {
    COMMANDS.iter().find(|(c, k, _)| *c == name && !k.is_empty()).map(|(_, k, _)| *k)
}

/// What the command `name` does (see [`COMMANDS`]).
pub fn command(name: &str) -> Option<Action> {
    let key = |k: &str| binding(k);
    match name.trim() {
        "code-block" => Some(Action::Prompt(PromptKind::Language)),
        "anchor" => Some(Action::Prompt(PromptKind::Anchor)),
        "tag" => Some(Action::Prompt(PromptKind::Tag)),
        "make-image" => Some(Action::Prompt(PromptKind::Image)),
        "make-bold" => Some(Action::MakeSpan(Markup::Bold)),
        "make-italic" => Some(Action::MakeSpan(Markup::Italic)),
        "make-code" => Some(Action::MakeSpan(Markup::Code)),
        "single-cursor" => Some(Action::SingleCursor),
        "delete-document" => Some(Action::Prompt(PromptKind::DeleteDocument)),
        "tangle-to" => Some(Action::Prompt(PromptKind::Tangle)),
        "default-language" => Some(Action::Prompt(PromptKind::DefaultLanguage)),
        "default-tangle-to" => Some(Action::Prompt(PromptKind::DefaultTangle)),
        "tangle-dir" => Some(Action::Prompt(PromptKind::TangleDir)),
        "toggle-tangle-on-save" => Some(Action::ToggleTangleOnSave),
        "scan-verse" => Some(Action::ScanVerse),
        "toggle-auto-scansion" => Some(Action::ToggleAutoScansion),
        "export-html" => Some(Action::Prompt(PromptKind::Export)),
        "toggle-fold" => Some(Action::ToggleFold(None)),
        "indent" => Some(Action::Indent),
        "dedent" => Some(Action::Dedent),
        "unwrap" => Some(Action::Unwrap),
        "select-node" => Some(Action::SelectNode),
        "select-parent" => Some(Action::Node(NodeMotion::Parent)),
        "select-child" => Some(Action::Node(NodeMotion::Child)),
        "previous-node" => Some(Action::Node(NodeMotion::Prev)),
        "next-node" => Some(Action::Node(NodeMotion::Next)),
        "delete-node" => Some(Action::DeleteNode),
        "add-sibling" => Some(Action::AddSibling),
        "raise" => Some(Action::Raise),
        "move-node-up" => Some(Action::SwapNode(false)),
        "move-node-down" => Some(Action::SwapNode(true)),
        "wrap" => Some(Action::Prompt(PromptKind::Wrap)),
        "next-hole" => Some(Action::NextHole),
        "previous-hole" => Some(Action::PrevHole),
        "unfold-all" => Some(Action::UnfoldAll),
        "open-directory" => Some(Action::OpenDirectory),
        "copy-path" => Some(Action::CopyPath),
        "open-entry" => Some(Action::OpenEntry),
        "open-in-window" => Some(Action::OpenInWindow),
        "toggle-entry" => Some(Action::ToggleEntry(None)),
        "open-with-system" => Some(Action::OpenWithSystem),
        "new-directory" => Some(Action::Prompt(PromptKind::NewDirectory)),
        "new-file" => Some(Action::Prompt(PromptKind::NewFile)),
        "move-to-trash" => Some(Action::Trash),
        "delete-for-good" => Some(Action::Prompt(PromptKind::DeleteFiles)),
        "toggle-hidden" => Some(Action::ToggleHidden),
        "interrupt" => Some(Action::Interrupt),
        "send-eof" => Some(Action::SendEof),
        "replace" => Some(Action::Find(FindMode::Replace)),
        "replace-all" => Some(Action::ReplaceAll),
        "select-all-matches" => Some(Action::SelectAllMatches),
        "toggle-match-case" => Some(Action::ToggleFindOption(FindOption::Case)),
        "toggle-whole-word" => Some(Action::ToggleFindOption(FindOption::Word)),
        "toggle-regex" => Some(Action::ToggleFindOption(FindOption::Regex)),
        n => COMMANDS.iter().find(|(c, k, _)| *c == n && !k.is_empty()).and_then(|(_, k, _)| key(k)),
    }
}

/// What a key does.
pub fn binding(name: &str) -> Option<Action> {
    use Action::*;
    use Motion::*;
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next())
        && !c.is_control()
    {
        return Some(Insert(c.to_string()));
    }
    let either = |a: Action, b: Action| Either(Box::new(a), Box::new(b));
    Some(match name {
        "Enter" => either(Submit, either(AddSibling, Insert("\n".into()))),
        "Ctrl+Enter" => SubmitTyped,
        "Tab" => either(Expand, either(NextHole, Indent)),
        "Shift+Tab" => either(PrevHole, Dedent),
        "Backspace" => either(DeleteNode, DeleteBackward),
        "Delete" => either(DeleteNode, DeleteForward),
        "Left" => either(Node(NodeMotion::Prev), Move(Left)),
        "Right" => either(Node(NodeMotion::Next), Move(Right)),
        "Up" => either(Node(NodeMotion::Parent), Move(Up)),
        "Down" => either(Node(NodeMotion::Child), Move(Down)),
        "Ctrl+Up" => SelectNode,
        "Ctrl+Shift+Up" => SwapNode(false),
        "Ctrl+Shift+Down" => SwapNode(true),
        "Alt+W" => Prompt(PromptKind::Wrap),
        "Home" => Move(LineStart),
        "End" => Move(LineEnd),
        "Ctrl+Home" => Move(DocStart),
        "Ctrl+End" => Move(DocEnd),
        "Shift+Left" => Extend(Left),
        "Shift+Right" => Extend(Right),
        "Shift+Up" => Extend(Up),
        "Shift+Down" => Extend(Down),
        "PageUp" => Move(ParagraphUp),
        "PageDown" => Move(ParagraphDown),
        "Shift+PageUp" => Extend(ParagraphUp),
        "Shift+PageDown" => Extend(ParagraphDown),
        "Shift+Home" => Extend(LineStart),
        "Shift+End" => Extend(LineEnd),
        "Ctrl+Shift+Home" => Extend(DocStart),
        "Ctrl+Shift+End" => Extend(DocEnd),
        "Alt+Up" => AddCursor(Up),
        "Alt+Down" => AddCursor(Down),
        "Escape" => either(Cancel, either(CloseFind, SingleCursor)),
        "Ctrl+Z" => Undo,
        "Ctrl+Y" | "Ctrl+Shift+Z" => Redo,
        "Ctrl+S" => Save,
        "Ctrl+Q" => Quit,
        "Ctrl+E" => ToggleSource,
        "Ctrl+N" => NextSuggestion,
        "Ctrl+P" => PrevSuggestion,
        "Ctrl+U" => either(Raise, Unwrap),
        "Ctrl+Left" => Move(WordLeft),
        "Ctrl+Right" => Move(WordRight),
        "Ctrl+Shift+Left" => Extend(WordLeft),
        "Ctrl+Shift+Right" => Extend(WordRight),
        "Alt+Comma" => Move(SyllableLeft),
        "Alt+Period" => Move(SyllableRight),
        "Alt+Shift+Comma" => Extend(SyllableLeft),
        "Alt+Shift+Period" => Extend(SyllableRight),
        "Alt+Backspace" => JoinSyllables,
        "Ctrl+Backspace" => Seq(vec![Extend(WordLeft), DeleteBackward]),
        "Ctrl+Delete" => Seq(vec![Extend(WordRight), DeleteForward]),
        "Ctrl+A" => Seq(vec![Move(DocStart), Extend(DocEnd)]),
        "Ctrl+L" => Seq(vec![Move(LineStart), Extend(LineEnd)]),
        "Ctrl+Shift+K" => Seq(vec![Move(LineStart), Extend(LineEnd), DeleteBackward, DeleteBackward]),
        "Ctrl+C" => Copy,
        "Ctrl+X" => Cut,
        "Ctrl+V" | "Shift+Insert" => Paste,
        "Alt+Left" => Return,
        "Ctrl+T" => NewDocument,
        "Ctrl+O" => Prompt(PromptKind::Open),
        "Ctrl+R" | "F2" => Prompt(PromptKind::Rename),
        "Ctrl+D" => OpenDirectory,
        // In a directory listed, finding in it is no replacing: its hidden
        // entries show.
        "Ctrl+H" => either(Find(FindMode::Replace), ToggleHidden),
        "Ctrl+F" => Find(FindMode::Find),
        "Ctrl+Shift+F" => Find(FindMode::Files),
        "F3" => FindNext,
        "Shift+F3" => FindPrevious,
        "Ctrl+G" => Prompt(PromptKind::Section),
        "Ctrl+Shift+N" => Prompt(PromptKind::NewDirectory),
        "Shift+Delete" => Prompt(PromptKind::DeleteFiles),
        "Ctrl+Shift+L" => LinkHere,
        "Ctrl+K" => Prompt(PromptKind::LinkTo),
        "Ctrl+Space" => ToggleCheck(None),
        "Ctrl+Shift+O" => TogglePanel,
        "Ctrl+Shift+T" => Tangle,
        "Ctrl+Shift+Enter" => RunBlock(None),
        "F5" => Prompt(PromptKind::Task),
        "F6" => Prompt(PromptKind::ShellCommand),
        "F7" => Rhymes,
        "Alt+X" => Prompt(PromptKind::Command),
        _ => return None,
    })
}

/// What a key does while a field of the find bar is typed in, before what
/// it does elsewhere (see [`binding`]): `None` for those it does not take
/// (typing, deleting and moving along it edit the field; see
/// `Editor::find_edit`).
pub fn find_binding(name: &str, field: FindField, mode: FindMode) -> Option<Action> {
    use Action::*;
    let files = mode == FindMode::Files;
    Some(match (name, field) {
        ("Enter", FindField::Query) if files => SearchFiles(false),
        ("Enter", FindField::Replace) if files => SearchFiles(true),
        ("Enter", FindField::Query) => FindNext,
        ("Enter", FindField::Replace) => ReplaceOne,
        ("Shift+Enter", _) if !files => FindPrevious,
        ("Ctrl+Alt+Enter", _) if files => SearchFiles(true),
        ("Ctrl+Alt+Enter", _) => ReplaceAll,
        ("Alt+Enter", _) if !files => SelectAllMatches,
        ("Tab", FindField::Query) => FocusFind(FindField::Replace),
        ("Tab" | "Shift+Tab", _) => FocusFind(FindField::Query),
        ("Alt+C", _) => ToggleFindOption(FindOption::Case),
        ("Alt+W", _) => ToggleFindOption(FindOption::Word),
        ("Alt+R", _) => ToggleFindOption(FindOption::Regex),
        ("Escape", _) => CloseFind,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::{binding, key_event_name};
    use crate::action::Action;

    #[test]
    fn bindings() {
        assert_eq!(binding("a"), Some(Action::Insert("a".into())));
        assert_eq!(binding("ç"), Some(Action::Insert("ç".into())));
        assert_eq!(binding("Ctrl+Z"), Some(Action::Undo));
        assert_eq!(binding("Ctrl+Shift+F12"), None);
    }

    #[test]
    fn commands() {
        assert_eq!(super::command("save"), Some(Action::Save));
        assert_eq!(super::command("nope"), None);
        for (name, _, _) in super::COMMANDS {
            assert!(super::command(name).is_some(), "{name}");
        }
        for (_, items) in super::MENUS {
            for (label, name) in *items {
                assert!(label.is_empty() == name.is_empty() && (name.is_empty() || super::command(name).is_some()), "{name}");
            }
        }
    }

    #[test]
    fn names() {
        assert_eq!(key_event_name("A", false, false, false), None);
        assert_eq!(key_event_name("A", false, false, true), None);
        assert_eq!(key_event_name("S", true, false, false).as_deref(), Some("Ctrl+S"));
        assert_eq!(key_event_name("Z", true, false, true).as_deref(), Some("Ctrl+Shift+Z"));
        assert_eq!(key_event_name("ArrowLeft", false, false, true).as_deref(), Some("Shift+Left"));
        assert_eq!(key_event_name("Enter", false, false, false).as_deref(), Some("Enter"));
        assert_eq!(key_event_name("F5", false, false, false).as_deref(), Some("F5"));
        assert_eq!(key_event_name("Space", false, false, false), None);
    }
}
