<h1>The Software</h1>
This document is its own editor. No key does anything unless the document binds it: the bindings come from the standard library's editor module (std/editor), which every document gets. Moving the cursor onto code, or clicking it, opens its structure right there: the cursor selects its parts, and what you type replaces the selected part when you leave it. Typing a word such as let, if or + offers expansions; Tab accepts one, and its holes (shown as ?) are filled the same way. The text is saved like HTML, and formatted by name: \bold then Tab starts <b>bold</b> text, \italic <i>italic</i> text, \link a link, \code code, and \title, \item or \numbered at the start of a line make it a title or a list item. The markers show only while the cursor is on them, and Backspace right after one makes the text plain again. Ctrl+E opens the code as text instead (edits take effect while you type) and closes it again, putting the cursor right after the code. The cursor also stops between cells of code, where typing starts new text.
<h2>Typing, editing and moving</h2>
Every printable character inserts itself. Enter starts a new line, and long lines wrap. Ctrl+Enter adds a new code cell (a hole) after the cursor; Ctrl+Up selects the enclosing part of code, Alt+Enter adds an element after the selected one, and Backspace empties the selected part. Ctrl+Z and Ctrl+Y undo and redo, Ctrl+S saves and Ctrl+Q quits.

Shift with the arrows, Home and End selects text; typing replaces the selection. Alt+Up and Alt+Down add a cursor on the line above or below, and every cursor types; Escape goes back to a single cursor.

The mouse is also the document's business: clicks arrive as events to the module's handler, which gets the button (named like keys, with modifiers), the number of clicks and the position. A click places the cursor, Shift+click selects up to it, Alt+click adds a cursor, and a click outside the text leaves no cursor at all.

The module is written in the language: open std/editor.sw in the library to see (and copy) its bindings. Bindings added here take precedence over the editor's, and the document's own event handlers come before its mouse handler:
<pre>
key("F2", insert("The Software"));
</pre>
<h2>Computed text</h2>
<pre>
let rec fact = fn(n)
  if n == 0 then
    1
  else
    n * fact(n - 1)
end;
</pre>
The factorial of 10 is <code>show_inline(fact(10))</code>. Click the number to open its source, change the argument, and the text updates as you type.
<h2>Files</h2>
<pre>
let fs = import "std/fs";
let hypertext = import "std/hypertext";
</pre>
This document's directory has <code>hypertext.show(length(chars(fs.read_or("hello.sw", ""))))</code> characters in hello.sw, read while the document is evaluated: edit that file elsewhere and the number follows. The button below writes a file.
<pre>
button(
  "Write note.txt",
  fs.write("note.txt", "Written by The Software: olá!\n")
);
</pre>
<h2>Buttons and commands</h2>
Buttons, like keys, come from the document. This one runs a shell command; its output shows in the status bar.
<pre>
button("Say hello", command("echo hello from The Software", ""));
key("F5", command("date", ""));
</pre>
<h2>Buttons in the text, windows and live output</h2>
<pre>
let ui = import "std/ui";
</pre>
Buttons can also sit inside the text, where they are written: <code>ui.button("say hello", command("echo hello from the text", ""))</code>. A command can write its output to a file as it runs (command("ls", "mem:ls"): the second argument is the file, here an anonymous one, kept in memory), and a cell reading that file follows it live; std/ui builds on that: <code>ui.button("run ls -la in a window", ui.run("ls -la; sleep 1; echo done"))</code> opens a new window with a document showing the output while it arrives. <code>ui.window("Open hello.sw in a window", "./hello.sw")</code> does the same with any document. The mouse selects by dragging, double clicks select words; Ctrl+C, Ctrl+X and Ctrl+V copy, cut and paste, Ctrl with the arrows moves by words.
<h2>Exporting</h2>
The window is one way to show a document; render backends are others. A backend is a function of the document's content, written in the language: these buttons render this document as Markdown and as HTML, next to it. From the command line, sw export std/hypertext/render.html editor.sw does the same.
<pre>
let render = import "std/hypertext/render";
button("Export Markdown", export("editor.md", render.markdown));
button("Export HTML", export("editor.html", render.html));
</pre>
