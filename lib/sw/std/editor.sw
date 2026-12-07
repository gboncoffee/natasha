The editor: the keys and the mouse handler that make a document editable. Every document being edited gets them, as if it imported this module before anything else (its keys can be redefined after, and its own event handlers come before the editor's). Every printable character inserts itself.
<pre>
let printable = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 .,;:!?'\"()[]{}<>-_+=*/\\|@#$%&^~`áàâãéêíóôõúüçÁÀÂÃÉÊÍÓÔÕÚÜÇ";
let typing = map(
  fn(c)
    key(c, insert(c))
  end,
  chars(printable)
);
</pre>
Editing, moving, selecting (Shift), several cursors (Alt+Up, Alt+Down, Escape), undo, saving and opening sources (Ctrl+E), hiding the code of a cell while it is not edited, only its result showing (Ctrl+Shift+E). Ctrl with the arrows moves by words, Ctrl+Backspace and Ctrl+Delete delete them; Ctrl+A selects everything and Ctrl+L the line, Ctrl+Shift+K deletes the line; Ctrl+C, Ctrl+X and Ctrl+V copy, cut and paste; Alt+Left goes back to the document this one was visited from.
<pre>
let keys = [
  key("Enter", either(submit(), insert("\n"))),
  key("Tab", either(expand(), either(next_hole(), insert("  ")))),
  key("Shift+Tab", prev_hole()),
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
  key("Escape", either(cancel(), single_cursor())),
  key("Ctrl+Z", undo()),
  key("Ctrl+Y", redo()),
  key("Ctrl+Shift+Z", redo()),
  key("Ctrl+S", save()),
  key("Ctrl+Q", quit()),
  key("Ctrl+E", toggle_source()),
  key("Ctrl+Shift+E", toggle_code()),
  key("Ctrl+Enter", new_code_cell()),
  key("Ctrl+N", next_suggestion()),
  key("Ctrl+P", prev_suggestion()),
  key("Ctrl+Up", select_parent()),
  key("Ctrl+U", unwrap()),
  key("Alt+Enter", add_sibling()),
  key("Ctrl+Left", move(WordLeft)),
  key("Ctrl+Right", move(WordRight)),
  key("Ctrl+Shift+Left", extend(WordLeft)),
  key("Ctrl+Shift+Right", extend(WordRight)),
  key("Ctrl+Backspace", seq([extend(WordLeft), delete_backward()])),
  key("Ctrl+Delete", seq([extend(WordRight), delete_forward()])),
  key("Ctrl+A", seq([move(DocStart), extend(DocEnd)])),
  key("Ctrl+L", seq([move(LineStart), extend(LineEnd)])),
  key(
    "Ctrl+Shift+K",
    seq(
      [move(LineStart), extend(LineEnd), delete_backward(), delete_backward()]
    )
  ),
  key("Ctrl+C", copy()),
  key("Ctrl+X", cut()),
  key("Ctrl+V", paste()),
  key("Shift+Insert", paste()),
  key("Alt+Left", return()),
  key("Ctrl+T", new_document()),
  key("Ctrl+O", prompt("Open: ", open_document)),
  key("Ctrl+R", prompt("Name: ", rename)),
  key("Ctrl+Shift+L", link_here()),
  key("Ctrl+K", prompt("Link to: ", make_link))
];
</pre>
Structural editing. Code is edited as a tree: in an open cell the cursor selects a slot (a name, a value, a hole shown as ?). The arrows move through the tree: Left and Right to siblings (past the first or the last one, to the parent), Up to the parent and Down to the first child; from the cell itself they leave it. On an expression Right first stops right after it and Left right before it: what is typed there goes with the expression (f(x), then + and Tab right after it, gives f(x) + ?; * and Tab right before it gives ? * f(x)). What is typed fills the slot as it is typed (the cell is evaluated live), and is committed when the cursor leaves it or Enter is pressed. The last word typed in a slot (a name or an operator) is offered the expansions below whose name starts with it (an operator takes what was typed before it: x * then Tab gives x * ?), and then every name in scope (a function expands to a call: factorial gives factorial(?)); Tab accepts the selected one (Ctrl+N and Ctrl+P choose); otherwise Tab goes to the next hole of the cell and Shift+Tab to the previous one (around the cell), or, without other holes, to the next or previous leaf (into a selected node, and out of the cell past its ends), replacing the slot with the expansion, whose holes are filled the same way. Expanding over a node whose parts match the expansion's holes one for one keeps them (let f = ..., then rec, gives let rec f = ...; a * b, then +, gives a + b); otherwise the node goes into the expansion's first hole (5, then +, gives 5 + ?). Ctrl+Up selects the enclosing node, Backspace empties a slot (and removes an empty one from its list, selecting the element before it), Enter commits what was typed and goes to its first hole, or else adds an element after the selected one (an argument, an arm…) as Alt+Enter does (Alt+Enter also adds cells), and Ctrl+U replaces a call with its argument under the cursor.
<pre>
let code_expansions = [
  expansion("let", "let ? = ?"),
  expansion("rec", "let rec ? = ?"),
  expansion("fn", "fn(?) ? end"),
  expansion("if", "if ? then ? else ?"),
  expansion("match", "match ? with | ? => ? end"),
  expansion("call", "?(?)"),
  expansion("list", "[?]"),
  expansion("tuple", "(?, ?)"),
  expansion("quote", "quote { ? }"),
  expansion("splice", "splice { ? }"),
  expansion("key", "key(?, ?)"),
  expansion("button", "button(?, ?)"),
  expansion("+", "? + ?"),
  expansion("-", "? - ?"),
  expansion("*", "? * ?"),
  expansion("/", "? / ?"),
  expansion("++", "? ++ ?"),
  expansion("==", "? == ?"),
  expansion("!=", "? != ?"),
  expansion("<", "? < ?"),
  expansion("<=", "? <= ?"),
  expansion(">", "? > ?"),
  expansion(">=", "? >= ?"),
  expansion("&&", "? && ?"),
  expansion("||", "? || ?")
];
</pre>
Text is formatted by markup, written in the file like HTML: &lt;b&gt; for <b>bold</b>, &lt;i&gt; for <i>italic</i>, &lt;a href="target"&gt; for links, &lt;code&gt; for code in the text and &lt;pre&gt; for a block of it, &lt;h1&gt;… for titles, and &lt;ul&gt;, &lt;ol&gt; and &lt;li&gt; for lists (an &lt;input type="checkbox"/&gt; in an item makes it a checklist item). In the window the markers of spans show (as *, / and […](…)) only while the cursor is on them, a title its level (#1, #2…); a bullet item always shows its dot, a checklist item its box (clicking it checks or unchecks the item). Typing a marker is only typing it: formatting is started by a backslash and its name, then Tab. \bold and \italic open a span right there, \link asks for a target and inserts a link to it (its text can then be changed), \code starts code; alone at the start of a line, \title (or \h1 to \h6), \item, \numbered and \check make it a title or a list item, and \block starts a block of code. Backspace right after a marker (or Delete right before it) removes the formatting, as Ctrl+U does. Enter in an item starts the next one (in an empty one, it ends the list).
<pre>
let markup_expansions = [
  markup("bold", "bold"),
  markup("italic", "italic"),
  markup("link", "link"),
  markup("code", "code"),
  markup("block", "block"),
  markup("title", "heading1"),
  markup("h1", "heading1"),
  markup("h2", "heading2"),
  markup("h3", "heading3"),
  markup("h4", "heading4"),
  markup("h5", "heading5"),
  markup("h6", "heading6"),
  markup("item", "bullet"),
  markup("numbered", "numbered"),
  markup("check", "check")
];
</pre>
Other expansions in the text start with a backslash: \let, \fn, \key and \button start a definition, a function, a key or a button right where the cursor is.
<pre>
let prose_expansions = [
  prose_expansion("let", "let ? = ?"),
  prose_expansion("fn", "let ? = fn(?) ? end"),
  prose_expansion("key", "key(?, ?)"),
  prose_expansion("button", "button(?, ?)")
];
</pre>
A click places the cursor, a double click selects the word and a triple click the line; Shift+click selects up to it, Alt+click adds a cursor, and a click outside the text leaves no cursor. Dragging selects from where the button was pressed.
<pre>
let mouse = on_event(
  (),
  fn(state, ev)
    match ev with
    | Click("Left", 2, p) =>
      (state, seq([move(To(p)), move(WordRight), extend(WordLeft)]))
    | Click("Left", 3, p) =>
      (state, seq([move(To(p)), move(LineStart), extend(LineEnd)]))
    | Click("Left", _, p) => (state, move(To(p)))
    | Drag("Left", from, to) => (state, seq([move(To(from)), extend(To(to))]))
    | Drag("Shift+Left", _, to) => (state, extend(To(to)))
    | Click("Shift+Left", _, p) => (state, extend(To(p)))
    | Click("Alt+Left", _, p) => (state, add_cursor(To(p)))
    | ClickOutside("Left", _) => (state, no_cursor())
    | _ => (state, pass())
    end
  end
);
typing;
keys;
mouse;
code_expansions;
markup_expansions;
prose_expansions;
</pre>
