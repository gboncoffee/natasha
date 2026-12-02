# The Software

A spiritual successor of Emacs: not a text editor, not a Lisp interpreter, but an
editor/interpreter of *live hypertext documents*. A document mixes prose and code
(literate programming); the code formats the document, defines key bindings and
buttons, and can manipulate code itself. The document is evaluated continuously
while it is edited, recomputing only what an edit affects.

This repository contains the language core and a first WYSIWYG window.

## Example

```
title(1, /*O Software*/); /*
O */; italic(/*software*/); /* quer automatizar tudo.*/

key("F5", command("echo hello world"));
button("Say hello world", command("echo hello world"));
```

renders as

```markdown
# O Software

O *software* quer automatizar tudo.
```

with key `F5` and a button "Say hello world" bound to running `echo hello world`.

```bash
cargo run -p sw-gui -- examples/editor.sw    # the WYSIWYG editor
cargo run -p sw-cli -- render examples/hello.sw
cargo run -p sw-cli -- repl examples/hello.sw
```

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

[`examples/editor.sw`](examples/editor.sw) binds a complete set of keys and
explains itself; start new documents from a copy of it. In the window:

* prose is edited in place and shown like in a plain text editor with a
  proportional font (as org-mode with `variable-pitch-mode`): newlines and
  spaces are kept, long lines wrap;
* code shows as its result: computed text (blue), outputs, or gray chips for
  cells without visible content;
* putting the cursor on code (moving onto it or clicking it) opens the cell's
  source in place, entered at its start or, when coming back, at its end:
  every keystroke reparses it and, when it parses, replaces the cell and
  re-evaluates the document live. Moving out closes it again; an empty source
  removes its cell, one that does not parse keeps the last valid version;
* the document's `toggle_source()` action closes the source on the spot, putting
  the cursor right after the cell (at the start of the prose that follows, or in
  the gap between cells, where typing starts new prose), or opens the
  source of the cell under the cursor, prose included (`Ctrl+E` in the example);
* the cursor can also stop between two cells that are not prose (and before
  the first or after the last one): typing there creates a new prose cell in
  that place. Between cells shown as blocks the gap is an empty line;
* there can be several cursors, each possibly selecting text; typing,
  deleting and moving apply to all of them, and one action undoes as one step;
* if the cell holding the key bindings breaks, its last valid bindings stay
  active, so it can always be fixed.

### Selections and events

The editor is a *kernel*: it keeps the selections valid across edits, undo and
re-evaluation, merges overlapping ones, and resolves motions with the layout.
Everything about input is decided by the document:

* `move(m)`, `extend(m)` (keep the anchor: select) and `add_cursor(m)` take a
  `Motion`: `Left`, `Right`, `Up`, `Down`, `LineStart`, `LineEnd`, `DocStart`,
  `DocEnd` or `To(p)` for a `Position` `p`; `single_cursor()` keeps the main one;
* there may be no cursor at all: documents open without one, and `no_cursor()`
  removes them all (closing an open source). A motion then starts a cursor
  (from the start of the document, or its end for `Left` and `Up`);
