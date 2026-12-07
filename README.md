# The Software

A spiritual successor of Emacs: not a text editor, not a Lisp interpreter, but an
editor/interpreter of *live hypertext documents*. A document is text with
markup, written like HTML, where code lives in blocks and inside the text
(literate programming); the code computes content, defines key bindings and
buttons, and can manipulate code itself. The document is evaluated continuously
while it is edited, recomputing only what an edit affects.

This repository contains the language core and a first WYSIWYG window.

## Example

```html
<h1>O Software</h1>

O <i>software</i> quer automatizar tudo, como <code>show_inline(2 + 2)</code> coisas.
<pre>
key("F5", command("echo hello world", ""));
button("Say hello world", command("echo hello world", ""));
</pre>
```

renders as

```markdown
# O Software

O *software* quer automatizar tudo, como 4 coisas.
```

with key `F5` and a button "Say hello world" bound to running `echo hello world`.

```bash
cargo run -p sw-gui                           # the WYSIWYG editor, at ~/sw/first.sw
cargo run -p sw-cli -- render examples/hello.sw
cargo run -p sw-cli -- repl examples/hello.sw
```

## Your documents

Your documents live in **`~/sw`**. The window always opens
**`~/sw/first.sw`** (`first`), the first of them (a new one, until it is
saved); the others are reached from it by [links](#links) (`$SW_HOME` stands for the home directory when set):

* `new_document()` (`Ctrl+T`) starts an **anonymous** document, named after
  the time it was created (`~/sw/20261206-143005.sw`, written there when
  saved), and enters it; `return()` (`Alt+Left`) comes back.
* `open_document(name)` (`Ctrl+O`, which asks `Open: ` in the status bar)
  enters the document `name`, looked for in `~/sw` (`notes`), then in the
  working directory, then in the library directory (`std/list`); found in
  none, it is a new document of `~/sw`. A path (`./x`, `/a/b.sw`, `~/x.sw`)
  is opened as it is, relative to the working directory (`.sw` added when
  it has no extension), and `return()` comes back.
* `rename(name)` gives the document a **name**: `prompt("Name: ", rename)`
  (`Ctrl+R`) asks for it in the status bar, and `ideas` makes it
  `~/sw/ideas.sw` (saved there, its old file in `~/sw` removed). A name that
  is taken is refused, and `first` keeps its name. A path (`./x`, `/a/b.sw`,
  `~/x.sw`) names a document anywhere.
* Every document records when it was created and last changed, as the
  metadata tag of the first line of its file:

  ```html
  <meta creation="2026-12-06T14:30:05-03:00" modification="2026-12-06T15:02:11-03:00"/>
  ```

  It is not part of its text or code: not shown in it, not editable; the
  status bar shows the times. `creation` is set when the document is
  created, and `modification` when it is saved with its text changed.

`prompt(question, f)` asks for a line of text in the status bar: while it is
asked, `insert`, `paste`, `delete_backward`, `delete_forward` and the
horizontal motions edit it; `submit()` runs `f` with it (and the action it
gives), `cancel()` drops it. Neither applies when nothing is asked, so
`std/editor` binds `Enter` to `either(submit(), insert("\n"))` and `Escape`
to `either(cancel(), single_cursor())`.

### Links

A link goes to a place of a document. In the text, `<a href="target">text</a>`
is a link (its text is underlined; clicking it follows it); in code, `goto(target)`
is the action of following one (`ui.link(label, target)` is a button for it).
Targets:

| Target | Place |
|---|---|
| `notes` | the start of `~/sw/notes.sw` |
| `notes#ideas` | the anchor `ideas` of `notes` |
| `notes@3` | its cell 3 (counting from 0: the text between blocks of code is one cell, each item of a block another) |
| `notes@3.120` | character 120 of the text of its cell 3 |
| `#ideas`, `@3.5` | a place of the document of the link |

`anchor(name)` (`Text -> Inline`, shown as nothing) marks a place of the
text (`` `anchor("ideas")` ``) or a cell of code: anchors stay where they are
as the document changes, while `@` places count cells and characters.
Following a link to another document enters it, as visiting it does;
following one to the same document moves the cursor there. Either way
`return()` goes back to where the cursor was.

`link_here()` (`Ctrl+Shift+L`) copies the target of the main cursor's place
(`notes@2.14`), and `make_link(target)` makes the selected text a link to it
(without a selection, inserts the target as a link to itself):
`prompt("Link to: ", make_link)` (`Ctrl+K`), then `Ctrl+V`, links to the
place copied.

## The editor has no built-in keys or mouse behavior

The window does nothing by itself: every key, including typing letters and
moving the cursor, and every click does what the open document says. Editing
operations are actions of the language (`insert("a")`, `move(Left)`,
`undo()`, ...), and keys are bound like any other content:

```
let rec map = fn(f, xs) match xs with | [] => [] | Cons(x, rest) => Cons(f(x), map(f, rest)) end end;
map(fn(c) key(c, insert(c)) end, chars("abcdefghijklmnopqrstuvwxyz"));
key("Ctrl+Z", undo());
```

The standard library's `std/editor` module binds a complete set of keys and
the mouse, and every document being edited gets it, as if it imported it
before anything else: an empty file (or one that does not exist yet) can be
opened and typed into right away. A document's own keys take precedence over
the editor's, and its own event handlers come before the editor's mouse
handler; the editor's names are not in scope.
[`examples/editor.sw`](examples/editor.sw) explains itself. In the window:

* text is edited in place, as in a plain text editor with a proportional
  font (as org-mode with `variable-pitch-mode`): newlines and spaces are kept,
  long lines wrap. All the text between two blocks of code is one piece of
  text, whatever its formatting: moving, selecting, deleting words or lines
  and several cursors go through bold text, titles and lists as through plain
  text;
* formatted text shows formatted, its markup hidden: titles larger, bold and
  italic text as such, list items with a bullet, their number or a box. The
  markers (`*` around bold text, `/` around italic text, `[`…`](target)`
  around a link, `#1`… before a title, `1. ` before a numbered item) show
  only while the cursor is on them (inside a span or right next to it,
  anywhere on a formatted line; a bullet item always shows its dot, a
  checklist item its box, and clicking the box checks or unchecks it), and
  deleting one
  (Backspace right after it, Delete right before it) removes the formatting
  (see [Formatting text](#formatting-text));
* the code of blocks shows open by default: each cell's code, and below it
  its result (computed text in blue, or an output); code hidden with
  `toggle_code()` shows only as its result, or as a gray chip for a cell
  without visible content. Code inside the text is part of it, as an
  image is in a word processor: the cursor steps over it, and onto it;
* putting the cursor on code (moving onto it or clicking it) opens the cell's
  *structure* in place: the graph itself is edited, slot by slot (see
  [Structural editing](#structural-editing)). While it is edited, an
  expression cell keeps showing its result below the code (as it shows in the
  document, or as an output), updated live; the cursor does not stop in it.
  Moving out closes it again; a cell left as a lone hole is removed;
* the document's `toggle_source()` action opens the *text* of the cell under the
  cursor instead (from its structure, or from prose): every keystroke reparses it
  and, when it parses, replaces the cell and re-evaluates the document live; one
  that does not parse keeps the last valid version, and an empty one removes its
  cell. Used again, it closes the text on the spot, putting the cursor right after
  the cell (at the start of the text that follows, or in the gap between cells,
  where typing starts new text) (`Ctrl+E` in the example). On text, it opens the
  whole text with its markup;
* the cursor can also stop between two cells of code (and before the first or
  after the last one): typing there starts new text in that place. Between
  cells shown as blocks the gap is an empty line. Text left empty stays while
  the cursor is in it, and goes away when it leaves;
* the document's `toggle_code()` action closes the code of the cell under the
  cursor while it is not being edited (only its result shows, a chip for a
  definition); used again, it opens it again. It is an edit of the document,
  undone as any other and saved with it: closed cells are written in a
  `<pre closed>` block (`Ctrl+Shift+E` in the example);
* there can be several cursors, each possibly selecting text; typing,
  deleting and moving apply to all of them, and one action undoes as one step;
* if the cell holding the key bindings breaks, its last valid bindings stay
  active, so it can always be fixed.

### Structural editing

Code is not edited as text but as the graph it is. In a cell open for
editing the cursor selects a *slot*: a node or a binder's name. Unfilled
slots are *holes*, shown (and saved) as `?`; a cell with holes is an error of
its own until they are filled, and errors stay local.

* The arrows move through the tree: `Left` and `Right` go to the previous and
  next sibling, and past the first or the last one to the parent; `Up` goes to
  the parent and `Down` to the first child. From the cell itself, `Left`, `Up`
  and `Right` leave it.
* On an expression (not a hole), `Right` first stops right *after* it and
  `Left` right *before* it: a caret, the expression not selected. What is
  typed there is read together with the expression's text when committed
  (`- 3` after `2 * y` gives `2 * y - 3`; the expression stays one operand).
  An expansion there takes the expression as an operand: one that starts
  with a hole, typed after it (`+` after `f(x)` gives `f(x) + ?`); one that
  ends with a hole, typed before it (`*` before `f(x)` gives `? * f(x)`).
  Leaving a token by its end goes past its edge, to the next slot.
* Typing into a slot starts a *token* shown in its place. The text is read as
  what the slot holds (an expression, a pattern, a type, a name, or a whole
  item at the top of a cell), so `x`, `42`, `"hi"` or `f(1, ?)` all work, and it
  is read *as it is typed*: the slot is filled at once and the cell evaluated
  live. While the text does not parse, the slot keeps its last valid version
  and the parse error is shown. Leaving the slot (or `Enter`) commits it; text
  that does not parse then gives the slot back what it held. A token undoes as
  one step.
* `Enter` commits what is typed and selects its first hole; when there is none
  (or nothing was typed) it adds an element after the selected one, as
  `add_sibling()` does: an argument, a list element, a match arm, a parameter.
  After a definition's name it goes to what is left to fill of the definition;
  at the top of a cell it only commits (new cells come from `add_sibling()` or
  `new_code_cell()`).
* While typing, the document's **expansions** whose name starts with the token
  are offered; `expand()` accepts the selected one (`next_suggestion()`,
  `prev_suggestion()` choose), replacing the slot with the expansion's template
  and selecting its first hole. A template is source text with `?` holes,
  parsed when expanded (`if ? then ? else ?`); a definition template expanded
  inside an expression becomes `let … in ?`.
* Every name in scope is an expansion too (after the document's own, which
  win): the document's definitions, what it imports, and the parameters, local
  definitions and pattern variables around the slot. A function expands to a
  call with a hole per argument: with `factorial` defined, `fact` offers
  `factorial`, which expands to `factorial(?)` (or, over a selected `5`, to
  `factorial(5)`).
* `next_hole()` selects the next hole of the cell after the cursor (the first
  one, past the last) and `prev_hole()` the one before it; without another
  hole they go to the next or previous leaf, in the order of the text (into a
  selected node, and out of the cell past its ends). `std/editor` binds them to `Tab` (when
  there is nothing to expand) and `Shift+Tab`.
* Suggestions follow the last word typed before the caret (a name or an
  operator), so code can be typed in reading order: in `x * fact` the word is
  `fact`, and expanding it gives `x * factorial(?)`. A template that starts
  with a hole takes the text typed before the word as its first operand: `x *`
  expanded with `*` gives `x * ?`, the cursor in the new hole; one that ends
  with a hole takes the text typed after the word (with the caret before it)
  as its last operand. After a space
  there is no word, and nothing is offered.
* Expanding over a slot that is not a hole replaces one construct with
  another keeping its parts, when the template's holes match the selected
  node's children one for one (a name for each name, a node for each node):
  select `let f = …`, type `rec`, expand: `let rec f = …`; select `a * b`,
  type `+`, expand: `a + b`. Otherwise what the slot held goes into the
  template's first hole: select `5`, type `+`, expand: `5 + ?`.
* `select_parent()` selects the enclosing node; deleting a slot empties it (a
  hole, a name to give), deleting a hole removes it from its list (arguments,
  elements, parameters, arms) and selects the element before it, or else
  selects its parent, and deleting the whole
  cell removes it. `add_sibling()` adds a hole after the selected element (or a
  new cell after the selected one), and `new_code_cell()` starts a cell as a hole
  (in the middle of a text, the text is split there and the cell goes between
  its halves).
* In **prose**, code expansions are typed after a backslash: `\let` offers the
  prose expansion `let`, and expanding it splits the text at the cursor around
  the template (`/*ab*/ let ? = ? /*cd*/`, the cursor in its first hole, or
  else its first empty prose literal). Inside prose that is part of code
  (`title(1, /*…*/)`) the text becomes `cat([/*before*/, template, /*after*/])`.
* `unwrap()` removes the formatting around the cursor in formatted text
  (italic text becomes plain again, and merges with the text around it);
  in code it replaces the call enclosing the cursor with its argument holding
  it: `f(g(x))` with `g(x)` selected becomes `g(x)`.
* `either(a, b)` runs `b` when `a` does not apply, so one key can expand when
  there is something to expand and do something else otherwise
  (`key("Tab", either(expand(), insert("  ")))`).

Expansions are items, like keys:

```
expansion("if", "if ? then ? else ?");
prose_expansion("let", "let ? = ?");
markup("*", "bold");
```

`std/editor` defines a set of them (definitions, functions, conditionals,
`match`, operators, lists…; the markup of the text; and `\let`, `\fn`,
`\key`, `\button`, which start code right where the cursor is in the text) and
binds the arrows (the tree), `Tab` (expand), `Ctrl+N`/`Ctrl+P` (choose), `Ctrl+Up` (select the
parent), `Alt+Enter` (add an element) and `Ctrl+U` (unwrap).

### Formatting text

The text is formatted by markup, the same in the window as in the file (see
[Documents](#documents)), and its markers show while the cursor is on them.
But typing a marker is only typing it (`*` is a star): formatting is started
by its name after a
backslash, like the prose expansions. The document's `markup(name, kind)`
items offer `\name` (or a prefix of it, `\bo`) where the kind applies,
before the prose expansions, and `expand()` (`Tab`) accepts it.
`std/editor` offers:

| Typed | Where | Tab gives |
|---|---|---|
| `\bold`, `\italic` | anywhere in the text (not inside a span of the same kind) | an empty bold or italic span, the cursor inside |
| `\link` | anywhere in the text (not inside a link) | asks for a target (`Link to:`) and inserts a link to it, whose text is the target (edit it as any text) |
| `\code` | anywhere in the text | code there (a hole) |
| `\block` | alone at the start of a line | code there, as a block |
| `\title`, `\h1`… `\h6` | alone at the start of a line | the line becomes a title (of that level) |
| `\item`, `\numbered`, `\check` | alone at the start of a line (indented by two spaces per level) | the line becomes a list item, numbered item or checklist item |

The kinds are `bold`, `italic`, `link`, `code`, `block`, `heading` (or
`heading1`… `heading6`), `bullet`, `numbered` and `check`. Deleting a marker removes its
formatting, keeping the text: Backspace right after an opening marker or a
closing one, Delete right before them, Backspace at the start of a formatted
line. `Enter` in a list item starts the next one (numbered one more, its box
empty), and in an empty item ends the list; in a title it goes on in plain
text, and in a span it closes the span and opens it again on the new line.
`toggle_source()` on text opens it with its markup (`<b>bold</b>`,
`<h1>Title</h1>`), reparsed as it is typed.

Formatting is not made of pieces of text but of ranges over one text, so
where a span starts or ends there are several places for the cursor: `a |*b*`
is outside the span and `a *|b*` inside it, the same character of the text.
Moving right from inside a span, the cursor stops before its closing marker
and then after it; moving left from after it, the other way around. Text
typed before a closing marker goes in the span, after it outside. A title
or a list item has a place before its marker too, outside of it (its marker
shows there): text typed there is a plain line of its own before it (`Enter`
there only adds an empty line); `Backspace` there deletes what is before the
line (an empty line, all of it), the cursor staying before it, and `Delete` is
as at the start of the line. So text can always be written before a title, even at the start of
the document.

Code is colored by what each piece is: keywords, names being defined, names
used, constructors and types, constants, strings, prose, operators and holes.
In a structure the kinds come from the graph itself (the printer tags what it
prints, so a parameter and a variable differ); what is being typed into a slot
and the text of an open source are colored from their tokens, so they are
colored even while they do not parse.

### Selections and events

The editor is a *kernel*: it keeps the selections valid across edits, undo and
re-evaluation, merges overlapping ones, and resolves motions with the layout.
Everything about input is decided by the document:

* `move(m)`, `extend(m)` (keep the anchor: select) and `add_cursor(m)` take a
  `Motion`: `Left`, `Right`, `Up`, `Down`, `LineStart`, `LineEnd`, `DocStart`,
  `DocEnd`, `WordLeft`, `WordRight` or `To(p)` for a `Position` `p`;
  `single_cursor()` keeps the main one;
* `copy()`, `cut()` and `paste()` use the clipboard (the system's, in the
  window);
* there may be no cursor at all: documents open without one, and `no_cursor()`
  removes them all (closing an open source). A motion then starts a cursor
  (from the start of the document, or its end for `Left` and `Up`);
* `on_event(init, handle)` declares an event handler with a state, kept in
  memory: `handle(state, ev)` returns the new state and an action. Events are
  `Key(name)`, `Click(button, count, position)`, `ClickOutside(button, count)`
  (a click off the document's text) and `Drag(button, from, to)` (the mouse
  moved with the button held, from where it was pressed); buttons are named like keys
  (`"Left"`, `"Shift+Left"`, `"Ctrl+Right"`…) and `count` is 2 or 3 for double
  and triple clicks;
* every event goes through the handlers in document order until one returns
  something other than `pass()`, then key events go to the `key` bindings.
  Clicks reach only handlers: without one the mouse does nothing. A handler
  that fails is skipped and reported, and a re-evaluated handler starts over
  from its initial state.

```
on_event((), fn(s, ev) match ev with
  | Click("Left", _, p) => (s, move(To(p)))
  | Click("Shift+Left", _, p) => (s, extend(To(p)))
  | Click("Alt+Left", _, p) => (s, add_cursor(To(p)))
  | ClickOutside("Left", _) => (s, no_cursor())
  | _ => (s, pass())
end end);
```

Key names: a typed character is named by itself (`"a"`, `"ç"`, `" "`); other
keys are `Enter`, `Backspace`, `Delete`, `Tab`, `Escape`, `Left`, `Right`,
`Up`, `Down`, `Home`, `End`, `PageUp`, `PageDown`, `Insert`, `F1`…; modifiers
are prefixes in the order `Ctrl+`, `Alt+`, `Shift+` (`"Ctrl+Shift+Z"`).
`Shift+` is only used with named keys or together with `Ctrl+`/`Alt+`.

## Architecture

| Crate | Role |
|---|---|
| `sw-graph` | The program graph: an arena of nodes with stable `NodeId`s. Every change is an invertible `Edit` (undo/redo). |
| `sw-syntax` | The textual format, only a view/serialization of the graph: the document's markup (`markup.rs`) around the code's parser and canonical printer (round trip). |
| `sw-core` | Name resolution, Hindley-Milner type checking, the VM, macros, modules (`module.rs`; the standard library is in `lib/sw/std/`) and the incremental engine. |
| `sw-editor` | Editing kernel independent of any GUI: the view (styled blocks plus cursor stops mapped to graph positions), multiple selections kept valid across edits, dispatch of events to the document's handlers and bindings, and the execution of editing actions. |
| `sw-text` | The typographic stack, independent of any GUI: fontconfig (loaded at run time) matches fonts, finds a fallback font for every character the requested one lacks and dictates rendering options; HarfRust shapes; UAX #14 line breaking and grapheme clusters give lines and cursor positions; FreeType hints and rasterizes. |
| `sw-gui` | The egui window: turns key presses and clicks into events, draws the view and the selections (document text through `sw-text` and a glyph atlas), provides layout for vertical motion. |
| `sw-cli` | `sw render`, `sw export`, `sw check`, `sw fmt`, `sw repl`. |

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

### Pipeline of a cell

Each top-level item of a document is a **cell**, the unit of incrementality.

1. **Resolve** (`resolve.rs`): names → unique local variables, references to
   other cells, builtins or constructors. Checks staging (see macros).
2. **Type check** (`types.rs`): Hindley-Milner with let-polymorphism, algebraic
   data types and optional annotations.
3. **Evaluate** (`eval.rs`): elaborate macros, compile to a slot-based tree
   (flat closure conversion) and run it on a tree-walking interpreter.

### Incremental evaluation (`engine.rs`)

Each phase result is cached with the fingerprints of its inputs (red-green with
early cutoff):

* a cell is resolved again only if its code changed or a global name it looked
  up now means something else;
* it is type checked again only if its resolved code changed or a dependency's
  **type** changed — editing a definition's body without changing its type does
  not retype its dependents;
* it is evaluated again only if its resolved code changed or a dependency's
  **value** changed — `let base = 5 + 5` replacing `let base = 10` re-evaluates
  nothing else. Functions and code are compared by their inputs, not structurally.

Errors are local: a broken cell only blocks the cells that depend on it.

## Language

### Documents

A document (a `.sw` file) is text with markup, written like HTML:

```html
<h1>A title</h1>

Text with <b>bold</b>, <i>italic</i> and <i>nested <b>bold</b></i> spans, a
<a href="notes#ideas">link</a>, and code inside the text: the factorial of 5
is <code>show_inline(fact(5))</code>.
<ul>
<li>an item
  <ol>
  <li>a numbered item, nested</li>
  </ol>
</li>
<li><input type="checkbox"/> a checklist item</li>
<li><input type="checkbox" checked/> a done one</li>
</ul>
<pre>
let rec fact = fn(n) if n < 1 then 1 else n * fact(n - 1) end;
key("F5", command("date", ""));
</pre>
```

* Everything outside a tag is text, kept as written: spaces and line breaks
  too (there are no paragraphs, only lines). Only `<` and `>` are escaped, as
  `&lt;` and `&gt;` (`&amp;` stands for `&` where it would read as one of
  them, `&quot;` for `"` in an attribute). A tag that is none of these is
  text.
* `<b>`, `<i>` and `<a href="target">` (a [link](#links), with no link inside
  it) are spans inside a line, nestable, closed on their line (a span not
  closed there is text).
* `<h1>` to `<h6>` make a line a title. `<ul>` and `<ol>` (`start="3"`) hold
  `<li>` items, one line each (`value="7"` renumbers one), with the lists
  nested in an item after its text; an item starting with
  `<input type="checkbox"/>` (`checked` when done) is a checklist item.
  Spaces and line breaks between the tags of a list are not text.
* `<code>…</code>` is code inside the text (an expression, computed there,
  even inside a title, a list item or a span, and shown as `show_inline`
  shows its value: rich text as it is, text as its characters, anything else
  as it is written: `<code>1 + 1</code>` shows `2`; the keys, buttons and
  other items it makes are the document's, as from a block). `<pre>` and
  `</pre>`, each alone on a line, hold a block of code (any items:
  definitions, keys, expressions shown as blocks); `<pre closed>` holds code
  shown closed, only its result (see `toggle_code()`), so open and closed
  cells next to each other are written in blocks of their own. Code is written as it is,
  `<` included, up to its closing tag.
* The line breaks before and after a block of code are the block's.
* The first line can be the document's metadata, a `<meta …/>` tag (see
  [Your documents](#your-documents)).

The document is made of cells (the top-level items): the text between two
blocks of code is one cell (`TextItem`: a string, its formatting as ranges
over it, and the code inside it, see `sw_graph::text`), and each item of a
block of code is a cell. Each piece of code inside the text is evaluated on
its own: typing in the text does not evaluate it again, and an error in it
shows there, leaving the text around it as it is. `sw fmt` prints the
canonical text, escaping only `<` and `>`.

### Lexical structure (code)

* Inside code, `/* ... */` is a **prose literal** of type `Inline` (rich text). Inside it, `\`
  escapes the next character (`\*/`). Its text is kept exactly as written:
  spaces and newlines are shown as they are (there are no paragraphs, only
  lines, wrapped when too long). It is edited in place too.
* `"..."` is a `Text` literal; integers are `Int`; `true`/`false` are `Bool`.
  Text is a sequence of characters (Unicode scalar values, stored as UTF-32):
  lengths and indices count characters.
* `a.b` (no spaces) is a qualified name: `b` defined by the module bound to `a`.
* `?` is a hole: an expression, pattern, type or binder name still to be
  given (`let ? = if ? then 1 else ?;`).
* Items are separated by optional `;`.

### Items

```
let name = expr;                   // definition (order independent)
let rec name = fn(...) ... end;    // recursive function
let name: Type = expr;             // annotated definition
type Tree<a> = Leaf | Node(Tree<a>, a, Tree<a>);   // algebraic data type
let list = import "std/list";    // module, names used as list.map
expr;                              // document content or an output
```

### Expressions

```
fn(x, y: Int) body end             // functions take a fixed number of arguments
f(a, b)                            // call
let x = e in body                  // local binding (also `let rec`)
if c then a else b
match e with | Some(x) => x | None => 0 | [] => 0 | Cons(h, t) => h | (a, b) => a | _ => 0 end
(a, b)   [1, 2, 3]   ()
+ - * /   ++ (Text)   == != (structural)   < <= > >=   && ||   - !
quote { e }    splice { e }
```

### Types

`Int`, `Bool`, `Text`, `()`, `Inline`, `Block`, `Item`, `Action`, `Doc`, `List<a>`,
`Option<a>` (`None`, `Some(a)`), `Result<a, e>` (`Ok(a)`, `Err(e)`),
`Code<a>`, tuples `(A, B)`, functions `(A, B) -> C` / `A -> B`, and user ADTs.
`List` has constructors `Nil` and `Cons(a, List<a>)`. The editor's types are
`Event` (`Key(Text)`, `Click(Text, Int, Position)`, `ClickOutside(Text, Int)`,
`Drag(Text, Position, Position)`), `Motion` (`Left`, `Right`, `Up`, `Down`,
`LineStart`, `LineEnd`, `DocStart`, `DocEnd`, `WordLeft`, `WordRight`,
`To(Position)`) and the opaque `Position`.

### Document semantics

Expression cells produce document content according to their value:

* `Inline` is appended to the current run of text;
* `Block` (from `paragraph`, `heading` and so `title`, and from a title or a
  list item in the text) ends the run of text and adds a block;
* formatted spans are rich text: `*x*` is `bold(x)`, `/x/` is `italic(x)`;
* `Item` (from `key`, `button`, `on_event`, `expansion`, `prose_expansion`, `markup`)
  declares an interface binding;
* a non-empty `List` of those adds each element;
* `()` adds nothing; any other value is shown as an output block (`3 : Int`).

Evaluation is **pure**: `command("...", "")` builds an `Action` value; the host runs
actions when the user presses the key or button.

| Builtin | Type |
|---|---|
| `paragraph` | `Inline -> Block` |
| `heading` | `(Int, Inline) -> Block` (a title of a level, 1 to 6; `title` in the prelude) |
| `text` | `Text -> Inline` |
| `cat` | `List<Inline> -> Inline` |
| `font` | `(Text, Inline) -> Inline` (an installed font family, by name) |
| `size` | `(Int, Inline) -> Inline` (in points, 1 to 200) |
| `italic`, `bold`, `underline`, `strike` | `Inline -> Inline` |
| `color`, `background` | `(Text, Inline) -> Inline` (`"#rrggbb"` or `"#rrggbbaa"`) |
| `key`, `button` | `(Text, Action) -> Item` |
| `command` | `(Text, Text) -> Action` (run a shell command, writing its output to the file as it comes: a cell reading the file follows it live; `""`: the last line of the output shows in the status bar) |
| `open_window` | `Doc -> Action` (edit a document in a new window) |
| `rename` | `Text -> Action` (give the document another name, see [Your documents](#your-documents)) |
| `goto` | `Text -> Action` (follow a link to a target, see [Links](#links)) |
| `anchor` | `Text -> Inline` (a place links can go to, shown as nothing) |
| `new_document`, `link_here` | `() -> Action` (see [Your documents](#your-documents) and [Links](#links)) |
| `open_document` | `Text -> Action` (enter a document by name, from `~/sw`, the working directory or the library, see [Your documents](#your-documents)) |
| `make_link` | `Text -> Action` (make the selected text a link to a target) |
| `toggle_check` | `() -> Action` (check or uncheck the checklist item at the cursor; clicking an item's box does it too) |
| `prompt` | `(Text, Text -> Action) -> Action` (ask for a line in the status bar) |
| `submit`, `cancel` | `() -> Action` (submit or drop the line asked for; they do not apply when nothing is asked) |
| `inline_button` | `(Text, Action) -> Inline` (a button inside the text) |
| `copy`, `cut`, `paste` | `() -> Action` |
| `export` | `(Text, List<Content> -> Text) -> Action` (render the document with a backend into a file) |
| `rich` | `Inline -> List<Rich>` (rich text as data) |
| `insert` | `Text -> Action` |
| `seq` | `List<Action> -> Action` |
| `delete_backward`, `delete_forward` | `() -> Action` |
| `move`, `extend`, `add_cursor` | `Motion -> Action` |
| `single_cursor`, `no_cursor`, `pass` | `() -> Action` |
| `on_event` | `(s, (s, Event) -> (s, Action)) -> Item` |
| `undo`, `redo`, `save`, `quit` | `() -> Action` |
| `return` | `() -> Action` (back from the last link followed in this document, or leave the visited document; from the first one, quit) |
| `load` | `Text -> Doc` (see [Loading documents](#loading-documents)) |
| `toggle_source`, `toggle_code`, `new_code_cell`, `next_hole`, `prev_hole` | `() -> Action` |
| `expand`, `next_suggestion`, `prev_suggestion` | `() -> Action` |
| `select_parent`, `unwrap`, `add_sibling` | `() -> Action` |
| `either` | `(Action, Action) -> Action` (the second when the first does not apply) |
| `expansion`, `prose_expansion` | `(Text, Text) -> Item` (name, template with `?` holes) |
| `markup` | `(Text, Text) -> Item` (a name typed after `\` in the text, and the kind of markup it starts: see [Formatting text](#formatting-text)) |
| `int_to_text` | `Int -> Text` |
| `chars` | `Text -> List<Text>` |
| `show` | `a -> Text` (any value, as source-like text) |
| `show_inline` | `a -> Inline` (like `show`, but `Text` and `Inline` are kept as is) |
| `text_length` | `Text -> Int` (in characters) |
| `text_slice` | `(Text, Int, Int) -> Text` (from start to end excluded; clamped) |
| `text_to_int` | `Text -> Option<Int>` |
| `text_replace` | `(Text, Text, Text) -> Text` (every occurrence of the second replaced by the third) |
| `read_file` | `Text -> Result<Text, Text>` (whole file, UTF-8) |
| `write_file` | `(Text, Text) -> Action` (whole file, UTF-8) |
| `temp_dir` | `() -> Text` (a directory for files that need not last, see [Names](#names)) |

These are the functions of the virtual module `builtin`. The prelude gives
every document all of them unqualified except `rich`, the text and file
functions from `int_to_text` on, which the standard library wraps
(`std/hypertext`, `std/text`, `std/fs`), and `temp_dir`.

The rich text builtins are only typography: fonts, sizes, styles and colors
(inner attributes win over outer ones). What text means is defined by
`std/hypertext` in terms of them, and the prelude gives every document its
`title(level, body)` (a paragraph of large bold text) and `code(text)`
(monospace, colored, on a lifted background).

### Names

Documents, modules and files are identified by their **name**, a path on
disk. Everything that reads, writes, saves, imports, loads or visits uses the
name. `rename(path)` gives the document being edited another name: it is
saved there from then on, and its relative names are found next to it.

`command("make", "./build.log")` with a cell reading `./build.log` shows the
build's output as it runs. `temp_dir()` (`() -> Text`, in `builtin`) is a
directory of the user for files that need not last (`$TMPDIR/sw-$USER`):
`std/ui`'s `run` writes there the output of the commands it runs and the
documents showing it.

`read_file` runs while the document is evaluated, and the file becomes an
input of the cell that read it, like a dependency: when the file changes on
disk, that cell (and what depends on its value) is evaluated again. Writing a
file is an action, run when a key or button fires; evaluation never writes.
Relative paths are relative to the module's file (the document's directory).

### Render backends

The window is one way to show a document. A **render backend** is another: a
function `List<Content> -> Text` that turns the evaluated document into a text
format. Backends are written in the language; the content they get is data:

```
type Attr    = Font(Text) | Size(Int) | Italic | Bold | Underline | Strike | Color(Text) | Background(Text)
type Rich    = Plain(Text) | Styled(Attr, List<Rich>)
type Content = Paragraph(List<Rich>) | Heading(Int, List<Rich>)
             | Item(Int, Text, List<Rich>)   // indentation, marker (-, 1., [ ], [X]), text
             | Output(Text, Text) | Error(Text)
```

`std/hypertext/render` has two: `markdown` and `html`. In both, a line break
in text is an explicit line break, and a blank line (two or more line breaks)
starts a new paragraph; titles and list items are blocks of their own.
Markdown keeps bold, italic, strikethrough, underline (as `<u>`) and text in
the monospace family (as code); HTML keeps every attribute.

```
let render = import "std/hypertext/render";
button("Export", export("doc.html", render.html));   // in the document
```

```
sw export std/hypertext/render.markdown doc.sw doc.md   # from the command line
sw export ./backends.latex doc.sw                        # backends.sw next to doc.sw
```

### Modules

A document and a module are the same thing: any document is a module, and
its `let` and `type` definitions are what it exports. `import` takes the
module's path and returns the document, so it is bound to a name, and its
definitions are reached through that name:

```
let list = import "std/list";          // list.map, list.filter, …
let keys = import "./ui/keys";         // ./ui/keys.sw, next to this document
let shapes = import "/home/me/shapes"; // an absolute path
let text = import "std/text";
let join = text.join;                  // a name used unqualified is a definition
import "./keys";                       // used only for its keys, buttons and handlers
let builtin = import "builtin";        // builtin.title, …: the builtin functions
```

* Paths are resolved like in a shell: `/a/b` is absolute, `./a/b` (or
  `../a/b`) is relative to the directory of the importing document, and a
  path without a prefix is in the *library directory*, `../lib/sw` from the
  directory of the program (`$SW_LIB` instead, when set; when the program
  runs from the build tree, the `lib/sw` of the sources). `.sw` is added
  when the path does not end with it. `builtin` is the virtual module of
  the builtin functions.
* The standard library is `lib/sw/std`: `import "std/editor"` loads
  `../lib/sw/std/editor.sw`.
* `import` is only an item: `let name = import "path";` or
  `import "path";`, at the top level. Two imports cannot have the same name.
* A qualified name `m.x` is `x` defined by the module bound to `m`
  (also types and constructors: `shapes.Shape`, `shapes.Circle(1)`). Own
  definitions take precedence over the prelude.
* Importing a module also applies its interface items (keys, buttons and
  event handlers from its expression cells), at the place of the import,
  each module once. Its text and outputs are not shown; its errors are, at
  the import.
* Imports cannot form cycles. A module file changed on disk is loaded
  again, and only what depends on it is recomputed.
* Every module implicitly imports `std/prelude` unqualified, except the
  prelude itself and the modules it is built from (those of the standard
  library it imports, directly or not), which reach the builtin functions
  through `let builtin = import "builtin";`. Types and constructors of the
  language are always in scope.
* The document being edited (not the modules it imports or loads) also gets
  the items of `std/editor` (see
  [above](#the-editor-has-no-built-in-keys-or-mouse-behavior)).

### Loading documents

`import` is for the modules a document is built from: it is resolved before
the document runs, and it applies the module's keys, buttons and handlers.
`load(path)` is an expression, usable anywhere: it gives a value of type
`Doc`, a document seen only through its names. Paths are resolved as
`import`'s (a computed path too).

```
let visit = fn(doc)
  let d = load(doc) in
  d()
end;
button("Notes", visit("./notes"));
key("Alt+Left", return());
```

* `d.foo` is the definition `foo` of the loaded document `d` (`d` is any
  local or global name of type `Doc`). Only values: its types and
  constructors cannot be named. Nothing else of the document is applied.
* The document is loaded when one of its names is first used (and evaluated
  like an imported module, once, whoever uses it); a cell using its names is
  evaluated again when the file changes.
* What `d.foo` must be is inferred from its use, and checked when it runs:
  `foo` must have that type, or a more general one. A definition whose type
  would say nothing about it is refused when it runs (`let m = d.n` could be
  used as anything by other cells); a type annotation settles it
  (`let m: Int = d.n`).
* Calling a document, `d()`, is the action of **visiting** it: the editor
  leaves the current document as it is and edits `d` (a file that does not
  exist yet is a new, empty document). `return()` goes back to the document
  it was visited from, dropping unsaved changes of the one it leaves; in the
  first document it quits the editor.

### Standard library

One module per feature; each imports only what it builds on.

| Module | Contents |
|---|---|
| `std/prelude` | the builtin functions for documents and editing, `title` and `code` from `std/hypertext`, and `map`, `filter`, `fold_left`, `fold_right`, `length`, `reverse`, `append`, `concat`, `range` |
| `std/list` | `map`, `filter`, `fold_left`, `fold_right`, `length`, `reverse`, `append`, `concat`, `concat_map`, `any`, `all`, `find`, `nth`, `range`, `is_empty` |
| `std/option` | `map`, `and_then`, `with_default`, `is_some`, `is_none` |
| `std/result` | `map`, `map_err`, `and_then`, `with_default`, `to_option`, `is_ok` |
| `std/text` | `length`, `slice`, `char_at`, `chars`, `from_chars`, `concat`, `join`, `split`, `lines`, `trim`, `trim_start`, `trim_end`, `replace`, `starts_with`, `ends_with`, `contains`, `index_of`, `repeat`, `is_empty`, `from_int`, `to_int` |
| `std/hypertext` | rich text: the typographic builtins (`font`, `size`, `italic`, `bold`, `underline`, `strike`, `color`, `background`, `text`, `cat`, `paragraph`), the meaning of text (`title`, `title_size`, `code`, `emph`, `strong`), the `sans`/`mono` families and the palette (`foreground`, `orange`, `surface`…), `rich`, and `from_text`, `from_lines`, `join`, `show` |
| `std/hypertext/render` | render backends: `markdown`, `html`, and their parts for writing others (`paragraphs`, `heading`, `heading_level`, `blocks`, `plain_text`, `escape_markdown`, `escape_html`) |
| `std/fs` | `read`, `write`, `read_or(path, default)` |
| `std/ui` | interface elements in the text: `button(label, action)`, `link(label, target)` (follows a [link](#links)), `window(label, path)` (a new window), and `run(cmd)`, the action of running a command and showing its output live in a new window |
| `std/editor` | the editor: `typing`, `keys`, `mouse`, `code_expansions` and `prose_expansions`, given to every document being edited |

### Code as a first-class value (macros)

`quote { e }` has type `Code<T>` when `e : T`; `splice { c }` has type `T` when
`c : Code<T>`. Quotations are typed, so generated code is well typed by
construction, and hygienic: binders in a quotation are renamed each time it is
evaluated.

* Inside a quotation, `splice` inserts code (antiquotation).
* At the top of a cell (outside any quotation), `splice` is a **macro**: its body
  runs at compile time, and the resulting code replaces it.
* Every quotation increases the *stage*, every splice decreases it. A variable
  can only be used at its stage or a later one; a run-time value used inside a
  quotation is embedded in the code (cross-stage persistence).

```
let rec power = fn(n, x)
  if n == 0 then quote { 1 } else quote { splice { x } * splice { power(n - 1, x) } }
end;
let cube = fn(y) splice { power(3, quote { y }) } end;   // expands to fn(y) y * (y * (y * 1)) end
```

## Status and next steps

Done: graph with undo/redo, text format with round trip, name resolution, HM
types with ADTs, VM with closures and staged macros, incremental engine with
early cutoff, CLI/REPL, WYSIWYG window with document-defined keys and buttons,
desktop-quality text with automatic font fallback, multiple cursors and
selections, clicks as events handled by the document, modules with a
prelude and a standard library (the editor itself is one), whole-file reading
(tracked as an input) and writing, structural editing of code with holes and
document-defined expansions (in prose too).

Several windows can be open (`open_window`), each editing a document. The
documents are the user's own, from `~/sw/first.sw`, with links to places of
them and their creation and modification times.

Next: hover events, wrapping a
prose selection with an expansion, typed holes (expected types shown and used
to rank expansions), color emoji,
finer-grained incrementality (sub-expressions), exhaustiveness checking, and a
stable on-disk format with node identities.
