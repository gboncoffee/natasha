title(1, /*The Software*/);
/*This document is its own editor. No key does anything unless a cell of the document binds it: the bindings are the code cells shown as small gray chips. Put the cursor on any text or chip and press Ctrl+E to open its source; edits take effect while you type, and Ctrl+E closes the source again. Closing an empty source removes the cell.*/

title(2, /*Typing*/);
/*Every printable character is bound to inserting itself, by the code below.*/
let rec map = fn(f, xs) match xs with | [] => [] | Cons(x, rest) => Cons(f(x), map(f, rest)) end end;
let printable = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 .,;:!?'\"()[]{}<>-_+=*/\\|@#$%&^~`áàâãéêíóôõúüçÁÀÂÃÉÊÍÓÔÕÚÜÇ";
map(fn(c) key(c, insert(c)) end, chars(printable));

title(2, /*Editing and moving*/);
/*Enter starts a new paragraph (Shift+Enter inserts a single line break, useful in code). Ctrl+Enter adds a new code cell after the cursor. Ctrl+Z and Ctrl+Y undo and redo, Ctrl+S saves and Ctrl+Q quits.*/
[
  key("Enter", insert("\n\n")),
  key("Shift+Enter", insert("\n")),
  key("Tab", insert("  ")),
  key("Backspace", delete_backward()),
  key("Delete", delete_forward()),
  key("Left", cursor_left()),
  key("Right", cursor_right()),
  key("Up", cursor_up()),
  key("Down", cursor_down()),
  key("Home", cursor_line_start()),
  key("End", cursor_line_end()),
  key("Ctrl+Home", cursor_doc_start()),
  key("Ctrl+End", cursor_doc_end()),
  key("Ctrl+Z", undo()),
  key("Ctrl+Y", redo()),
  key("Ctrl+Shift+Z", redo()),
  key("Ctrl+S", save()),
  key("Ctrl+Q", quit()),
  key("Ctrl+E", toggle_source()),
  key("Ctrl+Enter", new_code_cell())
];

title(2, /*Computed text*/);
let rec fact = fn(n) if n == 0 then 1 else n * fact(n - 1) end;
/*The factorial of 10 is */ show_inline(fact(10)) /*. Open the source of the number with Ctrl+E, change the argument, and the text updates as you type.*/

title(2, /*Buttons and commands*/);
/*Buttons, like keys, come from the document. This one runs a shell command; its output shows in the status bar.*/
button("Say hello", command("echo hello from The Software"));
key("F5", command("date"));
