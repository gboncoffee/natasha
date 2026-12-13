---
name: add-command
description: Add a new editor command to Natasha (natasha-editor / natasha-gui) — wires it into the Alt+X command prompt, the menu bar and, when it makes sense, a key binding, with docs and tests. Use whenever the user asks for a new action, command, shortcut or menu item in the editor.
---

# Adding a command

A *command* is something the editor does, reachable in three ways that must
stay in sync:

1. **By name**, in the `Command: ` prompt (`Alt+X`) — `COMMANDS` in
   `crates/natasha-editor/src/keys.rs`.
2. **From the menu bar** — `MENUS` in the same file (the GUI draws it from
   there; `crates/natasha-gui` needs no change).
3. **By a key**, when one makes sense — `binding()` and `KEYMAP` in the same
   file.

Every command runs an `Action` (`crates/natasha-editor/src/action.rs`), executed
by `Editor::exec` (`crates/natasha-editor/src/editor.rs`). Read those three files
before starting.

## Steps

### 1. The action

Reuse an existing `Action` when one already does the job (possibly a
`Seq(vec![...])` of them, like `select-line`). Otherwise:

- Add a variant to `Action`, with a `///` doc comment saying what it does.
- Handle it in `Editor::exec`. Return `false` when it does not apply (so
  `Action::Either` can fall through) and set `self.status` to say why when
  the user should know.
- Classify it in `Action::edits()`: list it with the non-editing actions if
  it can never change the text (it then does not open an undo step).
- If the command needs a line of input from the user, add a `PromptKind`
  variant (with its `question()`), map it to its action in the
  `Action::Submit | Action::SubmitTyped` arm of `exec`, and give it
  candidates in `Editor::candidates` (fuzzy-completed; `vec![]` when any
  text is fine). The command itself is then `Action::Prompt(kind)`.

### 2. The name (`COMMANDS`)

Add `(name, key, description)` to `COMMANDS`, near related commands:

- `name`: kebab-case, verb first when natural (`delete-line`,
  `toggle-panel`, `new-document`). It is what users type after `Alt+X`, so
  keep it short and guessable.
- `key`: the key name as `binding()` matches it (`"Ctrl+Shift+L"`), or `""`.
- `description`: lowercase, imperative, no final period — the same wording
  as its `KEYMAP` entry when it has one.

`command(name)` derives the action from the key's binding. **A command with
no key needs an explicit arm in `command()`** (like `code-block`).

### 3. The key (only if it makes sense)

Give a key to commands used often or while typing; leave rarely used ones
to `Alt+X` and the menu. Then:

- Check the key is free: read every arm of `binding()` (and remember that
  `Ctrl+C/X/V`, `Ctrl+Z/Y` and similar follow platform conventions). Never
  rebind an existing key without asking the user.
- Key names follow the module doc of `keys.rs`: modifiers in the order
  `Ctrl+`, `Alt+`, `Shift+`; letters uppercase.
- Add the arm to `binding()` and a line to `KEYMAP`.
- If the key needs to mean something else while a prompt is open, handle
  it in `Editor::prompt_edit`.

### 4. The menu (`MENUS`)

Add `(label, name)` to the fitting menu — File (documents), Edit (text and
selections), Format (markup), Go (moving and links), View (what is shown) —
or a new menu if none fits. Labels are Title Case and end with `…` when the
command asks for more input (`Open…`). Group with `("", "")` separators.
The shortcut shown next to it comes from `COMMANDS`, nothing to add.

### 5. Docs

Update `README.md`: the keys table (if it has a key) and the prose section
describing that area of the editor. The README is written in English, in the
plain, descriptive style already there.

### 6. Tests

- The unit test `keys::tests::commands` already checks every `COMMANDS`
  entry resolves and every `MENUS` item names a command — run it.
- Add a test for the behavior itself in `crates/natasha-editor/tests/` (
  `editing.rs` for text, `documents.rs` for documents/links/prompts), driving
  it through keys (`keys(&mut e, &["Alt+X"])`, `typing(...)`, `Enter`) the
  way the existing tests do.
- Run `cargo build` and `cargo test` (whole workspace); fix any warning.

## Checklist

- [ ] `Action` (reused or new, handled in `exec`, classified in `edits()`)
- [ ] `COMMANDS` entry (+ `command()` arm if it has no key)
- [ ] key in `binding()` + `KEYMAP`, if it gets one (checked free)
- [ ] `MENUS` item
- [ ] README updated
- [ ] test added; `cargo test` passes with no warnings
