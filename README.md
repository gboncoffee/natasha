# The Software

An editor of *hypertext documents* that understands what they say. A document
is text with markup, written like HTML: titles, lists, checklists, links,
anchors, emphasis and code. The editor shows it formatted and edits it in
place, and it knows what the formatting means: the document's outline, its
tasks, where its links go (and which lead nowhere), and which documents link
to it.

Code is only formatting: verbatim text in blocks (in a language, if given) or
inside the text. It is never run.

```bash
cargo run -p sw-gui                              # the editor, at ~/sw/first.sw
cargo run -p sw-cli -- render examples/tour.sw   # the document as Markdown
cargo run -p sw-cli -- outline examples/tour.sw  # what it means: its titles
```

[`examples/tour.sw`](examples/tour.sw) shows every kind of markup.

## Documents

A document (a `.sw` file) is text with markup, written like HTML:

```html
<meta creation="2026-12-06T14:30:05-03:00"/>
<h1>A title</h1>
Text with <b>bold</b>, <i>italic</i> and <i>nested <b>bold</b></i> spans, a
<a href="notes#ideas">link</a>, an <a id="here"></a>anchor and <code>code</code>.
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
ls -la | grep "<sw>"
</pre>
```

* Everything outside a tag is text, kept as written: spaces and line breaks
  too. Only `<` and `>` are escaped, as `&lt;` and `&gt;` (`&amp;` stands for
  `&` where it would read as one of them, `&quot;` for `"` in an attribute).
  A tag that is none of these is text.
