# The Software

A spiritual successor of Emacs: not a text editor, not a Lisp interpreter, but an
editor/interpreter of *live hypertext documents*. A document mixes prose and code
(literate programming); the code formats the document, defines key bindings and
buttons, and can manipulate code itself. The document is evaluated continuously
while it is edited, recomputing only what an edit affects.

This repository currently contains **milestone 1: the language core** (no GUI).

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
cargo run -p sw-cli -- render examples/hello.sw
cargo run -p sw-cli -- repl examples/hello.sw
```

## Architecture

| Crate | Role |
|---|---|
| `sw-graph` | The program graph: an arena of nodes with stable `NodeId`s. Every change is an invertible `Edit` (undo/redo). |
| `sw-syntax` | The textual format, only a view/serialization of the graph: parser and canonical printer (round trip). |
| `sw-core` | Name resolution, Hindley-Milner type checking, the VM, macros and the incremental engine. |
| `sw-cli` | `sw render`, `sw check`, `sw fmt`, `sw repl`. |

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
  escapes the next character (`\*/`). A blank line inside prose is a paragraph
  break.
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
`List` has constructors `Nil` and `Cons(a, List<a>)`.

### Document semantics

Expression cells produce document content according to their value:

* `Inline` is appended to the current paragraph;
* `Block` (from `title`, `paragraph`) ends the paragraph and adds a block;
* `Item` (from `key`, `button`) declares an interface binding;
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
| `command` | `Text -> Action` |
| `int_to_text` | `Int -> Text` |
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
early cutoff, CLI/REPL.

Next: finer-grained incrementality (sub-expressions), exhaustiveness checking,
records and type classes or effect tracking, a stable on-disk format with node
identities, and the WYSIWYG GUI.