* `on_event(init, handle)` declares an event handler with a state, kept in
  memory: `handle(state, ev)` returns the new state and an action. Events are
  `Key(name)`, `Click(button, count, position)` and `ClickOutside(button, count)`
  (a click off the document's text); buttons are named like keys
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
| `sw-syntax` | The textual format, only a view/serialization of the graph: parser and canonical printer (round trip). |
| `sw-core` | Name resolution, Hindley-Milner type checking, the VM, macros and the incremental engine. |
| `sw-editor` | Editing kernel independent of any GUI: the view (styled blocks plus cursor stops mapped to graph positions), multiple selections kept valid across edits, dispatch of events to the document's handlers and bindings, and the execution of editing actions. |
| `sw-text` | The typographic stack, independent of any GUI: fontconfig (loaded at run time) matches fonts, finds a fallback font for every character the requested one lacks and dictates rendering options; HarfRust shapes; UAX #14 line breaking and grapheme clusters give lines and cursor positions; FreeType hints and rasterizes. |
| `sw-gui` | The egui window: turns key presses and clicks into events, draws the view and the selections (document text through `sw-text` and a glyph atlas), provides layout for vertical motion. |
| `sw-cli` | `sw render`, `sw check`, `sw fmt`, `sw repl`. |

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

### Lexical structure

* `/* ... */` is a **prose literal** of type `Inline` (rich text). Inside it, `\`
  escapes the next character (`\*/`). Its text is kept exactly as written:
  spaces and newlines are shown as they are (there are no paragraphs, only
  lines, wrapped when too long). Two pure prose cells never follow each other:
  when an edit (or a loaded file) would leave them adjacent, they are merged
  into one. A prose cell left without any text is removed (the cursor stays in
  the gap between cells it leaves).
* `"..."` is a `Text` literal; integers are `Int`; `true`/`false` are `Bool`.
* Items are separated by optional `;`.

### Items

```
let name = expr;                   // definition (order independent)
let rec name = fn(...) ... end;    // recursive function
let name: Type = expr;             // annotated definition
type Option<a> = None | Some(a);   // algebraic data type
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

`Int`, `Bool`, `Text`, `()`, `Inline`, `Block`, `Item`, `Action`, `List<a>`,
`Code<a>`, tuples `(A, B)`, functions `(A, B) -> C` / `A -> B`, and user ADTs.
`List` has constructors `Nil` and `Cons(a, List<a>)`. The editor's types are
`Event` (`Key(Text)`, `Click(Text, Int, Position)`, `ClickOutside(Text, Int)`), `Motion` (`Left`,
`Right`, `Up`, `Down`, `LineStart`, `LineEnd`, `DocStart`, `DocEnd`,
`To(Position)`) and the opaque `Position`.

### Document semantics

Expression cells produce document content according to their value:

* `Inline` is appended to the current run of text;
* `Block` (from `title`, `paragraph`) ends the run of text and adds a block;
* `Item` (from `key`, `button`, `on_event`) declares an interface binding;
* a non-empty `List` of those adds each element;
* `()` adds nothing; any other value is shown as an output block (`3 : Int`).

Evaluation is **pure**: `command("...")` builds an `Action` value; the host runs
actions when the user presses the key or button.

| Builtin | Type |
|---|---|
| `title` | `(Int, Inline) -> Block` |
| `paragraph` | `Inline -> Block` |
| `italic`, `bold` | `Inline -> Inline` |
| `text`, `code` | `Text -> Inline` |
| `cat` | `List<Inline> -> Inline` |
| `key`, `button` | `(Text, Action) -> Item` |
| `command` | `Text -> Action` (run a shell command) |
| `insert` | `Text -> Action` |
| `seq` | `List<Action> -> Action` |
| `delete_backward`, `delete_forward` | `() -> Action` |
| `move`, `extend`, `add_cursor` | `Motion -> Action` |
| `single_cursor`, `no_cursor`, `pass` | `() -> Action` |
| `on_event` | `(s, (s, Event) -> (s, Action)) -> Item` |
| `undo`, `redo`, `save`, `quit` | `() -> Action` |
| `toggle_source`, `new_code_cell` | `() -> Action` |
| `int_to_text` | `Int -> Text` |
| `chars` | `Text -> List<Text>` |
| `show` | `a -> Text` (any value, as source-like text) |
| `show_inline` | `a -> Inline` (like `show`, but `Text` and `Inline` are kept as is) |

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
selections, clicks as events handled by the document.

Next: clipboard actions, word motions, drag and hover events, a structural
code editor (with selection of nodes), color emoji,
finer-grained incrementality (sub-expressions), exhaustiveness checking, and a
stable on-disk format with node identities.