* `<b>`, `<i>`, `<code>` and `<a href="target">` (a [link](#links), with no
  link inside it) are spans inside a line, closed on their line (a span not
  closed there is text). `<code>` is verbatim: nothing inside it is markup.
* `<a id="name"></a>` is an **anchor**, a named place of the text.
* `<h1>` to `<h6>` make a line a title. `<ul>` and `<ol>` (`start="3"`) hold
  `<li>` items, one line each (`value="7"` renumbers one), with the lists
  nested in an item after its text; an item starting with
  `<input type="checkbox"/>` (`checked` when done) is a task. Spaces and line
  breaks between the tags of a list are not text.
* `<pre>` (or `<pre lang="rust">`) and `</pre>`, each alone on a line, hold a
  **block of code**: its lines, verbatim, escaped like any text.
* The first line can be the document's metadata, a `<meta …/>` tag: when it
  was created and last changed. It is not part of its text.

A document is one text: a string, with its formatting as ranges over it
(`sw_doc::text`). A block of code is a run of lines formatted as code in the
same language. `sw fmt` prints the canonical markup.

Documents written when code was a language still open: their `<pre>` and
`<pre closed>` blocks are blocks of code, and their `<code>` is code in the
text.

## What the editor understands

`sw_doc::semantics` reads the meaning of a text from its markup:

* its **outline**: the titles, by level, each with a *slug* that is a place
  links can go to (`## Next steps` is `#next-steps`; a repeated title gets
  `-1`, `-2`…);
* its **anchors**: the explicit ones, then the slugs of its titles;
* its **tasks**: the checklist items, done or not, with the titles they are
  under;
* its **links**, and its **blocks of code** with their languages;
* counts of all that, and of its words.

`sw_doc::index` reads every document of `~/sw` (again when its file changes)
to answer what only several documents say: the **backlinks** of a document
(the links of the others to it), the links that **lead nowhere** (no such
document, anchor or line), and the **open tasks** of all of them.

In the window, `Ctrl+Shift+O` shows them beside the document: the outline,
the tasks not done, the documents linking to it and its links leading nowhere,
each a link to where it is. The status bar counts the words and the tasks
done.

## Your documents

Your documents live in **`~/sw`**. The window always opens
**`~/sw/first.sw`** (`first`), the first of them (a new one, until it is
saved); the others are reached from it by [links](#links) (`$SW_HOME` stands
for the home directory when set):

* `Ctrl+T` starts an **anonymous** document, named after the time it was
  created (`~/sw/20261206-143005.sw`, written there when saved), and enters
  it; `Alt+Left` comes back.
* `Ctrl+O` asks `Open: ` in the status bar and enters the document of that
  name, looked for in `~/sw` (`notes`), then in the working directory; found
  in neither, it is a new document of `~/sw`. A path (`./x`, `/a/b.sw`,
  `~/x.sw`) is opened as it is, relative to the working directory (`.sw`
  added when it has no extension).
* `Ctrl+R` asks for a **name**: `ideas` makes the document `~/sw/ideas.sw`
  (saved there, its old file in `~/sw` removed). A name that is taken is
  refused, and `first` keeps its name. A path names a document anywhere.
* `creation` is set when a document is created, and `modification` when it
  is saved with its text changed; the status bar shows them.

While a line is asked for in the status bar, typing, deleting and the
horizontal motions edit it; `Enter` answers it and `Escape` drops it.

What it can be is offered above it, matched **fuzzily** as in a fuzzy finder
(`prtd` matches `projects/today`), the best match selected: the documents of
`~/sw` to open (the last changed first) and, to link to, those documents and
the places of this one (after `#`, the places of the document named before
it); languages of code. `Up` and `Down` (or `Ctrl+N` and `Ctrl+P`) choose a
match, `Tab` completes the line to it and `Enter` answers with it;
`Ctrl+Enter` answers with the line as typed (a new document whose name
matches others).

The menu bar at the top of the window (File, Edit, Format, Go, View) has
the commands of the keys, each shown with its key.

`Alt+X` asks `Command: ` and runs a command by its name, chosen the same way:
what the keys do (`save`, `rename`, `toggle-panel`…, each shown with its key)
and a few that have no key (`code-block`, `anchor`, `single-cursor`).

### Links

A link goes to a place of a document. Clicking its text follows it;
`Alt+Left` goes back to where the cursor was. Targets:

| Target | Place |
|---|---|
| `notes` | the start of `~/sw/notes.sw` |
| `notes#ideas` | the anchor `ideas` of `notes`, or its title whose slug is `ideas` |
| `notes@12` | the start of its line 12 (counting from 1) |
| `notes@12.5` | character 5 of its line 12 |
| `#ideas`, `@3.5` | a place of the document of the link |
| `./other`, `/a/b.sw` | a document by its path (relative to the document of the link) |

`Ctrl+Shift+L` copies the target of the cursor's place (`notes@2.14`), and
`Ctrl+K` asks for a target and makes the selected text a link to it (without
a selection, it inserts the target as a link to itself): `Ctrl+K`, then
`Ctrl+V`, links to the place copied.

## Editing

Text is edited in place, as in a plain text editor with a proportional font:
newlines and spaces are kept, long lines wrap. All the text is one piece:
moving, selecting, deleting words or lines and several cursors go through
bold text, titles, lists and code as through plain text.

* Formatted text shows formatted, its markup hidden: titles larger, bold and
  italic text as such, code in a monospace font, list items with a bullet,
  their number or a box. The markers (`*` around bold text, `/` around italic
  text, `` ` `` around code, `[`…`](target)` around a link, `#1`… before a
  title, `1. ` before a numbered item, `⚓name` for an anchor) show only while
  the cursor is on them; a bullet item always shows its dot, a task its box,
  and clicking the box checks or unchecks it (`Ctrl+Space` at the cursor).
* Typing a marker is only typing it (`*` is a star): formatting is started
  by its name after a backslash, then `Tab` (a prefix of the name is enough,
  `\bo`; `Ctrl+N` and `Ctrl+P` choose among several):

  | Typed | Where | Tab gives |
  |---|---|---|
  | `\bold`, `\italic`, `\code` | anywhere in the text (not inside a span of the same kind) | an empty span, the cursor inside |
  | `\link` | anywhere in the text (not inside a link) | asks for a target and inserts a link to it, whose text is the target |
  | `\anchor` | anywhere in the text | asks for a name and adds an anchor there |
  | `\block` | alone at the start of a line | asks for a language (or none) and makes the line code |
  | `\title`, `\h1`… `\h6` | alone at the start of a line | the line becomes a title |
  | `\item`, `\numbered`, `\check` | alone at the start of a line (indented by two spaces per level) | the line becomes a list item, numbered item or task |

* Deleting a marker removes its formatting, keeping the text: `Backspace`
  right after an opening or closing marker, `Delete` right before one,
  `Backspace` at the start of a formatted line. `Ctrl+U` removes the
  innermost formatting around the cursor (a span, an anchor, the line's).
* `Enter` in a list item starts the next one (numbered one more, its box
  empty), and in an empty item ends the list; in a title it goes on in plain
  text, and in a span it closes the span and opens it again on the new line.
* Code is verbatim: no formatting starts inside it, and `Tab` inserts spaces.
  `Enter` in a block of code goes on in the block, and on its empty last line
  ends it; `Backspace` at the start of a line of code joins it with the line
  before, and at the start of the block makes the line text again.
* Formatting is not made of pieces of text but of ranges over one text, so
  where a span starts or ends there are several places for the cursor: `a |*b*`
  is outside the span and `a *|b*` inside it. Moving right from inside a span,
  the cursor stops before its closing marker and then after it. A title, a
  list item or a block of code has a place before it too, outside of it: text
  typed there is a plain line of its own before it.
* `Ctrl+E` opens the whole document as its markup, the cursor at the same
  place: every keystroke reads it again and, when it reads, the document
  follows; markup that does not read keeps the last valid version and says
  why. `Ctrl+E` again closes it, the cursor at the same place of the text.
* There can be several cursors, each possibly selecting text; typing,
  deleting and moving apply to all of them. An action undoes as one step,
  and so does typing until the cursor moves; undo brings the cursors back.

### Keys and the mouse

| Key | Does |
|---|---|
| `Enter` | start a new line (or answer the question asked, as chosen) |
| `Ctrl+Enter` | answer the question asked as typed, not as chosen |
| `Alt+X` | run a command by its name (`save`, `toggle-panel`, `code-block`…) |
| `Tab` | format as the `\name` typed says, or insert two spaces |
| `Backspace` / `Delete` | delete (a marker: its formatting) |
| arrows, `Home`, `End` | move; with Shift, select; with Ctrl, by words |
| `Ctrl+Home` / `Ctrl+End` | go to the start / end of the document |
| `Alt+Up` / `Alt+Down` | add a cursor above / below |
| `Escape` | keep one cursor (or drop the question asked) |
| `Ctrl+Z` / `Ctrl+Y` | undo / redo |
| `Ctrl+S` / `Ctrl+Q` | save / quit |
| `Ctrl+E` | open the document as its markup, or close it |
| `Ctrl+N` / `Ctrl+P` | choose the next / previous suggestion |
| `Ctrl+U` | remove the formatting around the cursor |
| `Ctrl+Backspace` / `Ctrl+Delete` | delete a word |
| `Ctrl+A` / `Ctrl+L` | select everything / the line |
| `Ctrl+Shift+K` | delete the line |
| `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | copy / cut / paste |
| `Ctrl+T` | start a new document |
| `Ctrl+O` | open a document by name |
| `Ctrl+R` | rename the document |
| `Ctrl+Shift+L` | copy a link to the cursor's place |
| `Ctrl+K` | make the selection a link |
| `Ctrl+Space` | check or uncheck the checklist item |
| `Ctrl+Shift+O` | show or hide the outline and backlinks |
| `Alt+Left` | go back where the last link was followed from |

Every typed character inserts itself. A click places the cursor (on a link,
follows it), a double click selects the word and a triple click the line;
`Shift`+click selects up to it, `Alt`+click adds a cursor, dragging selects,
and a click outside the text leaves no cursor. Documents open without a
cursor (an empty one can be typed into at once); a motion starts one.

The keymap is `sw_editor::keys::binding`; key names are those of
`sw_editor::keys::key_event_name` (a typed character is named by itself;
other keys are `Enter`, `Backspace`, `Tab`, `Left`, `F1`…, with the
modifiers `Ctrl+`, `Alt+`, `Shift+` in that order).

## Command line

```
sw render <doc>                print the document as Markdown
sw export md|html <doc> [out]  render it as Markdown or HTML
sw fmt <doc>                   print it in canonical form
sw outline <doc>               its titles, with their lines and slugs
sw tasks [<doc>]               its tasks (without a document: the open tasks of ~/sw)
sw links <doc>                 its links, those leading nowhere marked
sw backlinks <doc>             the links of documents of ~/sw to it
```

`<doc>` is a file or the name of a document of `~/sw`. In the HTML, titles
are anchors by their slugs and links to other documents go to their `.html`
files next to each other.

## Architecture

| Crate | Role |
|---|---|
| `sw-doc` | Documents: rich text (`text.rs`: a string with its formatting as ranges, places as offsets and depths among markers, edits that move places along), the markup format (`format.rs`, parsed and printed with round trip), what the text means (`semantics.rs`), the index of `~/sw` (`index.rs`), export to Markdown and HTML (`export.rs`), and where documents live and how links name places (`docs.rs`). |
| `sw-editor` | Editing kernel independent of any GUI: the view (styled blocks plus the places of the cursor), multiple selections kept valid across edits, undo, the editing actions (`action.rs`) and the keys and clicks that run them (`keys.rs`). |
| `sw-text` | The typographic stack, independent of any GUI: fontconfig (loaded at run time) matches fonts, finds a fallback font for every character the requested one lacks and dictates rendering options; HarfRust shapes; UAX #14 line breaking and grapheme clusters give lines and cursor positions; FreeType hints and rasterizes. |
| `sw-gui` | The egui window: turns key presses and clicks into key names, draws the view, the selections and the panel of what the document means, and provides layout for vertical motion. |
| `sw-cli` | `sw render`, `export`, `fmt`, `outline`, `tasks`, `links`, `backlinks`. |

### Text rendering

Document text does not go through egui's text engine but through `sw-text`,
the same pipeline Qt and Pango use on the desktop, so it looks like the rest
of it:

- Sizes are in points, converted with the desktop's font resolution (`Xft.dpi`).
- Fonts come from fontconfig: the requested family and style (Liberation Sans
  and Liberation Mono), and, for each grapheme the font lacks, the font
  fontconfig picks for that character (what `fc-match "Liberation
  Sans:charset=…"` answers), then any font of its sorted list that covers it.
- Hinting, antialiasing and synthetic oblique/bold are those fontconfig
  configures for each font (`hintstyle`, `antialias`, `matrix`, `embolden`).
- Glyphs are positioned at quarter pixels horizontally, on whole pixels
  vertically, and drawn 1:1 from a texture atlas.

Not supported yet: color emoji (color fonts are skipped in favor of outline
ones such as Noto Emoji), LCD subpixel rendering (`rgba` other than `none` is
drawn in grayscale), bidirectional text, and the window's own widgets still
use egui's text.

