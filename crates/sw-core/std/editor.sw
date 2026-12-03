/*The editor: the keys and the mouse handler that make a document editable. A document gets them all with import std.editor; its own bindings (and handlers, which come first in document order) can be added around the import.*/

/*Every printable character inserts itself.*/
let printable = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 .,;:!?'\"()[]{}<>-_+=*/\\|@#$%&^~`áàâãéêíóôõúüçÁÀÂÃÉÊÍÓÔÕÚÜÇ";
let typing = map(fn(c) key(c, insert(c)) end, chars(printable));

/*Editing, moving, selecting (Shift), several cursors (Alt+Up, Alt+Down, Escape), undo, saving and opening sources.*/
let keys = [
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

/*A click places the cursor, Shift+click selects up to it, Alt+click adds a cursor, and a click outside the text leaves no cursor.*/
let mouse = on_event((), fn(state, ev)
  match ev with
  | Click("Left", _, p) => (state, move(To(p)))
  | Click("Shift+Left", _, p) => (state, extend(To(p)))
  | Click("Alt+Left", _, p) => (state, add_cursor(To(p)))
  | ClickOutside("Left", _) => (state, no_cursor())
  | _ => (state, pass())
  end
end);

typing;
keys;
mouse;
