title(1, /*The Software*/);
/*This document is its own editor. No key does anything unless the document binds it: the bindings come from the standard library's editor module, imported by the code cell below (shown as a small gray chip). Moving the cursor onto code, or clicking it, opens its source right there; edits take effect while you type, and moving out closes it. Ctrl+E closes the source and puts the cursor right after the code or opens the source of the text under the cursor. The cursor also stops between cells of code, where typing starts new text. Closing an empty source removes the cell.*/
import std.editor;

title(2, /*Typing, editing and moving*/);
/*Every printable character inserts itself. Enter starts a new line, and long lines wrap. Ctrl+Enter adds a new code cell after the cursor. Ctrl+Z and Ctrl+Y undo and redo, Ctrl+S saves and Ctrl+Q quits.

Shift with the arrows, Home and End selects text; typing replaces the selection. Alt+Up and Alt+Down add a cursor on the line above or below, and every cursor types; Escape goes back to a single cursor.

The mouse is also the document's business: clicks arrive as events to the module's handler, which gets the button (named like keys, with modifiers), the number of clicks and the position. A click places the cursor, Shift+click selects up to it, Alt+click adds a cursor, and a click outside the text leaves no cursor at all.

The module is written in the language: open std.editor to see (and copy) its bindings. Bindings added here take precedence over the imported ones:*/
key("F2", insert("The Software"));

title(2, /*Computed text*/);
let rec fact = fn(n) if n == 0 then 1 else n * fact(n - 1) end;
/*The factorial of 10 is */ show_inline(fact(10)) /*. Click the number to open its source, change the argument, and the text updates as you type.*/

title(2, /*Files*/);
import std.fs;
import std.inline;
/*This document's directory has */ inline.show(length(chars(fs.read_or("hello.sw", "")))) /* characters in hello.sw, read while the document is evaluated: edit that file elsewhere and the number follows. The button below writes a file.*/
button("Write note.txt", fs.write("note.txt", "Written by The Software: olá!\n"));

title(2, /*Buttons and commands*/);
/*Buttons, like keys, come from the document. This one runs a shell command; its output shows in the status bar.*/
button("Say hello", command("echo hello from The Software"));
key("F5", command("date"));
