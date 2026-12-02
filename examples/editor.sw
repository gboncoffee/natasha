title(1, /*The Software*/);
/*This document is its own editor. No key does anything unless a cell of the document binds it: the bindings are the code cells shown as small gray chips. Moving the cursor onto code, or clicking it, opens its source right there; edits take effect while you type, and moving out closes it. Ctrl+E closes the source and puts the cursor right after the code or opens the source of the text under the cursor. The cursor also stops between cells of code, where typing starts new text. Closing an empty source removes the cell.*/

title(2, /*Typing*/);
/*Every printable character is bound to inserting itself, by the code below.*/
let rec map = fn(f, xs) match xs with | [] => [] | Cons(x, rest) => Cons(f(x), map(f, rest)) end end;
let printable = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 .,;:!?'\"()[]{}<>-_+=*/\\|@#$%&^~`áàâãéêíóôõúüçÁÀÂÃÉÊÍÓÔÕÚÜÇ";
map(fn(c) key(c, insert(c)) end, chars(printable));

title(2, /*Editing and moving*/);
/*Text is shown as it is written, like in a plain text editor: Enter starts a new line, and long lines wrap. Ctrl+Enter adds a new code cell after the cursor. Ctrl+Z and Ctrl+Y undo and redo, Ctrl+S saves and Ctrl+Q quits.

Shift with the arrows, Home and End selects text; typing replaces the selection. Alt+Up and Alt+Down add a cursor on the line above or below, and every cursor types; Escape goes back to a single cursor.*/
[
  key("Enter", insert("\n")),
  key("Tab", insert("  ")),
  key("Backspace", delete_backward()),
  key("Delete", delete_forward()),
  key("Left", move(Left)),
  key("Right", move(Right)),
  key("Up", move(Up)),
  key("Down", move(Down)),
  key("Home", move(LineStart)),
  key("End", move(LineEnd)),
  key("Ctrl+Home", move(DocStart)),
  key("Ctrl+End", move(DocEnd)),
  key("Shift+Left", extend(Left)),
  key("Shift+Right", extend(Right)),
  key("Shift+Up", extend(Up)),
  key("Shift+Down", extend(Down)),
  key("Shift+Home", extend(LineStart)),
  key("Shift+End", extend(LineEnd)),
  key("Ctrl+Shift+Home", extend(DocStart)),
  key("Ctrl+Shift+End", extend(DocEnd)),
  key("Alt+Up", add_cursor(Up)),
  key("Alt+Down", add_cursor(Down)),
  key("Escape", single_cursor()),
  key("Ctrl+Z", undo()),
  key("Ctrl+Y", redo()),
  key("Ctrl+Shift+Z", redo()),
  key("Ctrl+S", save()),
  key("Ctrl+Q", quit()),
  key("Ctrl+E", toggle_source()),
  key("Ctrl+Enter", new_code_cell())
];

title(2, /*The mouse*/);
/*The mouse is also the document's business: clicks arrive as events to the handler below, which gets the button (named like keys, with modifiers), the number of clicks and the position. A click places the cursor, Shift+click selects up to it, Alt+click adds a cursor, and a click outside the text leaves no cursor at all (as when the document opens). Other events pass on to the key bindings.*/
on_event((), fn(state, ev) match ev with
  | Click("Left", _, p) => (state, move(To(p)))
  | Click("Shift+Left", _, p) => (state, extend(To(p)))
  | Click("Alt+Left", _, p) => (state, add_cursor(To(p)))
  | ClickOutside("Left", _) => (state, no_cursor())
  | _ => (state, pass())
end end);

title(2, /*Computed text*/);
let rec fact = fn(n) if n == 0 then 1 else n * fact(n - 1) end;
/*The factorial of 10 is */ show_inline(fact(10)) /*. Click the number to open its source, change the argument, and the text updates as you type.*/

title(2, /*Buttons and commands*/);
/*Buttons, like keys, come from the document. This one runs a shell command; its output shows in the status bar.*/
button("Say hello", command("echo hello from The Software"));
key("F5", command("date"));
