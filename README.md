# Natasha

An editor of *hypertext documents* that understands what they say. A document
is text with markup, written like HTML: titles, lists, checklists, links,
anchors, emphasis and code. The editor shows it formatted and edits it in
place, and it knows what the formatting means: the document's outline, its
tasks, where its links go (and which lead nowhere), and which documents link
to it.

Code is only formatting: verbatim text in blocks (in a language, if given) or
inside the text. Blocks of code are edited as code, highlighted in their
language and indented as the `.editorconfig` of their file says
([Code](#code)); they can be written to the files they belong to
([literate programming](#literate-programming)), and blocks of shell run,
what they print shown as they print it, in a window of its own, where what
they read is typed, as in Emacs's `async-shell-command`
([Running blocks of shell](#running-blocks-of-shell)); blocks tagged `task`
are run by name, from the document and from those linking to it
([Tasks](#tasks)), and shell commands typed run so too
([Shell commands](#shell-commands)).

```bash
./install.sh                                     # build and install it in ~/.local: natasha, its menu entry, its icon
packaging/build-rpm.sh                           # or build it as an RPM for Fedora, in target/rpmbuild
cargo run -p natasha-gui                              # the editor, at ~/nat/first.nat
cargo run -p natasha-cli -- render examples/tour.nat   # the document as Markdown
cargo run -p natasha-cli -- outline examples/tour.nat  # what it means: its titles
cargo run -p natasha-cli -- tangle notes              # its code, written to its files
```

[`examples/tour.nat`](examples/tour.nat) shows every kind of markup.

## Vibecoded

Natasha was vibecoded from start to end: written entirely by an agent, to do
exactly what I need, the way I want it done. It has no plugins, no settings
and no themes to choose from, and it will not get them.

We have reached the point where software no longer needs to be extremely
extensible: just tell your agent to write the application you want, the way
you want it. Natasha may be a good place to start from for your own use, and
from there it is yours to change: if you want other colors, don't look for an
option, ask your agent to change them.

It is the same idea as [Omarchy](https://omarchy.org)'s and Curtis Yarvin's
[self-driving computer](https://graymirror.substack.com/p/toward-the-self-driving-computer).

## Documents

A document (a `.nat` file) is text with markup, written like HTML:

```html
<meta creation="2026-12-06T14:30:05-03:00"/>
<h1>A title</h1>
Text with <b>bold</b>, <i>italic</i> and <i>nested <b>bold</b></i> spans, a <a href="notes#ideas">link</a>, an <a id="here"></a>anchor and <code>code</code>.
<img src="pics/cat.png" alt="A cat, sleeping"/>
Each line of text is a paragraph.
<verse>
A verse keeps its lines
  as they are written.
</verse>
<quote>
A quoted paragraph.
<verse>
And a quoted verse.
</verse>
</quote>
<ul>
<li>an item
  <ol>
  <li>a numbered item, nested</li>
  </ol>
</li>
<li><input type="checkbox"/> a task</li>
<li><input type="checkbox" checked/> a done one</li>
</ul>
<pre lang="sh">
ls -la | grep "<natasha>"
</pre>
```

* Everything outside a tag is text, kept as written: spaces and line breaks
  too: each line of text is a paragraph, an empty line an empty one. Only
  `<` and `>` are escaped, as `&lt;` and `&gt;` (`&amp;` stands for `&`
  where it would read as one of them, `&quot;` for `"` in an attribute). A
  tag that is none of these is text.
* `<b>`, `<i>`, `<code>` and `<a href="target">` (a [link](#links), with no
  link inside it) are spans inside a line, closed on their line (a span not
  closed there is text). `<code>` is verbatim: nothing inside it is markup.
* `<a id="name"></a>` is an **anchor**, a named place of the text.
* `<img src="pics/cat.png" alt="A cat"/>` is an **image**: the picture in
  the file at `src` (relative to the document's directory; `~/x.png` is in
  the home directory), a span inside a line whose text, its `alt` (its
  `src` when it has none), describes it. That text is plain: no other span
  is inside it. PNG, JPEG, GIF, WebP and BMP pictures are shown.
* `<h1>` to `<h6>` make a line a title. `<ul>` and `<ol>` (`start="3"`) hold
  `<li>` items, one line each (`value="7"` renumbers one), with the lists
  nested in an item after its text; an item starting with
  `<input type="checkbox"/>` (`checked` when done) is a task. Spaces and line
  breaks between the tags of a list are not text.
* `<pre>` (or `<pre lang="rust">`) and `</pre>`, each alone on a line, hold a
  **block of code**: its lines, verbatim, escaped like any text.
  `tangle="src/lib.rs"` names the file it is written to (see
  [Literate programming](#literate-programming)).
* `<verse>` and `</verse>`, each alone on a line, hold a **verse** (as
  org-mode's `#+BEGIN_VERSE`): its lines, text with spans like any other,
  broken as they are written, empty ones too. A line of a verse can be
  **scanned** (`natasha_doc::verse`): `‧` (U+2027) separates its poetic
  syllables and `ˈ` (U+02C8) starts a stressed one; spaces do not separate
  syllables (`e os` is one): `ˈAs‧ˈ ar‧mas‧ˈ e os‧ ba‧ˈrões‧ as‧si‧na‧ˈla‧dos`.
* `<quote>` and `</quote>`, each alone on a line, hold a **quote** (as
  org-mode's `#+BEGIN_QUOTE`): its lines, paragraphs (text with spans, as
  any, empty ones too), and verses, each between `<verse>` and `</verse>`
  inside it.
* The first line can be the document's metadata, a `<meta …/>` tag: when it
  was created and last changed, the defaults of its blocks of code and its
  tags. It is not part of its text.
* A title, a block of code or an image can have **tags**, words saying
  what it is for, in a `tags` attribute (`<h2 tags="sidebar">`,
  `<pre tags="raw">`, `<img src="me.png" tags="favicon hidden"/>`, several
  separated by spaces); the document's are in its metadata
  (`<meta tags="no_date"/>`). See [Tags](#tags).
* A title, a list item or a block of code **folded** has `folded` on its
  tag (`<h2 folded>`, `<li folded>`, `<pre lang="sh" folded>`): what it
  holds is hidden in the editor (see [Folding](#folding)), and shown
  anywhere else.

A document is one text: a string, with its formatting as ranges over it
(`natasha_doc::text`). A block of code is a run of lines formatted as code in the
same language, going to the same file, a verse a run of lines formatted
as verse, and a quote a run of lines formatted as quoted: its paragraphs and
the lines of its verses. `natasha fmt` prints the canonical markup.

Documents written when code was a language still open: their `<pre>` and
`<pre closed>` blocks are blocks of code, and their `<code>` is code in the
text.

## What the editor understands

`natasha_doc::semantics` reads the meaning of a text from its markup:

* its **outline**: the titles, by level, each with a *slug* that is a place
  links can go to (`## Next steps` is `#next-steps`; a repeated title gets
  `-1`, `-2`…);
* its **anchors**: the explicit ones, then the slugs of its titles;
* its **tasks**: the checklist items, done or not, with the titles they are
  under;
* its **links**, and its **blocks of code** with their languages;
* counts of all that, and of its words.

`natasha_doc::index` reads every document it knows (those of `~/nat` and those
linked to from them, see [Your documents](#your-documents)), again when its
file changes, to answer what only several documents say: the **backlinks** of a document
(the links of the others to it), the links that **lead nowhere** (no such
document, anchor or line; URLs are not checked), and the **open tasks** of all of them.

In the window, `Ctrl+Shift+O` shows them beside the document: the outline,
the tasks not done, the documents linking to it and its links leading nowhere,
each a link to where it is. The status bar counts the words and the tasks
done.

## Your documents

Your documents live in **`~/nat`**. The window always opens
**`~/nat/first.nat`** (`first`), the first of them (a new one, until it is
saved); the others are reached from it by [links](#links) (`$NATASHA_HOME` stands
for the home directory when set). The window's title names the document
shown.

Other windows open on documents too (a link clicked, an entry of a
directory clicked, the output of a block of shell run), each a window like
the first: none is above the others. Closing one (or `Ctrl+Q` in it, or
`Alt+Left` from its first document) closes it alone, its unsaved changes
dropped; the program ends with its last window.

A window whose document's file (or file of text) is written elsewhere (by
another window, the lines a [search](#searching) found written, a block of
code tangled, another program) reads it again, its cursors at the same
lines and columns, when it has no changes of its own; with some, its status
bar says that saving it overwrites what was written.

Documents elsewhere are known by being linked to: those `first` links to
(`<a href="~/src/calc/index.nat">`) are offered with those of `~/nat` and what
they say counts with what those say; and, while one of them is edited, so
are the documents outside `~/nat` it links to, those they link to, and so on
(`~/src/calc/index.nat` → `./parser.nat` → `./lexer.nat`), as its links are,
saved or not. A document linked to is known before it is written, to be
opened and written. They are named by their paths (`~/src/calc/index.nat`,
`/srv/notes.nat`).

* `Ctrl+T` starts an **anonymous** document, named after the time it was
  created (`~/nat/20261206-143005.nat`, written there when saved), and enters
  it; `Alt+Left` comes back.
* `Ctrl+O` asks `Open: ` and enters the document of that name, one of `~/nat`
  (`notes`; a new one when there is none). A path (`./x`, `/a/b.nat`,
  `~/x.nat`) is opened as a link of the document goes to it: relative to the
  document's directory (`.nat` added when it has no extension).
* A file that is no document (no `.nat`), opened or followed to by a link,
  is opened as what it holds (`natasha_doc::files::Kind`):
  * **text** (UTF-8, no NUL byte: `./main.rs`, `~/LICENSE`) is one block
    of code, in the language of its extension, edited as any (see
    [Code](#code)), indented as the `.editorconfig` files over it say, and
    never left: it has no place before or after it, and nothing makes its
    lines anything else (`Backspace` at its start, `Ctrl+U`, formatting,
    tags, folding, its markup are refused). It is saved as it was written
    (its line ends, a byte order mark, a line break after its last line),
    unless its `.editorconfig` says otherwise. One not written yet
    (`./notes.txt`) is a new, empty one, written when saved;
  * a **picture** (PNG, JPEG, GIF, WebP, BMP) is shown in the window, as
    large as it is, at most as large as the window, and not edited; the
    status bar says its size;
  * a **directory** is listed, an entry a line, as a file manager lists
    it (see [Directories](#directories));
  * anything else (a PDF, a video) is opened by the program the system
    has for it, `xdg-open`, apart from the window: forked twice, it is
    neither waited for nor kept.

  `Alt+Left` comes back from them as from a document; a file of text, a
  picture or a directory is not renamed, deleted, tangled nor exported as
  a document is.
* `Ctrl+R` asks for a **name**: `ideas` makes the document `~/nat/ideas.nat`
  (saved there, its old file in `~/nat` removed). A name that is taken is
  refused, and `first` keeps its name. A path names a document anywhere
  (relative to the document's directory).
* `delete-document` (File, Delete…) asks `Delete the document? (y/n)`:
  answered yes, it deletes the document's file, for good, and goes back to
  the document it was visited from (or `first`). A document not saved yet
  has no file and is only left; `first` is not deleted.
* `creation` is set when a document is created, and `modification` when it
  is saved with its text or other metadata changed; the status bar shows them.

A line is asked for in a box in the middle of the window, over the document.
While it is, typing, deleting and the horizontal motions edit it (with
`Ctrl`, by words; with `Shift`, they select in it); `Enter` answers it and
`Escape` drops it.

What it can be is offered below it, matched **fuzzily** as in a fuzzy finder
(`prtd` matches `projects/today`), the best match selected: the documents
known to open (the last changed first), each with the text of its first
title, which is matched too (`Plan` finds `projects/today` when that is its
first title), and, to link to, those documents and
the places of this one (after `#`, the places of the document named before
it); languages of code. `Up` and `Down` (or `Ctrl+N` and `Ctrl+P`) choose a
match, `Tab` completes the line to it and `Enter` answers with it;
`Ctrl+Enter` answers with the line as typed (a new document whose name
matches others).

A match need not be chosen: `Up` from the first one chooses none (and
`Down` from the last), and `Enter` then answers with the line as typed.
Asked for a path or a directory (`Image: `, `Tangle to: `, `Default tangle
to: `, `Tangle directory: `, `Export to: `), or a new name, which any text
can be, none is chosen as the line is typed: what is offered first (the
directory it has, `~`) is chosen only while nothing is typed, so that
typing `~` answers `~`, though `~/nat` is offered; `Down` chooses the first
match and `Tab` completes the line to it. Asked for something to choose
among (a document, a target, a command, a language, a tag), the best match
is chosen as the line is typed, but for a path (`/`, `~`, `./`, `../`),
which answers as typed too: `Ctrl+O`, `~/src/`, `Enter` lists `~/src`.

A **path** is completed a directory at a time: asked for one, or, to open,
rename or link to, as one is typed (`/`, `~`, `./`, `../`), what is
offered is what the directory typed so far holds, and only that (not what
its directories hold), matched by the name typed after it: `~/Pic`, then
`Tab`, is `~/Pictures/`, and what `~/Pictures` holds is offered then. A
directory ends with `/`; hidden files are offered once a `.` starts the
name. Asked for a picture, only pictures and directories are offered, and
for a directory, only directories; a relative path is relative to the
document's directory (a file tangled to, to its tangle directory).

A question of yes or no (`(y/n)`) has no line to type: `y` answers yes at
once, and `n`, or anything else typed, no. Its answers are offered as
matches are, no chosen at first: `Up` and `Down` choose and `Enter`
answers.

The mouse does as well: a click on the line places its cursor there, a
click on a match (or an answer) answers with it, the wheel over the box
chooses among the matches, and a click anywhere else drops the question;
while it is asked, the rest of the window takes no clicks.

The menu bar at the top of the window (File, Edit, Format, Code, Go, View) has
the commands of the keys, each shown with its key.

A right click shows a menu of what can be done with what it is on
(`natasha_editor::Editor::menu`), each item with its key, if any:

* on a link: follow it (open it in the browser, a URL), copy where it goes;
* on an image, its text or its picture: copy the path of its file, tag it;
* on a title: copy a link to it (`notes#next-steps`), tag it;
* in a block of code: run it (a block of shell), the file it is tangled
  to, tag it, tangle; select its node, raise it, wrap it in a template
  (see [Its structure](#its-structure));
* on a task: check or uncheck it; in a verse, join the syllable with the
  one before, scan the verse anew, find the rhymes of the word (see
  [Rhymes](#rhymes));
* anywhere in the text, as well: paste, select everything, remove the
  formatting there (saying which: `Remove Bold`, `Remove Link`,
  `Make Plain Paragraph`…), add an anchor and copy a link to the place;
* on the text selected (which stays selected): cut, copy and paste, and
  make it bold, italic, code, a link or an image, as far as it can be (in
  code, select its node and wrap it in a template);
* in the markup: cut, copy, paste, select everything, close it;
* beside the column of the text: the document's commands (new, open,
  rename, save, tag, tangle, export, the outline and its markup, back).

Elsewhere, the click places the cursor there first, inside the formatting
of the character clicked. In the panel, a title can be linked to and a
task checked the same way.

`Alt+X` asks `Command: ` and runs a command by its name, chosen the same way:
what the keys do (`save`, `rename`, `toggle-panel`, `select-node`, `raise`,
`wrap`…, each shown with its key)
and a few that have no key (`code-block`, `anchor`, `make-bold`, `make-italic`,
`make-code`, `make-image`, `toggle-fold`, `unfold-all`, `single-cursor`,
`delete-document`, `tangle-to`, `default-language`, `default-tangle-to`,
`tangle-dir`, `toggle-tangle-on-save`, `tag`, `export-html`, `replace-all`,
`select-all-matches`, `toggle-match-case`, `toggle-whole-word`,
`toggle-regex`).

### Links

A link goes to a place of a document. Clicking its text follows it: to
another document (or file), in a **window of its own**, at that place, this
one staying in its window (`Alt+Left` from it closes it); to a place of
this one, here, `Alt+Left` going back to where the cursor was. Its menu
(a right click) follows it here too (Follow Link), or in a new window.
A document (or file) a window shows already opens in no other: that
window is **raised** over the others, the one focused last of several,
and goes to the place, as a link followed in it would (`Alt+Left` going
back to where its cursor was; a link to no place leaves it where it is),
whatever asked for it (a link, an entry of a directory, a line found in
the files). The status bar of the window followed from says so.
Targets:

| Target | Place |
|---|---|
| `notes` | the start of `~/nat/notes.nat` |
| `notes#ideas` | the anchor `ideas` of `notes`, or its title whose slug is `ideas` |
| `notes@12` | the start of its line 12 (counting from 1) |
| `notes@12.5` | character 5 of its line 12 |
| `#ideas`, `@3.5` | a place of the document of the link |
| `./other`, `/a/b.nat` | a document by its path (relative to the document of the link) |
| `https://example.com/a`, `mailto:me@example.com` | a URL: out of Natasha, opened in the browser |

`Ctrl+Shift+L` copies the target of the cursor's place (`notes@2.14`), and
`Ctrl+K` asks for a target and makes the selected text a link to it (without
a selection, it inserts the target as a link to itself): `Ctrl+K`, then
`Ctrl+V`, links to the place copied.

### Images

An image is made as a link is: `make-image` (Format, Make Image…) asks
`Image: ` for the path of its file, offering the pictures next to the
document, a directory at a time (see the paths above), and makes the selected text an image of it, that text describing
it; without a selection, it inserts the path as the text of an image of it.
`\image`, then `Tab`, asks the same where it is typed.

### Directories

A directory opened (`Ctrl+O ~/src/`, a link to `./src`; `Ctrl+D`, the
directory of the document, its file selected) is **listed**, as a file
manager lists it, an entry a line: directories first, then the rest, each
in the order of their names (capitals or not), and, first of all, `..`, the
directory holding it. Hidden entries (`.git`, `.env`) show once asked for:
`Ctrl+H` (View, Hidden Files), and so in the directories listed next, until
asked again.

On the left of a line is the name of its entry, as `ls -lF --color` writes
it: colored as `$LS_COLORS` says (without it, as GNU's `dircolors` does by
default), followed by what tells what it is (`/` a directory, `*` a file
anyone can run, `|` a fifo, `=` a socket) and, a symbolic link, by where it
points (`lib -> ../lib/`, what it points to colored as what it is). On the
right, in columns: its permissions, in octal and as `ls -l` writes them
(`0755 drwxr-xr-x`), its size as `ls -h` writes it (`4.0K`; a directory's,
how many entries it has) and when it changed (`2026-12-11 14:30`). The
listing is read again every two seconds, and once something is done in it.

The button on the left of a directory's name shows its entries under it,
set in (a tree, as in the side bar of an IDE), or hides them; so do `Tab`,
and `Right` and `Left` (`Right` again goes to its first entry, `Left` on an
entry to the directory holding it).

* `Up` and `Down` go through the entries (`Home` and `End` to the first and
  the last, `PageUp` and `PageDown` ten at a time), selecting the one the
  cursor is on; with `Shift`, every one from where the selection started.
  `Ctrl+A` selects them all and `Escape` keeps the cursor's. A letter goes
  to the next entry starting with it.
* `Enter` **opens** the entry of the cursor as `Ctrl+O` would: a
  document, a file of text, a picture, the listing of a directory, or,
  anything else, with `xdg-open`; `Alt+Left` comes back to the listing, as
  it was. A click on an entry, or `Ctrl+Enter` (Directory, Open in New
  Window), opens it so in a **window of its own**, the listing staying in
  this one (`..` too: the directory holding it, listed in another window;
  hidden entries shown there as here), or raises the window showing it
  already (see [Links](#links)); `Alt+Left` from its first document
  closes it, unsaved changes dropped. `Backspace` lists the directory
  holding it (back to its listing, as it was, when it was visited from
  it). `Ctrl`+click selects an entry too (or no longer), `Shift`+click
  every one up to it, and a right click shows the menu of what can be done
  with it (on no entry, with the directory).
* `Ctrl+C` copies the entries selected and `Ctrl+X` cuts them; `Ctrl+V`
  pastes them where they go: in the directory of the cursor, beside its
  file, or, without a cursor, in the directory listed (its entries shown).
  Copied, they are copied there whole (links as links; a name taken, as
  `a copy.txt`), and can be pasted again; cut, they are moved there, once.
  Their paths go to the clipboard too, and they are pasted, in any window,
  while it still has them. Copying, moving and deleting run apart from the window, one at
  a time; the status bar says how it went, and what was made is selected.
* `Delete` moves the entries selected to the **trash**, freedesktop.org's,
  where the desktop's file managers find them and put them back
  (`~/.local/share/Trash`, or that of the device they are on);
  `Shift+Delete` asks `Delete for good? (y/n)` and, answered yes, deletes
  them for good.
* `Ctrl+R` (or `F2`) renames the entry of the cursor, starting from its
  name (the cursor before its extension); a name taken is refused.
  `Ctrl+Shift+N` asks for the name of a new directory and `new-file`
  (Directory, New File…) for that of a new file, made empty and opened;
  both where pasting would put them.
* `open-with-system` (Directory, Open with System) opens any entry with
  `xdg-open`, and `copy-path` copies the paths of the entries selected (in
  a document, that of its file).

A directory is not edited: what edits a document (saving, undoing,
formatting, tangling) is refused in it, and what is done in it is done
nowhere else.

## Editing

Text is edited in place, as in a word processor: each line of text is a
paragraph (`Enter` starts a new one; an empty line is an empty paragraph),
and spaces are kept. Paragraphs, titles and list items are justified, the
last line of each (or its only one) on the left; code and verses are not.
The document
is a column in the middle of the window. All the text is one piece:
moving, selecting, deleting words or lines and several cursors go through
bold text, titles, lists and code as through plain text. `PageUp` and
`PageDown` go by paragraphs: to the start of the text of a paragraph, a
title or a list item (empty ones are passed over), and in a block of code
or a verse, of a run of lines after an empty one (a stanza).

* Formatted text shows formatted, its markup hidden: titles larger, bold and
  italic text as such, code in a monospace font, list items with a bullet,
  their number or a box, a verse set in from the left, a quote too, a bar
  on its left (its verses set in further), an image's picture
  above the text of its line (as large as it is, at most as wide as the
  column; a line saying so when its file does not read as one) and its text
  in italics, in color. A verse, a block of
  code or a title with no text shows what it is (`verse`, `code`, `title`),
  dimmed, so that it is still seen. The markers (`*` around bold text, `/`
  around italic text, `` ` `` around code, `[`…`](target)` around a link,
  `![`…`](path)` around an image,
  `#1`… before a title, `1. ` before a numbered item, `⚓name` for an
  anchor) show only while the cursor is on them; a bullet item always shows
  its dot, a task its box, and clicking the box checks or unchecks it
  (`Ctrl+Space` at the cursor).
* Typing a marker is only typing it (`*` is a star): formatting is started
  by its name after a backslash, then `Tab` (a prefix of the name is enough,
  `\bo`; `Ctrl+N` and `Ctrl+P` choose among several, or a click on one
  takes it):

  | Typed | Where | Tab gives |
  |---|---|---|
  | `\bold`, `\italic`, `\code` | anywhere in the text (not inside a span of the same kind, nor an image) | an empty span, the cursor inside |
  | `\link` | anywhere in the text (not inside a link, nor an image) | asks for a target and inserts a link to it, whose text is the target |
  | `\image` | anywhere in the text (not inside an image) | asks for the path of a picture and inserts an image of it, whose text is the path |
  | `\anchor` | anywhere in the text (not inside an image) | asks for a name and adds an anchor there |
  | `\tag` | anywhere in the text | asks for a tag and gives it to the image, the title or the block of code, or else to the document (see [Tags](#tags)) |
  | `\block` | alone at the start of a line | asks for a language (or none) and makes the line code |
  | `\verse` | alone at the start of a line, or of a paragraph of a quote | the line becomes a verse (in the quote) |
  | `\quote` | alone at the start of a line | the line becomes a quote |
  | `\title`, `\h1`… `\h6` | alone at the start of a line | the line becomes a title |
  | `\item`, `\numbered`, `\check` | alone at the start of a line (indented by two spaces per level) | the line becomes a list item, numbered item or task |

  Text already written is made bold, italic or code by selecting it, then
  Bold, Italic or Code in the Format menu (or the menu of a right click;
  `make-bold`, `make-italic`, `make-code`): text of one line, not in code
  nor already formatted so, nesting with the formatting around it (code
  holds no other: the bold and italic in it go).

* Deleting a marker removes its formatting, keeping the text: `Backspace`
  right after an opening or closing marker, `Delete` right before one,
  `Backspace` at the start of a formatted line. `Ctrl+U` removes the
  innermost formatting around the cursor (a span, an anchor, the line's:
  of a verse in a quote, only the verse's).
  Deleting the whole text of a span from inside it (a link's, an image's,
  a bold word's) leaves the span, empty, with the cursor in it, so that its
  text can be typed again: an empty span (one started by its name too)
  goes once no cursor is in it.
* `Enter` in a list item starts the next one (numbered one more, its box
  empty), and in an empty item ends the list; in a title it goes on in a
  paragraph, and in a span it closes the span and opens it again in the new
  paragraph.
* A title holds its section (the lines after it, up to the next title of
  its level or a higher one), a list item the items nested in it, and a
  block of code its lines after the first: they can be **folded**, see
  [Folding](#folding).
* Code is verbatim: no formatting starts inside it. In a block of code,
  `Tab` indents and `Enter` keeps the indentation of the line (see
  [Code](#code)); in code in the text, `Tab` inserts two spaces.
  `Enter` in a block of code always goes on in the block, empty lines too.
  `Backspace` at the start of a line of code joins it with the line before,
  and at the start of the block makes the line text again.
* A verse is text broken in lines: `Enter` in it breaks the line and goes on
  in the verse, empty lines too (between its stanzas), and its lines are on
  the left, each as it is typed (a line too long for the column wraps, on
  the left too). `Backspace` at the start of a line of it joins it with the
  line before, and at the start of the verse makes the line text again.
* A quote is paragraphs and verses: `Enter` in it goes on in it (in a verse
  of it, in the verse), empty lines too. `Backspace` at the start of a
  paragraph of it joins it with the line before when that one is in the
  quote, and at the start of a verse of it, with the line before when
  that one is of the verse; else, the line leaves it: a verse in a quote
  becomes a paragraph of the quote, and a paragraph of a quote, text
  again.
* A verse is scanned as it is typed, by the rules of Portuguese
  (`natasha_doc::scansion`): its words are cut into syllables as their
  spelling divides them, the stressed syllable of each is stressed (by its
  accent, else by how the word ends; articles, prepositions, unstressed
  pronouns and conjunctions of one syllable are not), and words are not
  joined: a vowel ending a word and one starting the next are two
  syllables, a sinalefa being the poet's to make. Typed, `As armas e os
  barões assinalados` is `As‧ˈ ar‧mas‧ e‧ os‧ ba‧ˈrões‧ as‧si‧na‧ˈla‧dos`,
  eleven syllables; `e‧ os` joined by hand, ten. What is scanned by hand
  stays as it is while the line is typed on and edited: `.` separates two
  poetic syllables and `'` stresses the syllable the cursor is in (`'`
  again unstresses it); `Backspace` after a dot or `Delete` before one
  joins its two syllables (stressed when either was); `Alt+Backspace` joins
  the syllable with the one before (`join-syllables`): a sinalefa, a
  dieresis, a syneresis the rules do not make, a stress moved. The scansion of the rest follows the words typed and
  deleted (a place scanned by hand is one whose scansion was not what the
  rules made of the line before the edit). A line without scansion (written
  so, or pasted) is scanned whole once edited. `scan-verse` (Format, Scan
  Verse; in a verse, its right-click menu) scans the verses of the cursors
  anew, by the rules, in place of the scansion they have, by hand too (one
  step to undo).
* A document tagged `manual_scansion` (`toggle-auto-scansion`, Format,
  Automatic Scansion, tags it or untags it) has its verses scanned by hand
  only, with `.` and `'`: once a line of a verse is scanned, a space
  separates syllables too (not when the syllable has only spaces so far,
  after a separator or at the start of a line, nor right before a
  separator), so that `'As 'ar.mas 'e os ba.'rões as.si.na.'la.dos` is the
  first line of *Os Lusíadas* but for `e· os`, one syllable across two
  words: `Backspace` after its dot joins them.
* In a verse, a period or an apostrophe is typed after a backslash (`\.`,
  `\'`, which takes the backslash out); in code, `.`, `'` and spaces are
  themselves. The syllables show apart, a dot between them, and the letters
  of the stressed ones in color; over each syllable counted, small, its
  place in the line (1 to 10 over a decasyllable), and on the right of the
  verse, each scanned line counts its syllables up to its last stressed one
  (all of them when none is): 10 for that one. The cursor goes on each side
  of a dot; a stress is not a place of the cursor nor a character to
  delete: text typed at the start of a stressed syllable is in it. `Alt+,`
  goes to the start of the syllable (of the one before, when there already,
  on the line before at the start of a line), `Alt+.` to the start of the
  next one (with `Shift`, they select): with the cursor anywhere in `os`,
  `Alt+Backspace` makes `e· os` one syllable again.
* Formatting is not made of pieces of text but of ranges over one text, so
  where a span starts or ends there are several places for the cursor: `a |*b*`
  is outside the span and `a *|b*` inside it. Moving right from inside a span,
  the cursor stops before its closing marker and then after it. A title or a
  list item has a place before it too, outside of it: text typed there is a
  plain line of its own before it, `Delete` deletes from the line and
  `Backspace` nothing (what is before it is another line).
* A block of code, a verse or a quote has a place before it and one after
  it, outside of it, each in the gap between the block and what is around it:
  the cursor shows there as a line across the gap. The arrows go through
  them (`Down` from its last line is after it) and a click on a gap places
  the cursor there. Text typed there is prose, a plain line of its own
  before or after the block; `Enter` after a block starts an empty line
  after it. After a block, `Backspace` deletes the end of the block, and
  before it, `Delete` the start of the block; the other way, they delete
  nothing (what is there is another line).
* `Ctrl+E` opens the whole document as its markup, its metadata line first,
  the cursor at the same place: every keystroke reads it again and, when it
  reads, the document follows; markup that does not read keeps the last
  valid version and says why. `Ctrl+E` again closes it, the cursor at the
  same place of the text. Editing the metadata there changes the document,
  as editing its text does.
* There can be several cursors, each possibly selecting text; typing,
  deleting and moving apply to all of them. An action undoes as one step,
  and so does typing until the cursor moves; undo brings the cursors back.

### Code

A block of code is edited as code:

* Its text is **highlighted** in its language (`natasha_syntax`, by
  tree-sitter): keywords, strings, comments, numbers, functions, types…
  each in a color of its own. Its language is the one it names, or the
  document's (`lang`), or else that of the extension of the file it is
  tangled to (`Cargo.toml`, with none named, is TOML). Languages:
  `bash` (`sh`, `zsh`, `dash`, `ksh`), `c`, `cpp`, `css`, `diff`, `go`,
  `haskell`, `html`, `java`, `javascript`, `json`, `lua`, `markdown`,
  `python`, `ruby`, `rust`, `sql`, `systemverilog`, `toml`, `typescript`
  (`tsx`) and `yaml`, by those names or their usual short ones (`rs`,
  `py`, `js`, `sv`…); code of another language inside it (the script and
  the style of a page of HTML, the blocks of code of Markdown) is
  highlighted in its own. Another language (`text`) shows as it is. A file
  of text opened is one block of code, in the language of its extension
  (see [Your documents](#your-documents)).
* It is indented as the **`.editorconfig`** files say (`natasha_doc::editorconfig`,
  see [editorconfig.org](https://editorconfig.org)) of **its file**: the
  one it is tangled to, or, for a block tangled to none, a file of its
  language in the document's tangle directory (`block.rs` there; see
  [Literate programming](#literate-programming)), so that its project's
  `.editorconfig` holds for it; for a file of text opened, the file itself. They are read again as they change. Without
  them (or a document without a directory yet), a level is two spaces and
  a tab four columns wide.
  * `indent_style`, `indent_size`: `Tab` inserts a level, a tab or spaces
    up to the next level; with a selection over several lines, it adds a
    level at the start of each of them (but the empty ones). `Shift+Tab`
    (`dedent`) takes one away from the line, or from each line selected (a
    tab, or as many spaces as a level has). `Backspace` in an indentation
    of spaces (only spaces before the cursor on its line) deletes back to
    the level before.
  * `tab_width`: how wide a tab shows.
  * `max_line_length`: a line across the block at that column.
  * `end_of_line`, `trim_trailing_whitespace`, `insert_final_newline`,
    `charset`: how its file is written when tangled (see
    [Literate programming](#literate-programming)).
* `Enter` keeps the indentation of the line: the new line starts with its
  spaces and tabs (as far as the cursor).

`indent` and `dedent` (Edit, Indent and Dedent) are `Tab` and `Shift+Tab`
by name. While the markup is open (`Ctrl+E`), nothing is highlighted, and
`Tab` inserts two spaces.

#### Its structure

A block of code is also edited by its **structure**, as tree-sitter reads
it in its language (`natasha_syntax::Tree`): its text stays what is edited, its
tree a guide. Only the named nodes count (an `if`, a call, an argument, not
the keywords and the punctuation between them), never the whole block,
and nodes one inside the other with the same text are one (a call and its
statement, the `statement_or_null` → `statement` → `statement_item` of
SystemVerilog). Code that does not parse still has a structure, as far as
it parses.

* `Ctrl+Up` (`select-node`) selects the node at the cursor (the smallest
  holding the selection; right after a name, the name), and again the one
  around it. The selections are then **on nodes**: `Up` goes to the node
  around, `Down` to the first one in it, `Left` and `Right` to the ones
  before and after it (past the first or the last, to the one around),
  and `Up` from the outermost leaves the tree. `Backspace` and `Delete`
  delete the node with the separator of its list (`g(a, b, c)` without
  `b` is `g(a, c)`) or, alone on its lines, its lines, and select the one
  before it; `Enter` starts another after it, past the separator of its
  list (`, ` between arguments, a line break between statements), the
  cursor there. Any other action leaves the nodes: typing replaces the
  node, as any selection.
* `Ctrl+U` (`raise`) **raises** the node selected, or that of the cursor:
  it replaces what is around it (`foo(x + 1)` becomes `x + 1`), its lines
  moved to the indentation of what it replaces. What it replaces is the
  nearest node around it that, replaced by it, parses as well as the code
  did, with it a node there (the arguments of `f(x)` are not replaced:
  `fx` is a name), and in Rust, Go, C and SystemVerilog one of its own
  category first (an expression around an expression, a statement around
  a statement). With nothing to raise, `Ctrl+U` removes the formatting
  around the cursor, as in the text (on nodes, it does nothing).
* `Ctrl+Shift+Up` and `Ctrl+Shift+Down` (`move-node-up`,
  `move-node-down`) swap the node selected with the one before or after
  it; it stays selected.
* A word typed in code that names a **template** of its language,
  then `Tab`, becomes the template: `if` becomes `if cond { body }`, its
  **holes** (`cond`, `body`) shown apart and the first one selected. `Tab`
  (`next-hole`) selects the next hole of the block, `Shift+Tab`
  (`previous-hole`) the one before; typing fills it, and a hole filled is
  no longer one. Only a whole name expands, so that a name typed in a hole
  is not taken for a template: with no template there, `Tab` goes to the
  next hole, and with no hole left, it indents. Undo brings the holes back.
* `Alt+W` (`wrap`) asks `Wrap in: ` for a template and wraps the
  selection (or the node selected) in it: what is selected goes in its
  hole for it (the body of an `if`, the value of a `match`), its lines
  moved to its indentation.

The templates are `natasha_syntax::templates`, written as text with holes
(`if ${cond} {\n\t${=body}\n}`: a tab is a level of indentation, as the
`.editorconfig` says, and `${=body}` the hole what is wrapped goes in).
Rust, Go, C and SystemVerilog have them (and the categories and the
separators of their lists, `natasha_syntax::langs`):

* Rust: `let`, `letmut`, `if`, `iflet`, `else`, `match`, `arm`, `for`,
  `while`, `whilelet`, `loop`, `fn`, `struct`, `enum`, `impl`,
  `impltrait`, `trait`, `mod`, `test`, `closure`, `Some`, `Ok`, `Err`,
  `dbg`;
* Go: `if`, `iferr`, `else`, `for`, `fori`, `forr`, `switch`, `case`,
  `func`, `method`, `struct`, `interface`, `var`, `defer`, `go`;
* C: `if`, `else`, `for`, `while`, `do`, `switch`, `case`, `fn`, `main`,
  `struct`, `enum`, `typedef`, `include`, `define`;
* SystemVerilog: `module`, `always_ff`, `always_comb`, `always_latch`,
  `initial`, `begin`, `if`, `else`, `case`, `for`, `foreach`, `function`,
  `task`, `assign`, `logic`, `generate`.

The other languages are gone through, edited and raised by their
structure all the same, with no templates. The Code menu has these
commands, and the menu of a right click in a block of code selects the
node, raises it and wraps it.

### Folding

A line holding others (`natasha_doc::folds`) can be folded: a title its
section, a list item its nested items, a block of code its lines but the
first. Folded, what it holds is hidden, an ellipsis after the line (`…`,
which unfolds it when clicked). A triangle on the left of the line (of
its bullet, number or box) folds or unfolds it: pointing right while it is
folded, and down, while the pointer is on the line, when it is not.
`toggle-fold` (View, Fold / Unfold, or the menu of a right click: Fold
Section, Fold Nested Items, Fold Block) unfolds the line of the cursor,
folded, or else folds the innermost one holding it; `unfold-all` unfolds
everything.

Whether a line is folded is the document's: it is written in it
(`<h2 folded>`), so the document opens as it was left, and folding or
unfolding is an edit (undone as one, saved as one). Its export, its
Markdown and its tangled code have it all.

No cursor is where nothing shows: folding moves the cursors in what is
hidden to the end of the line folded, and going to a place in it (a link,
the outline) unfolds it. An edit reaching into it unfolds it too: `Enter`
(or text with line breaks) on a folded line unfolds it, then breaks the
line, and `Delete` at its end (or `Backspace` at the start of the line
after what it holds) only unfolds it, what it would join showing first.

### Searching

`Ctrl+F` (`find`, Edit, Find…) shows the **find bar**, as a browser or VS
Code shows theirs: a row under the menu bar, its query typed (what is
selected in the document, when it is on one line, or else the last query
of any window, all of it selected). Every match of the query is found as it
is typed and highlighted, the first one from the cursor selected (and
scrolled to); the bar says which of how many it is (`3 of 12`). `Enter` and
`Shift+Enter` in the bar (`F3` and `Shift+F3` anywhere, `find-next` and
`find-previous`) select the next match and the one before, past the last
to the first. What is searched is what the document says, its text, not its
markup (`<b>` is not found; `wild ferret` is, across `wild <b>ferret</b>`),
nor the scansion of its verses (`armas` finds `ar‧mas`); while its markup is
open (`Ctrl+E`), the markup is. A match in what is folded unfolds it once
selected.

Its options are buttons beside the query, and keys while it is typed:
`Aa` (`Alt+C`, `toggle-match-case`) tells capitals apart, `ab` (`Alt+W`,
`toggle-whole-word`) finds whole words only and `.*` (`Alt+R`,
`toggle-regex`) reads the query as a regular expression (the `regex`
crate's; one that is not says why, in red). `Alt+Enter`
(`select-all-matches`) puts a cursor on each match, the document then
having the keys, so that typing replaces them all.

`Ctrl+H` (`replace`, Edit, Replace…; in a directory listed, `Ctrl+H` still
shows its hidden entries) shows the bar with a **replacement** under the
query (the button on the left of the query shows or hides it): `Enter` there
replaces the match selected and selects the next one, and `Ctrl+Alt+Enter`
(`replace-all`, the button `All`) replaces every match, one step to undo;
a regular expression's groups are named in the replacement (`$1`,
`${name}`). Formatting stays: a match in bold is replaced in bold. A
document tagged `read_only` is searched, but not replaced in.

`Tab` goes from a field of the bar to the other; a click in the document
leaves it the keys, the bar still shown and its matches still highlighted;
`Escape` hides the bar (in the document too, before it keeps one cursor).

`Ctrl+G` (`go-to-section`, Go, Go to Section…) asks `Go to: ` and goes to a
**section** of the document: its titles are offered in order, each with
those it is under (`Editing › Code`, matched too), two of the same title
told apart by their lines (`Code (@40)`), the section of the cursor chosen
first. A line typed (`12`, `@12.5`) or an anchor (`#ideas`) is gone to as a
link goes there; `Alt+Left` comes back.

`Ctrl+Shift+F` (`search-in-files`, Edit, Search in Files…) shows the bar to
**search the files**: from a document of `~/nat` (or a file there, or a
document not written yet), the documents of `~/nat` and those known by
links from them (`~/nat/shell` too, see [Your documents](#your-documents));
from anything outside `~/nat` (a document, a file of text, a directory
listed, a picture), its directory and those in it, recursively: its
documents and its files of text (but those hidden, those `.gitignore` and
`.ignore` files ignore, files of more than 2 MB and anything that is not
text). The bar says where (`in ~/src/calc`). A document's text is
searched, as in the find bar; a file of text's lines as they are written.
`Enter` searches (apart from the window; the status bar says so), and
what is found opens in a **window of its own**, as Emacs's `grep` shows
it: the query, where and how much it found, then, for each file, a title
linking to it and its lines found, each with its number, a link to it
(clicked, the file opens there, in a window of its own, or the window
showing it goes there), and its text, the
matches highlighted (`F3` goes through them):

```text
“ferret” in ~/nat: 3 lines in 2 documents
notes
2: A bold ferret sleeps.
9: ferrets everywhere
~/src/calc/main.rs
40:     let ferret = 1;
```

At most 1000 lines are found (it says so). As with Emacs's `wgrep`, **the
text of the lines found is edited there**, and saving (`Ctrl+S`) writes the
lines changed to their files, each as it is written: a document's text with
what changed only (the formatting around it kept, its `modification` time
set), a file of text with its line breaks, byte order mark and
`.editorconfig` as they were. A line that changed in its file since it was
found is not written, nor are those of a document tagged `read_only` (the
outputs of blocks of shell); the status bar says which (`wrote 7 lines in
3 files; not written: notes@12 changed since the search`). The rest of the
window is read-only: its titles fold, as any. To **replace in many files**,
`Ctrl+H` there replaces in the lines found (the query of the search typed
already), then `Ctrl+S` writes them; or, in the bar of the search, a
replacement typed (`Tab`, or the button on the left of the query) and
`Ctrl+Alt+Enter` (the button `Replace in Files`) searches and replaces in
the window of what is found, which `Ctrl+S` then writes.

### Rhymes

`F7` (`rhymes`, Edit, Rhymes; in a verse, its right-click menu) finds the
rhymes of the word selected, or else of the word at the cursor (or of the
last one before it on its line; the scansion of a verse aside), and shows
them in a new window: a document without a name, its title
`Rhymes of “amor”`, how many there are (`-or: 2122 words of the
dictionary, 21502 forms of others`), then the words of the dictionary and
the forms of other words (inflected or derived: plurals, verbs,
augmentatives…; the 10000 of fewest syllables), each by their number of
syllables, in the order of the alphabet, a word a line. Two words rhyme when they sound
alike from their stressed vowel to their end, as their spelling says
(`natasha_doc::rhymes`): `ç`, `ss` and `c` before `e` alike, an `s`
between vowels as `z`, an `l` ending a syllable as `u` (`mel` and `céu`),
a final `e` as `i`, `am` as `ão`; an `e` or an `o` stressed without an
accent rhymes with the open ones and the closed ones, `é` and `ê` not with
each other. Names (capitalized) and forms with a pronoun after a verb
(`amá-lo`) are left out.

**Rhymes need a dictionary, which does not come with Natasha:** VERO, the
dictionary of Portuguese (Brazil) of LibreOffice (LGPLv3 or MPL), its words
and their affixes as `pt_BR.dic` and `pt_BR.aff` in `~/nat` (the directory
of the documents). Without them, `F7` says where they go. To download them:

```
curl -o ~/nat/pt_BR.dic https://raw.githubusercontent.com/LibreOffice/dictionaries/master/pt_BR/pt_BR.dic
curl -o ~/nat/pt_BR.aff https://raw.githubusercontent.com/LibreOffice/dictionaries/master/pt_BR/pt_BR.aff
```

Every form their affixes make of their words is read (about ten million),
apart from the window: rhymes take a second or so to show (built for
release; several in a build for debugging). The scansion of verses needs
no dictionary.

### Keys and the mouse

| Key | Does |
|---|---|
| `Enter` | start a new paragraph (or answer the question asked, as chosen; on a node of code, start another after it) |
| `Ctrl+Enter` | answer the question asked as typed, not as chosen |
| `Alt+X` | run a command by its name (`save`, `toggle-panel`, `code-block`…) |
| `Tab` | format as the `\name` typed says, or indent (in a block of code: expand the template named, or go to the next hole, or indent as its `.editorconfig` says; elsewhere, two spaces) |
| `Shift+Tab` | in a block of code: go to the hole before, or dedent the line, or the lines selected |
| `Backspace` / `Delete` | delete (a marker: its formatting; a node of code: it, with its separator) |
| arrows, `Home`, `End` | move; with Shift, select; with Ctrl, by words (on a node of code: to the node around, in, before or after it) |
| `Ctrl+Up` | in code: select the node at the cursor (again: the one around it); the arrows then go through the tree |
| `Ctrl+Shift+Up` / `Ctrl+Shift+Down` | on a node of code: swap it with the one before / after it |
| `Alt+W` | in code: wrap the selection in a template |
| `Alt+,` / `Alt+.` | in a verse: go to the start of the syllable / of the next one (with Shift, select) |
| `Alt+Backspace` | in a verse: join the syllable with the one before |
| `Ctrl+Home` / `Ctrl+End` | go to the start / end of the document |
| `PageUp` / `PageDown` | go to the start of the paragraph (or of the one before) / of the next one; with Shift, select |
| `Alt+Up` / `Alt+Down` | add a cursor above / below |
| `Escape` | keep one cursor (or drop the question asked, or hide the find bar) |
| `Ctrl+Z` / `Ctrl+Y` | undo / redo |
| `Ctrl+S` / `Ctrl+Q` | save / close the window (the program ends with the last one) |
| `Ctrl+E` | open the document as its markup, or close it |
| `Ctrl+N` / `Ctrl+P` | choose the next / previous suggestion |
| `Ctrl+U` | remove the formatting around the cursor (in code: replace what is around the node with it) |
| `Ctrl+Backspace` / `Ctrl+Delete` | delete a word |
| `Ctrl+A` / `Ctrl+L` | select everything / the line |
| `Ctrl+Shift+K` | delete the line |
| `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | copy / cut / paste |
| `Ctrl+T` | start a new document |
| `Ctrl+O` | open a document by name |
| `Ctrl+R` / `F2` | rename the document (in a directory: the entry of the cursor) |
| `Ctrl+D` | list the directory of the document (in a directory: the one holding it) |
| `Ctrl+H` / `Ctrl+Shift+N` | in a directory: show or hide the hidden entries / make a new directory |
| `Ctrl+Enter` | in a directory: open the entry in a new window (as a click does) |
| `Delete` / `Shift+Delete` | in a directory: move the entries selected to the trash / delete them for good, once confirmed |
| `Ctrl+Shift+L` | copy a link to the cursor's place |
| `Ctrl+K` | make the selection a link |
| `Ctrl+Space` | check or uncheck the checklist item |
| `Ctrl+F` / `Ctrl+H` | find in the document / find and replace (in a directory: show or hide the hidden entries) |
| `F3` / `Shift+F3` | select the next / previous match of what is found |
| `Ctrl+Shift+F` | search the files (the documents of `~/nat`, or the document's directory): the lines found in a new window, edited there and saved to their files |
| `Ctrl+G` | go to a section of the document (or a line: `12`) |
| `Enter` / `Shift+Enter` | in the find bar: select the next / previous match (in the replacement: replace it; searching files: search) |
| `Ctrl+Alt+Enter` / `Alt+Enter` | in the find bar: replace every match (searching files: search and replace in what is found) / select every match, a cursor each |
| `Alt+C` / `Alt+W` / `Alt+R` | in the find bar: tell capitals apart / whole words only / a regular expression (on or off) |
| `Tab` | in the find bar: go to the other field |
| `Ctrl+Shift+O` | show or hide the outline and backlinks |
| `Ctrl+Shift+T` | write the blocks of code to their files (tangle) |
| `Ctrl+Shift+Enter` | run the block of shell in the tangle directory, its output in a new window |
| `F5` | run a task: a block of shell tagged `task`, of the document or of one linking to it |
| `F6` | run a shell command, its output in a new window |
| `F7` | list the rhymes of the word at the cursor (or selected) in a new window (see [Rhymes](#rhymes)) |
| `Enter` | in the output of a block of shell running: send the line typed at its end, for it to read |
| `Alt+Left` | go back where the last link was followed from |

Every typed character inserts itself. A click places the cursor (on a link,
follows it: to another document, in a new window), a double click selects
the word and a triple click the line; `Shift`+click selects up to it,
`Alt`+click adds a cursor, dragging selects, a click beside the end of a
line is at its end, one between two blocks on the nearest (it follows no
link), one below the text at its end (after a block, when it ends with one),
and one beside the column of the text leaves no cursor. A right click shows
the menu of what it is on (see [Your documents](#your-documents)). In a
directory listed, keys and clicks go through its entries (see
[Directories](#directories)). Documents open without a cursor (an empty one
can be typed into at once); a motion starts one.

The keymap is `natasha_editor::keys::binding`; key names are those of
`natasha_editor::keys::key_event_name` (a typed character is named by itself;
other keys are `Enter`, `Backspace`, `Tab`, `Left`, `F1`…, with the
modifiers `Ctrl+`, `Alt+`, `Shift+` in that order).

## Literate programming

A program can be written as documents that explain it: its code is in their
blocks, in the order that explains it best, and **tangling** writes each
block to the file it belongs to, as org-mode does. A document says where its
blocks go in its metadata, and each block can say otherwise:

```html
<meta tangle-dir="~/src/calc" tangle="src/main.rs" lang="rust"/>
<h1>Calc</h1>
<pre>
fn main() {}
</pre>
<pre lang="toml" tangle="Cargo.toml">
[package]
name = "calc"
</pre>
<pre lang="sh">
cargo run
</pre>
<pre tangle="no">
fn not_written() {}
</pre>
```

* `lang` is the language of the blocks that name none: the first block is
  Rust, written to `src/main.rs`.
* `tangle` is the file of the blocks that name none, **when they are in the
  document's language** (all of them, when it names no language): the shell
  block is only shown, the Cargo manifest goes to a file of its own, and
  `tangle="no"` keeps a block out of every file.
* Relative files are in `tangle-dir` (relative to the document's directory),
  or, without it, in the document's directory; `~/x` is in the home
  directory, and `~` is it.
* A file is made of its blocks, a blank line between two of them, and
  written as the `.editorconfig` files over it say (its line ends,
  trailing whitespace trimmed, a final newline or none, its charset; see
  [Code](#code)), only when that changes what it holds (its directories
  made).
  Files no block goes to any more are left as they are. Only documents
  (`.nat` files) are tangled, and never written to.
* A project can be several documents: a file is made of the blocks going to
  it of **every document** that may share it (those known while the
  document tangled is edited, see [Your documents](#your-documents), and
  those next to it), ordered by the documents' files
  (`calc/01-intro`, `calc/02-parser`…), then as they are in each. Tangling
  any of them writes the whole file.

`Ctrl+Shift+T` (`tangle`, in the File menu) tangles the document as it is,
saved or not: the status bar says how many files were written. With
`toggle-tangle-on-save` (File, Tangle on Save) the document is tangled too
whenever it is saved (`tangle-on-save="yes"` in its metadata); by default it
is only by the command and by `natasha tangle`. `tangle-to` (Format, Tangle Block
To…) asks for the file of the block of the cursor (`no`: none; nothing,
answered as typed with `Ctrl+Enter`: the document's). `default-language`,
`default-tangle-to` and `tangle-dir` (Format, Default Language…, Default
Tangle To… and Tangle Directory…) set the document's `lang`, `tangle` and
`tangle-dir` (nothing, answered as typed: none); the rest of the metadata
is edited with `Ctrl+E`. A block started with `\block`
(or `code-block`) offers the document's language first, chosen unless
another is typed. A block of code shows its language and its file
(`rust → src/main.rs`) at its top right.

### Running blocks of shell

A block of code in a shell (its language, or the document's `lang`, is
`sh`, `bash`, `zsh`, `dash`, `ksh` or `fish`) can be run:
`Ctrl+Shift+Enter` (`run-block`, File, Run Block, or the menu of a right
click in it) runs the block of the cursor, and the button in its top right
corner (`▶`, on the left of its language) runs it too. The shell named runs
it (`bash -c <its text>`), in the document's **tangle directory**, its
`tangle-dir` (see above). A document without one is asked for one first
(`Tangle directory: `, `~`, the home directory, offered and chosen unless
another is typed), which becomes its `tangle-dir`, then the block runs
there; answered with nothing (`Ctrl+Enter`), nothing runs.

It runs as Emacs runs an `async-shell-command`: in a **pseudo-terminal** of
its own (its standard input, output and errors), so that it prints as it
would to a terminal (a prompt with no line break shows at once) and reads
what is typed for it. The terminal is `dumb` (`TERM=dumb`: programs print no
colors and move no cursor), 80 columns wide, echoes nothing (what is typed
shows where it was typed) and there is no pager (`PAGER=cat`); it takes
signals as by default, whatever Natasha was started ignoring. What it
prints comes without escape sequences (colors, titles), bells and
backspaces; a `\r` goes back to the start of the line, so that what comes
after it replaces the line (a bar of progress shows as it goes).

What it prints goes to a new document, **`shell/<time>`**
(`~/nat/shell/20261209-143005.nat`), opened at once in a **window of its
own**, as it prints it: the document holds a link to the block run
(`notes@12`), then a block of code where its output goes, a line at a time
as they come, and, once it ends, a paragraph right after it saying how
(`exit status 0`, `exit status 2`, `killed by a signal`):

```html
<a href="notes@12">notes@12</a>
<pre>
ls: cannot access 'x': No such file or directory
</pre>
exit status 2
```

It runs in the background, the windows going on meanwhile, several at once
too; the status bar of its window says `running notes@12 (sh)`, then `ran
notes@12: exit status 0`.

**What it reads is typed in its window**, at the end of its output, where
the cursor is when the window opens (and stays, what it prints going before
it): `Enter` sends the line typed, which stays where it was typed, and the
next line starts below it, as on a terminal. What is typed and not yet sent
is edited as text (`Backspace`, `Delete`, pasting, `Ctrl+Backspace`); a
line pasted with line breaks sends a line each. The rest of the output is
read-only while it runs. Two commands do what `Ctrl+C` and `Ctrl+D` do on a
terminal: `interrupt` (File, Interrupt) interrupts what runs (it is sent
`SIGINT`), and `send-eof` (File, Send End of Input) ends what it reads,
sending first what was typed and not sent. Once it ends, the empty line
left where more would have been typed goes.

Its window is a window of Natasha like the first: its document is tagged
`read_only` (see [Tags](#tags)): once the block ends, untagged, it can be
edited (what is done before more output comes is no longer undone). It is
saved, and links are followed from it (the output goes on to the document,
`Alt+Left` comes back to it). Like a document started with
`Ctrl+T`, it is written only when saved. Closing its window (or `Ctrl+Q`
there, or `Alt+Left` from its document) ends the block, if it is still
running (its process group is sent `SIGTERM`). While the document's markup
is open (`Ctrl+E`), the output waits for it to close.

### Tasks

A block of shell tagged **`task`** (`tag`, Format, Tag…, in it:
`<pre lang="sh" tags="task">`) is a task, run by name: `F5` (`run-task`,
File, Run Task…) asks `Task: ` and offers the tasks of the document and
those of the documents linking to it (as its backlinks show them), each
with its link shown beside it (`notes@12`). A task is named by the title
right before it (blank lines between them aside), or else by its first line
that is not blank; two of the same name are told apart by their links
(`Build (notes@12)`). So a document of a project, its tasks written in it,
lends them to every note linking to it:

```html
<meta tangle-dir="~/src/natasha"/>
<h2>Test</h2>
<pre lang="sh" tags="task">
cargo test
</pre>
```

A task of the document runs as its block would with `Ctrl+Shift+Enter`
(asking for a tangle directory when it has none); a task of another
document runs in that one's tangle directory, or else in its own directory.
Its output is that of a block of shell, in a window of its own. A document
with no tasks, nor linked to from documents with some, says so. The tasks
are offered in a directory listed, a file of text and a picture too: those
of the documents linking to them.

### Shell commands

`F6` (`run-shell-command`, File, Run Shell Command…) asks `Shell command: `
and runs the command answered by the user's shell (`$SHELL -c <command>`,
`sh` without one), as Emacs's `M-&` does: in the document's tangle
directory, when it has one, or else in its directory (in a directory
listed, in it). Its output is that of a block of shell, in a window of its
own, its document holding the command (in place of a link to a block),
then what it prints, and what it reads typed there. The commands run are
offered, the last first (it is chosen while nothing is typed: `Enter` runs
it again); what is typed is run as typed. It is asked for in any window: a
document, a directory listed, a file of text, a picture.

## Tags

A title, a block of code, an image or the whole document can have tags:
words saying what it is for, as org-mode's tags do. `\tag`, then `Tab` (or
`tag`, Format, Tag…) asks `Tag: ` and gives the tag answered to the image
the cursor is in or right before or after (typed in its text or right after
it), else to the title or the block of code it is in (or right before or
after), or else to the document; answered again, a tag it has is taken
away. The tags meaning something there are offered, with what each does,
and those it has (`(tagged: untag)`); any other word is a tag too, answered
as typed with `Ctrl+Enter`. A title shows its tags on its right, a block of
code with its language and an image on the right of its picture, as
org-mode does (`:sidebar:`), and the status bar those of the document.

| Tag | Given to | Means |
|---|---|---|
| `sidebar` | a title | its section is the page's sidebar (see [Exporting](#exporting)) |
| `footer` | a title | its section is the page's footer |
| `favicon` | an image | its picture is the page's icon |
| `raw` | a block of code | exported as it is, not as code |
| `task` | a block of shell | a task: run by name, from the document and from those linking to it (see [Tasks](#tasks)) |
| `no_date` | the document | its page does not say when it was created |
| `hidden` | a title, a block of code, an image | not exported (a title with its whole section, as org-mode's `noexport`), as a page nor as Markdown; a block of code is still tangled |
| `hidden` | the document | not exported when linked to: a link to it is only its text (exported itself, it is) |
| `read_only` | the document | it cannot be edited: its only edit is untagging it (see below) |
| `manual_scansion` | the document | its verses are scanned by hand only, not as they are typed (see [Editing](#editing)) |

A document tagged `read_only` is read, not edited: typing, deleting,
pasting, formatting, checking, folding, undoing and setting its metadata
(its language, its tangling) are refused (the status bar says so), in its
markup too. It is still gone through, selected and copied from, saved,
renamed, tangled, exported and its blocks of shell run (the directories
answered are not kept in it). Its only edit is taking the tag away: `tag`
(Format, Tag…) offers only `read_only` then, which, answered, untags the
document wherever the cursor is; the document is edited as any other from
then on. The output of a block of shell is tagged so (see
[Running blocks of shell](#running-blocks-of-shell)): while it runs, what
it reads is typed at its end, and the tag is not taken away.

## Exporting

A document is a page of HTML, and so, with the documents it links to, a
website. `export-html` (File, Export HTML…) asks `Export to: ` for a
directory (relative to the document's; `~/x` is in the home directory) and
writes there the document as it is, saved or not, then every document it
links to, those they link to, and so on, each a page:

* A page is at the path of its document relative to the first one's
  directory, `.html` for `.nat`: from `~/site/index.nat` to `~/public`,
  `~/site/posts/a.nat` is `~/public/posts/a.html`. A document out of that
  directory is at its name in `~/nat` (`literature/sonnet` is
  `~/public/literature/sonnet.html`), or, out of `~/nat` too, at its file's
  name; numbered when another page is there (`index-2.html`).
* The files they link to (`<a href="./cv.pdf">`) and the pictures of their
  images are copied the same way; those out of that directory, to the
  site's `files/`, by their names (`/home/me/Pictures/cat.jpg` is
  `files/cat.jpg`, `files/cat-2.jpg` when another file has that name).
* Links go from page to page by relative paths (`../index.html#ideas`); a
  link to a line is one to its page. A URL is left as it is. A link to
  what is not there is only its text, and an image of it keeps its path;
  the status bar counts them.
* A file is written only when that changes what it holds; nothing else in
  the directory is touched. Exporting a document where it is (into its
  own directory) leaves its files as they are.
* A page starts with when its document was created (its `creation`, as
  `08 December, 2026 Anno Domini - 21:01`), unless that document is
  tagged `no_date`: another page with the same sidebar still has its date.
* Pages are light or dark as the browser prefers; a button (at the end of
  the sidebar, or of the footer) chooses the other theme, which the browser
  keeps for the next pages.

A block of code tagged `raw` is not code of the page: its text is written
as it is, in a page and in Markdown alike, to put HTML of one's own in
them. Nothing in it is read: links in it are not followed, nor are the
files they name copied.

```html
<pre lang="html" tags="raw">
&lt;iframe src="https://example.com/player"&gt;&lt;/iframe&gt;
</pre>
```

The directory answered is kept in the document's metadata
(`export-dir="../public"`) and offered first the next time (nothing,
answered as typed: that one).

Two sections are not text of the page: a title tagged `sidebar` or
`footer` (at any level, its text anything) starts one, which goes on until
the next title of its level or a higher one; the title is not shown. The
first image tagged `favicon`, anywhere, is the page's icon; hidden too, it
is only that:

```html
<h2 tags="sidebar">Navigation</h2>
<a href="./index">Me</a>

<ul>
<li><a href="./posts/index">Posts</a></li>
<li><a href="https://git.example.com/">Git</a></li>
</ul>
Projects/
<ul>
<li><a href="./projects/calc">Calc</a></li>
<li><a href="./projects/natasha">Natasha</a></li>
</ul>
<h2 tags="footer">Footer</h2>
© Me, <a href="https://creativecommons.org/licenses/by-nc/4.0/">CC BY-NC</a>
<img src="pics/icon.png" alt="icon" tags="favicon hidden"/>
<h1>Hello</h1>
```

* The section of the title tagged `sidebar` is the page's **sidebar**, beside its text (above
  it on narrow screens): any text, usually lists of links. A list right
  after a paragraph (its first item on the line after it, as `Projects/`)
  is a **directory** named by that paragraph: only its name shows, and
  clicking it shows the list under it (or hides it). A list after an
  empty line is only a list. A link to the page itself is marked, and the
  directory holding it shows its list from the start.
* The section of the title tagged `footer` is the page's **footer**, after
  its text, written as a sidebar is (its directories too).
* The picture of the first image tagged `favicon` is the page's **icon**;
  shown where it is, unless it is also `hidden`.
* A page without any of them has those of the first document exported,
  their links going where they go from it.
* What is tagged `hidden` is in none of them: a sidebar or a footer whose
  title is hidden is none, and a link in a hidden section is not followed.

## Command line

`natasha` without arguments opens the window; with them, it runs a command
(`install.sh` installs the window's program, `natasha-gui`, as `natasha`, in
`~/.local/bin` or the `bin` of the prefix given to it, with its menu entry,
[`data/natasha.desktop`](data/natasha.desktop), in `applications` and its icon
in `icons/hicolor` of the user's data directory, `XDG_DATA_HOME`
(`~/.local/share`), where the desktop finds them; given a prefix, of its
`share` instead, where the desktop finds them if it looks there (that `share`
in `XDG_DATA_DIRS`, or its directories linked from `~/.local/share`);
[`packaging/build-rpm.sh`](packaging/build-rpm.sh) builds them as an RPM for
Fedora instead, in `target/rpmbuild` (`/usr/bin/natasha` and the rest in
`/usr/share`), from a source package with every crate vendored, casement
among them, built without network, so by mock or copr too (`--srpm` makes
only the source package); `natasha-cli` builds the commands alone, also as
`natasha`):

```
natasha                             open the window, at ~/nat/first.nat
natasha render <doc>                print the document as Markdown
natasha export md|html <doc> [out]  render it as Markdown or HTML
natasha export site <doc> <dir>     write it and the documents it links to as a website
natasha fmt <doc>                   print it in canonical form
natasha outline <doc>               its titles, with their lines and slugs
natasha tasks [<doc>]               its tasks (without a document: the open tasks of ~/nat
                                    and of the documents first links to)
natasha links <doc>                 its links, those leading nowhere marked
natasha backlinks <doc>             the links of the documents known with it to it
natasha tangle <doc>...             write their blocks of code to their files
natasha scan <line>                 the line of verse scanned, and its count of syllables
natasha rhymes <word>               the document of its rhymes (see Rhymes)
```

`<doc>` is a file (relative to the working directory, as for any command)
or the name of a document of `~/nat`. Each line of text is
a paragraph (empty ones are left out); a verse keeps its lines broken,
without its scansion, and a quote is one in both (its lines after `>` in
Markdown, a `<blockquote>` in HTML). In the HTML, prose is justified, titles are anchors by their slugs and links
to other documents go to their `.html` files next to each other (a URL or a
path to another file, to it); the sections of its titles tagged `sidebar`
and `footer` are its sidebar and its footer, its image tagged `favicon` its
icon, and its blocks of code tagged `raw` are written as they are. What is
tagged `hidden` is in neither. Images are images in both, their texts their descriptions.
`natasha export site` exports as `export-html` does (see
[Exporting](#exporting)): it prints each page and file, written or not
(`unchanged`), and what was not exported, with why.

## Architecture

| Crate | Role |
|---|---|
| `natasha-doc` | Documents: rich text (`text.rs`: a string with its formatting as ranges, places as offsets and depths among markers, edits that move places along), the markup format (`format.rs`, parsed and printed with round trip), what the text means (`semantics.rs`), what `.editorconfig` files say of a file (`editorconfig.rs`), what its lines hold and fold (`folds.rs`), the index of the documents known, those of `~/nat` and those linked to (`index.rs`), export to Markdown and HTML (`export.rs`) and of a document and those it links to as a website (`site.rs`), where documents live, how links name places and what paths typed go on to (`docs.rs`), what a file is, copying, moving and deleting files and opening the others with the system's programs (`files.rs`), directories as `ls -lF` lists them (`listing.rs`) with the colors of `ls --color` (`lscolors.rs`), the trash of freedesktop.org (`trash.rs`), tangling blocks of code into files (`tangle.rs`), running blocks of shell in pseudo-terminals, and listing tasks (`shell.rs`), searching a text and many files, documents by their text (`search.rs`), the scansion of verses by the rules of Portuguese (`scansion.rs`), scanned as they are typed without what was scanned by hand changing (`verse.rs`), and rhymes from a dictionary of Hunspell (`rhymes.rs`). |
| `natasha-editor` | Editing kernel independent of any GUI: the view (styled blocks plus the places of the cursor), multiple selections kept valid across edits, undo, the editing actions (`action.rs`), the keys and clicks that run them (`keys.rs`), the menu of a right click (`editor/menu.rs`), the blocks of shell running in the background, what they read typed in their output, tasks and shell commands (`editor/shell.rs`), blocks of code edited as code, highlighted and indented (`editor/code.rs`), directories listed, gone through and whose entries are copied, moved, renamed and deleted (`editor/directory.rs`), the find bar, finding and replacing in the document (`editor/find.rs`, its fields `editor/line.rs`), searching the files and the window of what is found, edited and written back (`editor/results.rs`), the rhymes of a word found apart and shown in a window (`editor/rhyme.rs`), and files read again once written elsewhere (`editor/disk.rs`). |
| `natasha-syntax` | Highlighting of code by tree-sitter: the grammars and queries of the languages known, by their names and the extensions of their files, and what each piece of a text in one of them is (a keyword, a string…), code of other languages inside it too. |
| `natasha-gui` | What the windows show, drawn with [casement](https://github.com/gboncoffee/casement) (the first window, and one for each document opened in a window of its own, an entry of a directory clicked or the output of a block of shell run, each an `App` of casement's; a file asked for in one that a window shows already is taken by that window, raised in its place): turns key presses and clicks into key names, draws the view (only its blocks in sight: the others are the room they take, so that a long document is drawn as quickly as a short one), the selections, the matches found, the find bar, the pictures of images and the panel of what the document means, shows a picture opened and a directory listed (its names in the colors of `ls`), opens the files of other kinds with `xdg-open`, provides layout for vertical motion, and records in casement's scene what it draws (blocks, lines of a directory, buttons), for agents to read and drive. |
| `natasha-cli` | `natasha render`, `export`, `fmt`, `outline`, `tasks`, `links`, `backlinks`, `tangle`, `scan`, `rhymes` (a library the window's program runs when given arguments, and a program of its own). |

The windows, their text, menus and pictures are
[casement](https://github.com/gboncoffee/casement)'s, a GUI library vibecoded
by an agent for agents to use, taken out of Natasha (a dependency of git,
fetched with the system's git, see [`.cargo/config.toml`](.cargo/config.toml)).

### Text rendering

No text goes through egui's text engine: the document's text and the
window's own (menus, status bar, prompt, suggestions, panel, labels of blocks
of code) are set by casement's typographic stack, the desktop's own pipeline
(fontconfig, HarfRust, FreeType), so they look like the rest of the desktop
(see casement's README). Sizes are in points, converted with the desktop's
font resolution: 12 for the document's paragraphs, 10 for the window's text.
Justified lines (all but the last of a paragraph, a title or a list item)
stretch the spaces between their words to fill the column, not those of
monospace text nor those of the markers shown (after a bullet, a number, a
box), which do not break the line either.

### Driven by agents

Run with `CASEMENT_CONTROL` naming a socket, Natasha is driven from there
(see casement's README): what each window shows, as text (its blocks, the
lines of a directory, its buttons, menus and status bar), screenshots,
clicks on what shows a text, keys and typing (`casement-ctl` comes with
casement: `cargo install --git https://github.com/gboncoffee/casement.git casement-ctl`).

```bash
CASEMENT_CONTROL=$XDG_RUNTIME_DIR/natasha.sock natasha &
casement-ctl --socket $XDG_RUNTIME_DIR/natasha.sock snapshot
casement-ctl --socket $XDG_RUNTIME_DIR/natasha.sock click "block:A title"
```

