<h1>The Software — Language Reference</h1>

<h2>Overview</h2>

The Software's language is a pure, statically typed functional language embedded in live hypertext documents. A <code>code(".sw")</code> file is text with HTML-like markup; code lives in blocks (<code>code("<pre>")</code>) and inline in the text (<code>code("<code>")</code>), and the document is re-evaluated incrementally as it is edited.

<ul>
<li><b>Documents are programs and modules.</b> Every document is a module: its <code>code("let")</code> and <code>code("type")</code> definitions are its exports; its expression cells produce content (text, titles, buttons, key bindings).</li>
<li><b>Cells are the unit of evaluation.</b> Each top-level item of a code block, each run of text between blocks, and each inline <code>code("<code>")</code> is a cell. A broken cell only blocks the cells that depend on it.</li>
<li><b>Typed and pure.</b> Hindley-Milner inference with let-polymorphism and algebraic data types; evaluation never performs side effects — effects are <code>code("Action")</code> values run by the host when a key or button fires.</li>
<li><b>Code is data.</b> Typed, hygienic quotations (<code>code("quote")</code>/<code>code("splice")</code>) give staged macros.</li>
<li><b>The editor is written in the language.</b> The window has no built-in keys; <code>code("std/editor")</code> binds every key and click, and documents may override them.</li>
</ul>

<code>code(
  "cargo run -p sw-gui                              # WYSIWYG editor at ~/sw/first.sw\ncargo run -p sw-cli -- render examples/hello.sw  # render to the terminal\ncargo run -p sw-cli -- repl examples/hello.sw    # REPL"
)</code>

The CLI also offers <code>code("sw export")</code>, <code>code("sw check")</code> and <code>code("sw fmt")</code> (canonical printing).

<h2>Lexical structure</h2>

Code alternates between script mode and prose mode: <code>code("/*")</code> enters prose and <code>code("*/")</code> leaves it. There are no line comments; a prose literal is the way to put text in code.

<ul>
<li><b>Prose literal</b> — Form: <code>code("/* rich text */")</code>; Notes: Type <code>code("Inline")</code>. Kept exactly as written, spaces and newlines included. <code>code("\\")</code> escapes the next character (<code>code("\\*/")</code>).</li>
<li><b>Text literal</b> — Form: <code>code("\"...\"")</code>; Notes: Type <code>code("Text")</code>. Escapes <code>code("\\n")</code>, <code>code("\\t")</code>, <code>code("\\r")</code>; <code>code("\\x")</code> is <code>code("x")</code>. Unicode scalar values; lengths and indices count characters.</li>
<li><b>Integer</b> — Form: <code>code("42")</code>; Notes: Type <code>code("Int")</code> (64-bit). No negative literal: <code>code("-3")</code> is negation.</li>
<li><b>Boolean</b> — Form: <code>code("true")</code>, <code>code("false")</code>; Notes: Type <code>code("Bool")</code>.</li>
<li><b>Lower identifier</b> — Form: <code>code("foo")</code>, <code>code("_x1")</code>; Notes: Values, functions, type variables. Starts with a lowercase letter or <code>code("_")</code>.</li>
<li><b>Upper identifier</b> — Form: <code>code("Some")</code>, <code>code("Tree")</code>; Notes: Constructors and types.</li>
<li><b>Qualified name</b> — Form: <code>code("list.map")</code>, <code>code("shapes.Circle")</code>; Notes: Segments joined by <code>code(".")</code> with no spaces; one token. Keywords are never qualified.</li>
<li><b>Hole</b> — Form: <code>code("?")</code>; Notes: An expression, pattern, type or binder not yet given. A cell with holes is an error until they are filled.</li>
</ul>

<b>Keywords:</b> <code>code(
  "let rec in fn end if then else match with type quote splice true false import"
)</code>.

<b>Symbols:</b> <code>code("=> -> == != <= >= && || ++ ( ) { } [ ] , ; : = | + - * / < > ! ?")</code>.

Items are separated by an optional <code>code(";")</code>.

<h2>Values and types</h2>

Types are inferred (Hindley-Milner with let-polymorphism); annotations are optional. Types and constructors of the language are always in scope.

<ul>
<li><b><code>code("Int")</code>, <code>code("Bool")</code>, <code>code("Text")</code>, <code>code("()")</code></b> — Values / constructors: literals, <code>code("()")</code>; Purpose: Basic data</li>
<li><b><code>code("(A, B)")</code></b> — Values / constructors: <code>code("(a, b)")</code>; Purpose: Tuples</li>
<li><b><code>code("A -> B")</code>, <code>code("(A, B) -> C")</code></b> — Values / constructors: <code>code("fn ... end")</code>; Purpose: Functions with a fixed number of arguments</li>
<li><b><code>code("List<a>")</code></b> — Values / constructors: <code>code("Nil")</code>, <code>code("Cons(a, List<a>)")</code>, <code>code("[1, 2, 3]")</code>; Purpose: Lists</li>
<li><b><code>code("Option<a>")</code></b> — Values / constructors: <code>code("None")</code>, <code>code("Some(a)")</code>; Purpose: Optional values</li>
<li><b><code>code("Result<a, e>")</code></b> — Values / constructors: <code>code("Ok(a)")</code>, <code>code("Err(e)")</code>; Purpose: Fallible results</li>
<li><b><code>code("Inline")</code></b> — Values / constructors: prose literals, <code>code("text")</code>, <code>code("bold")</code>…; Purpose: Rich text inside a line</li>
<li><b><code>code("Block")</code></b> — Values / constructors: <code>code("paragraph")</code>, <code>code("heading")</code>, <code>code("title")</code>; Purpose: Content that ends a run of text</li>
<li><b><code>code("Item")</code></b> — Values / constructors: <code>code("key")</code>, <code>code("button")</code>, <code>code("on_event")</code>, <code>code("expansion")</code>, <code>code("prose_expansion")</code>, <code>code("markup")</code>; Purpose: Interface bindings declared by the document</li>
<li><b><code>code("Action")</code></b> — Values / constructors: <code>code("command")</code>, <code>code("insert")</code>, <code>code("move")</code>, <code>code("seq")</code>…; Purpose: Effects, run by the host on events</li>
<li><b><code>code("Doc")</code></b> — Values / constructors: <code>code("load(path)")</code>; Purpose: A document seen through its names</li>
<li><b><code>code("Code<a>")</code></b> — Values / constructors: <code>code("quote { e }")</code>; Purpose: Typed code (macros)</li>
<li><b><code>code("Event")</code></b> — Values / constructors: <code>code("Key(Text)")</code>, <code>code("Click(Text, Int, Position)")</code>, <code>code("ClickOutside(Text, Int)")</code>, <code>code("Drag(Text, Position, Position)")</code>; Purpose: Input events</li>
<li><b><code>code("Motion")</code></b> — Values / constructors: <code>code("Left")</code>, <code>code("Right")</code>, <code>code("Up")</code>, <code>code("Down")</code>, <code>code("LineStart")</code>, <code>code("LineEnd")</code>, <code>code("DocStart")</code>, <code>code("DocEnd")</code>, <code>code("WordLeft")</code>, <code>code("WordRight")</code>, <code>code("To(Position)")</code>; Purpose: Cursor motions</li>
<li><b><code>code("Position")</code></b> — Values / constructors: opaque; Purpose: A place in the document</li>
</ul>

<h3>User-defined types</h3>

Algebraic data types, optionally parameterized, are declared with <code>code("type")</code>:

<code>code(
  "type Shape = Circle(Int) | Rect(Int, Int);\ntype Tree<a> = Leaf | Node(Tree<a>, a, Tree<a>);"
)</code>

Equality (<code>code("==")</code>, <code>code("!=")</code>) is structural.

<h2>Items and expressions</h2>

A code block holds items; each item is a cell. Top-level definitions are order independent.

<h3>Items</h3>

<ul>
<li><b>Definition</b> — <code>code("let name = expr;")</code></li>
<li><b>Annotated definition</b> — <code>code("let name: Type = expr;")</code></li>
<li><b>Recursive function</b> — <code>code("let rec name = fn(...) ... end;")</code></li>
<li><b>Type declaration</b> — <code>code("type Tree<a> = Leaf | Node(Tree<a>, a, Tree<a>);")</code></li>
<li><b>Qualified import</b> — <code>code("let list = import \"std/list\";")</code></li>
<li><b>Import for its effects</b> — <code>code("import \"./keys\";")</code></li>
<li><b>Expression</b> — <code>code("expr;")</code> — document content or an output</li>
</ul>

<h3>Expressions</h3>

<ul>
<li><b>Local binding</b> — <code>code("let x = e in body")</code> (also <code>code("let rec")</code>)</li>
<li><b>Conditional</b> — <code>code("if c then a else b")</code></li>
<li><b>Function</b> — <code>code("fn(x, y: Int) body end")</code></li>
<li><b>Call</b> — <code>code("f(a, b)")</code></li>
<li><b>Pattern match</b> — <code>code("match e with | pattern => expr | ... end")</code></li>
<li><b>Tuple, list, unit</b> — <code>code("(a, b)")</code>, <code>code("[1, 2, 3]")</code>, <code>code("()")</code></li>
<li><b>Quotation / splice</b> — <code>code("quote { e }")</code>, <code>code("splice { e }")</code></li>
<li><b>Hole</b> — <code>code("?")</code></li>
</ul>

<h3>Patterns</h3>

Patterns in <code>code("match")</code> arms: constructors with sub-patterns (<code>code("Some(x)")</code>, <code>code("Cons(h, t)")</code>), list literals (<code>code("[]")</code>), tuples (<code>code("(a, b)")</code>), literals, variables and the wildcard <code>code("_")</code>.

<code>code("match xs with\n  | [] => 0\n  | Cons(h, _) => h\nend")</code>

<h3>Operators</h3>

All binary operators are left-associative. From lowest to highest precedence:

<ul>
<li><b>1</b> — Operators: <code>code("||")</code>; Meaning: Boolean or</li>
<li><b>2</b> — Operators: <code>code("&&")</code>; Meaning: Boolean and</li>
<li><b>3</b> — Operators: <code>code("== != < <= > >=")</code>; Meaning: Structural equality, integer comparison</li>
<li><b>4</b> — Operators: <code>code("+ - ++")</code>; Meaning: Integer addition and subtraction, <code>code("Text")</code> concatenation</li>
<li><b>5</b> — Operators: <code>code("* /")</code>; Meaning: Integer multiplication and division</li>
<li><b>prefix</b> — Operators: <code>code("- !")</code>; Meaning: Negation, boolean not</li>
</ul>

<h2>Functions, closures and macros</h2>

Functions are first-class closures with a fixed number of arguments: <code>code("fn(x, y) ... end")</code> has type <code>code("(a, b) -> c")</code>, and a call must pass exactly that many. Parameters may be annotated (<code>code("fn(n: Int) ... end")</code>). Recursion needs <code>code("let rec")</code>, at the top level or locally.

<code>code(
  "let rec fact = fn(n) if n < 1 then 1 else n * fact(n - 1) end;\nlet add = fn(a) fn(b) a + b end end;"
)</code>

Functions are compiled with flat closure conversion and run on a tree-walking interpreter. For incremental evaluation, functions and code are compared by their inputs, not structurally.

<h3>Code as a value</h3>

<code>code("quote { e }")</code> has type <code>code("Code<T>")</code> when <code>code("e : T")</code>; <code>code("splice { c }")</code> has type <code>code("T")</code> when <code>code("c : Code<T>")</code>. Quotations are typed, so generated code is well typed by construction, and hygienic: binders are renamed each time a quotation is evaluated.

<ul>
<li>Inside a quotation, <code>code("splice")</code> inserts code (antiquotation).</li>
<li>At the top of a cell, outside any quotation, <code>code("splice")</code> is a <b>macro</b>: its body runs at compile time and its result replaces it.</li>
<li>Each <code>code("quote")</code> raises the stage and each <code>code("splice")</code> lowers it. A variable is usable only at its stage or later; a run-time value used inside a quotation is embedded (cross-stage persistence).</li>
</ul>

<code>code(
  "let rec power = fn(n, x)\n  if n == 0 then quote { 1 } else quote { splice { x } * splice { power(n - 1, x) } }\nend;\nlet cube = fn(y) splice { power(3, quote { y }) } end;"
)</code>

<code>code("cube")</code> expands to <code>code("fn(y) y * (y * (y * 1)) end")</code>. Currying is explicit: <code>code("fn(a) fn(b) a + b end end")</code> is called as <code>code("add(1)(2)")</code>.

<h2>Modules, names and files</h2>

Any document is a module; its <code>code("let")</code> and <code>code("type")</code> definitions are its exports. <code>code("import")</code> is a top-level item that binds a module to a name, and its definitions, types and constructors are reached through it (<code>code("list.map")</code>, <code>code("shapes.Circle(1)")</code>).

<code>code(
  "let list = import \"std/list\";\nlet keys = import \"./ui/keys\";\nlet shapes = import \"/home/me/shapes\";\nlet text = import \"std/text\";\nlet join = text.join;\nimport \"./keys\";\nlet builtin = import \"builtin\";"
)</code>

<ul>
<li><b>Paths</b> resolve like a shell: <code>code("/a/b")</code> absolute, <code>code("./a/b")</code> and <code>code("../a/b")</code> relative to the importing document, anything else in the library directory (<code>code("$SW_LIB")</code>, or <code>code("../lib/sw")</code> from the program). <code>code(".sw")</code> is added when missing. <code>code("builtin")</code> is the virtual module of builtin functions.</li>
<li><b>Scope:</b> two imports cannot share a name; own definitions win over the prelude; a definition aliasing a qualified name (<code>code("let join = text.join")</code>) brings it in unqualified.</li>
<li><b>Interface items:</b> importing applies the module's keys, buttons and event handlers at the import, once per module. Its text and outputs are not shown; its errors are, at the import. <code>code("import \"./keys\";")</code> imports only for these.</li>
<li><b>No cycles.</b> A module changed on disk is reloaded, and only what depends on it is recomputed.</li>
<li><b>Prelude:</b> every module implicitly imports <code>code("std/prelude")</code> unqualified, except the prelude and the modules it is built from.</li>
<li><b>Editor:</b> the document being edited (not its imports) also gets the items of <code>code("std/editor")</code>; its own keys and handlers take precedence.</li>
</ul>

<h3>Loading documents at run time</h3>

<code>code("load(path)")</code> is an expression of type <code>code("Doc")</code>, usable anywhere and with computed paths. <code>code("d.foo")</code> reads the definition <code>code("foo")</code> of loaded document <code>code("d")</code> (values only). Its type is inferred from use and checked at run time; annotate when the use says nothing (<code>code("let m: Int = d.n")</code>). The document loads on first use and its users re-evaluate when the file changes. Calling it, <code>code("d()")</code>, is the action of visiting it; <code>code("return()")</code> goes back.

<code>code(
  "let visit = fn(doc) let d = load(doc) in d() end;\nbutton(\"Notes\", visit(\"./notes\"));"
)</code>

<h3>Names</h3>

Documents, modules and files are named by a path on disk; there are no protocols. Everything that reads, writes, saves, imports, loads or visits uses that name. <code>code("rename(path)")</code> gives the edited document another name: it is saved there, and its relative names resolve next to it.

Your documents live in <code>code("~/sw")</code> (<code>code("$SW_HOME/sw")</code> when set). The editor always opens <code>code("~/sw/first.sw")</code>, named <code>code("first")</code>; a plain name like <code>code("notes")</code> is <code>code("~/sw/notes.sw")</code>.

<code>code("temp_dir()")</code> (<code>code("() -> Text")</code>, in <code>code("builtin")</code>) is a per-user directory for files that need not last (<code>code("$TMPDIR/sw-$USER")</code>). <code>code("std/ui")</code>'s <code>code("run")</code> writes a command's output and the document showing it there.

<h3>Files</h3>

<code>code("read_file")</code> runs during evaluation, and the file becomes an input of its cell: when it changes, the cell and its dependents re-evaluate. Writing is an <code>code("Action")</code> (<code>code("write_file")</code>), so evaluation never writes. <code>code("command(\"make\", \"./build.log\")")</code> with a cell reading <code>code("./build.log")</code> shows a build's output live.

<h2>Documents and markup</h2>

A <code>code(".sw")</code> document is text with HTML-like markup. Everything outside a tag is text, kept exactly as written: there are no paragraphs, only lines. This reference is itself one.

<code>code(
  "<meta creation=\"2026-12-06T14:30:05-03:00\" modification=\"2026-12-06T15:02:11-03:00\"/>\n<h1>A title</h1>\n\nText with <b>bold</b>, <i>italic</i>, a <a href=\"notes#ideas\">link</a>,\nand code in the text: 5! is <code>show_inline(fact(5))</code>.\n<ul>\n<li>an item</li>\n<li><input type=\"checkbox\" checked/> a done checklist item</li>\n</ul>\n<pre>\nlet rec fact = fn(n) if n < 1 then 1 else n * fact(n - 1) end;\nkey(\"F5\", command(\"date\", \"\"));\n</pre>"
)</code>

<ul>
<li><b><code>code("<meta creation=… modification=…/>")</code></b> — Optional first line: document metadata, not part of its text</li>
<li><b><code>code("<b>")</code>, <code>code("<i>")</code></b> — Bold and italic spans; nestable, closed on their line</li>
<li><b><code>code("<a href=\"target\">")</code></b> — A link span (no link inside it)</li>
<li><b><code>code("<h1>")</code>…<code>code("<h6>")</code></b> — The line is a title</li>
<li><b><code>code("<ul>")</code>, <code>code("<ol start=\"3\">")</code>, <code>code("<li value=\"7\">")</code></b> — Bullet and numbered lists, one line per item, nested lists after an item's text</li>
<li><b><code>code("<input type=\"checkbox\"/>")</code> (<code>code("checked")</code>)</b> — At the start of an item: a checklist item</li>
<li><b><code>code("<code>…</code>")</code></b> — An expression inside the text, shown as <code>code("show_inline")</code> shows its value</li>
<li><b><code>code("<pre>")</code> … <code>code("</pre>")</code></b> — A block of code (any items), each tag alone on a line</li>
<li><b><code>code("<pre closed>")</code> … <code>code("</pre>")</code></b> — A block of closed code: only each cell's result shows. <code>code("toggle_code()")</code> closes or opens a cell as an undoable edit; open and closed cells side by side are written in separate blocks</li>
</ul>

Only <code>code("<")</code> and <code>code(">")</code> are escaped (<code>code("&lt;")</code>, <code>code("&gt;")</code>; <code>code("&amp;")</code> where ambiguous, <code>code("&quot;")</code> in attributes). Unknown tags are text. Code is written verbatim, <code>code("<")</code> included, up to its closing tag. <code>code("sw fmt")</code> prints the canonical form.

<h3>Cells</h3>

The text between two code blocks is one cell (a string, formatting as ranges over it, and its inline code). Each item of a block is a cell, and each inline <code>code("<code>")</code> is evaluated on its own: typing text does not re-evaluate it, and its error shows in place.

<h3>What expression cells produce</h3>

<ul>
<li><b><code>code("Inline")</code></b> — Appended to the current run of text</li>
<li><b><code>code("Block")</code></b> — Ends the run of text and adds a block</li>
<li><b><code>code("Item")</code></b> — Declares a key, button, event handler, expansion or markup</li>
<li><b>Non-empty <code>code("List")</code> of these</b> — Each element added</li>
<li><b><code>code("()")</code></b> — Nothing</li>
<li><b>Anything else</b> — An output block (<code>code("3 : Int")</code>)</li>
</ul>

<h3>Links and anchors</h3>

<code>code("<a href=\"target\">")</code> in text and <code>code("goto(target)")</code> in code follow a link; <code>code("anchor(name)")</code> marks a place that stays put as the document changes.

<ul>
<li><b><code>code("notes")</code></b> — Start of <code>code("~/sw/notes.sw")</code> (<code>code("first")</code> is <code>code("~/sw/first.sw")</code>)</li>
<li><b><code>code("notes#ideas")</code></b> — Anchor <code>code("ideas")</code> of <code>code("notes")</code></li>
<li><b><code>code("notes@3")</code></b> — Cell 3, counting from 0</li>
<li><b><code>code("notes@3.120")</code></b> — Character 120 of the text of cell 3</li>
<li><b><code>code("#ideas")</code>, <code>code("@3.5")</code></b> — A place in the same document</li>
</ul>

<h3>Render backends</h3>

A render backend is a function <code>code("List<Content> -> Text")</code>, written in the language, that turns the evaluated document into a format. <code>code("std/hypertext/render")</code> provides <code>code("markdown")</code> and <code>code("html")</code>; use them with <code>code("export(path, backend)")</code> or <code>code("sw export")</code>.

<code>code(
  "type Attr    = Font(Text) | Size(Int) | Italic | Bold | Underline | Strike | Color(Text) | Background(Text)\ntype Rich    = Plain(Text) | Styled(Attr, List<Rich>)\ntype Content = Paragraph(List<Rich>) | Heading(Int, List<Rich>)\n             | Item(Int, Text, List<Rich>) | Output(Text, Text) | Error(Text)"
)</code>

<h2>Standard library</h2>

The standard library lives in <code>code("lib/sw/std")</code>, one module per feature; <code>code("import \"std/list\"")</code> loads <code>code("lib/sw/std/list.sw")</code>.

<ul>
<li><b><code>code("std/prelude")</code></b> — Imported by every module: the document and editing builtins, <code>code("title")</code> and <code>code("code")</code>, and <code>code("map")</code>, <code>code("filter")</code>, <code>code("fold_left")</code>, <code>code("fold_right")</code>, <code>code("length")</code>, <code>code("reverse")</code>, <code>code("append")</code>, <code>code("concat")</code>, <code>code("range")</code></li>
<li><b><code>code("std/list")</code></b> — <code>code("map")</code>, <code>code("filter")</code>, <code>code("fold_left")</code>, <code>code("fold_right")</code>, <code>code("length")</code>, <code>code("reverse")</code>, <code>code("append")</code>, <code>code("concat")</code>, <code>code("concat_map")</code>, <code>code("any")</code>, <code>code("all")</code>, <code>code("find")</code>, <code>code("nth")</code>, <code>code("range")</code>, <code>code("is_empty")</code></li>
<li><b><code>code("std/option")</code></b> — <code>code("map")</code>, <code>code("and_then")</code>, <code>code("with_default")</code>, <code>code("is_some")</code>, <code>code("is_none")</code></li>
<li><b><code>code("std/result")</code></b> — <code>code("map")</code>, <code>code("map_err")</code>, <code>code("and_then")</code>, <code>code("with_default")</code>, <code>code("to_option")</code>, <code>code("is_ok")</code></li>
<li><b><code>code("std/text")</code></b> — <code>code("length")</code>, <code>code("slice")</code>, <code>code("char_at")</code>, <code>code("chars")</code>, <code>code("from_chars")</code>, <code>code("concat")</code>, <code>code("join")</code>, <code>code("split")</code>, <code>code("lines")</code>, <code>code("trim")</code>, <code>code("trim_start")</code>, <code>code("trim_end")</code>, <code>code("replace")</code>, <code>code("starts_with")</code>, <code>code("ends_with")</code>, <code>code("contains")</code>, <code>code("index_of")</code>, <code>code("repeat")</code>, <code>code("is_empty")</code>, <code>code("from_int")</code>, <code>code("to_int")</code></li>
<li><b><code>code("std/hypertext")</code></b> — Rich text: typographic builtins, the meaning of text (<code>code("title")</code>, <code>code("title_size")</code>, <code>code("code")</code>, <code>code("emph")</code>, <code>code("strong")</code>), <code>code("sans")</code>/<code>code("mono")</code> families, the palette (<code>code("foreground")</code>, <code>code("orange")</code>, <code>code("surface")</code>…), <code>code("rich")</code>, <code>code("from_text")</code>, <code>code("from_lines")</code>, <code>code("join")</code>, <code>code("show")</code></li>
<li><b><code>code("std/hypertext/render")</code></b> — <code>code("markdown")</code>, <code>code("html")</code>, and parts for new backends (<code>code("paragraphs")</code>, <code>code("heading")</code>, <code>code("heading_level")</code>, <code>code("blocks")</code>, <code>code("plain_text")</code>, <code>code("escape_markdown")</code>, <code>code("escape_html")</code>)</li>
<li><b><code>code("std/fs")</code></b> — <code>code("read")</code>, <code>code("write")</code>, <code>code("read_or(path, default)")</code></li>
<li><b><code>code("std/ui")</code></b> — Interface elements in text: <code>code("button(label, action)")</code>, <code>code("link(label, target)")</code>, <code>code("window(label, path)")</code>, <code>code("run(cmd)")</code> (run a command, output live in a new window)</li>
<li><b><code>code("std/editor")</code></b> — The editor: <code>code("typing")</code>, <code>code("keys")</code>, <code>code("mouse")</code>, <code>code("code_expansions")</code>, <code>code("prose_expansions")</code>; given to every edited document</li>
</ul>

<h2>Builtins, actions and the editor</h2>

Builtins form the virtual module <code>code("builtin")</code>. The prelude exposes all of them unqualified except <code>code("rich")</code>, <code>code("int_to_text")</code>, <code>code("chars")</code>, <code>code("text_length")</code>, <code>code("text_slice")</code>, <code>code("text_to_int")</code>, <code>code("text_replace")</code>, <code>code("read_file")</code> and <code>code("write_file")</code> (which <code>code("std/hypertext")</code>, <code>code("std/text")</code> and <code>code("std/fs")</code> wrap) and <code>code("temp_dir")</code>. Evaluation is pure: an <code>code("Action")</code> runs only when its key, button or handler fires.

<ul>
<li><b>Content</b> — Builtins: <code>code("paragraph")</code>; <code>code("heading")</code>; <code>code("text")</code>; <code>code("cat")</code>; Types: <code>code("Inline -> Block")</code>; <code>code("(Int, Inline) -> Block")</code>; <code>code("Text -> Inline")</code>; <code>code("List<Inline> -> Inline")</code></li>
<li><b>Typography</b> — Builtins: <code>code("font")</code>; <code>code("size")</code>; <code>code("italic")</code>, <code>code("bold")</code>, <code>code("underline")</code>, <code>code("strike")</code>; <code>code("color")</code>, <code>code("background")</code>; Types: <code>code("(Text, Inline) -> Inline")</code>; <code>code("(Int, Inline) -> Inline")</code> (1–200 pt); <code>code("Inline -> Inline")</code>; <code>code("(Text, Inline) -> Inline")</code> (<code>code("#rrggbb[aa]")</code>)</li>
<li><b>Interface items</b> — Builtins: <code>code("key")</code>, <code>code("button")</code>; <code>code("on_event")</code>; <code>code("expansion")</code>, <code>code("prose_expansion")</code>, <code>code("markup")</code>; Types: <code>code("(Text, Action) -> Item")</code>; <code>code("(s, (s, Event) -> (s, Action)) -> Item")</code>; <code>code("(Text, Text) -> Item")</code></li>
<li><b>Inline widgets</b> — Builtins: <code>code("inline_button")</code>; <code>code("anchor")</code>; Types: <code>code("(Text, Action) -> Inline")</code>; <code>code("Text -> Inline")</code></li>
<li><b>Combining actions</b> — Builtins: <code>code("seq")</code>; <code>code("either")</code>; <code>code("pass")</code>; Types: <code>code("List<Action> -> Action")</code>; <code>code("(Action, Action) -> Action")</code>; <code>code("() -> Action")</code></li>
<li><b>Editing</b> — Builtins: <code>code("insert")</code>; <code>code("delete_backward")</code>, <code>code("delete_forward")</code>; <code>code("copy")</code>, <code>code("cut")</code>, <code>code("paste")</code>; <code>code("undo")</code>, <code>code("redo")</code>; Types: <code>code("Text -> Action")</code>; <code>code("() -> Action")</code></li>
<li><b>Cursors</b> — Builtins: <code>code("move")</code>, <code>code("extend")</code>, <code>code("add_cursor")</code>; <code>code("single_cursor")</code>, <code>code("no_cursor")</code>; Types: <code>code("Motion -> Action")</code>; <code>code("() -> Action")</code></li>
<li><b>Structural editing</b> — Builtins: <code>code("toggle_source")</code>, <code>code("toggle_code")</code>, <code>code("new_code_cell")</code>, <code>code("next_hole")</code>, <code>code("prev_hole")</code>, <code>code("expand")</code>, <code>code("next_suggestion")</code>, <code>code("prev_suggestion")</code>, <code>code("select_parent")</code>, <code>code("unwrap")</code>, <code>code("add_sibling")</code>, <code>code("toggle_check")</code>; Types: <code>code("() -> Action")</code></li>
<li><b>Documents</b> — Builtins: <code>code("new_document")</code>, <code>code("link_here")</code>, <code>code("save")</code>, <code>code("quit")</code>, <code>code("return")</code>; <code>code("rename")</code>, <code>code("goto")</code>, <code>code("make_link")</code>, <code>code("open_document")</code>; <code>code("load")</code>; <code>code("open_window")</code>; Types: <code>code("() -> Action")</code>; <code>code("Text -> Action")</code>; <code>code("Text -> Doc")</code>; <code>code("Doc -> Action")</code></li>
<li><b>Prompts</b> — Builtins: <code>code("prompt")</code>; <code>code("submit")</code>, <code>code("cancel")</code>; Types: <code>code("(Text, Text -> Action) -> Action")</code>; <code>code("() -> Action")</code></li>
<li><b>System</b> — Builtins: <code>code("command")</code>; <code>code("export")</code>; Types: <code>code("(Text, Text) -> Action")</code> (shell command, output to a file); <code>code("(Text, List<Content> -> Text) -> Action")</code></li>
<li><b>Values</b> — Builtins: <code>code("show")</code>; <code>code("show_inline")</code>; <code>code("rich")</code>; Types: <code>code("a -> Text")</code>; <code>code("a -> Inline")</code>; <code>code("Inline -> List<Rich>")</code></li>
<li><b>Text</b> — Builtins: <code>code("int_to_text")</code>; <code>code("chars")</code>; <code>code("text_length")</code>; <code>code("text_slice")</code>; <code>code("text_to_int")</code>; <code>code("text_replace")</code>; Types: <code>code("Int -> Text")</code>; <code>code("Text -> List<Text>")</code>; <code>code("Text -> Int")</code>; <code>code("(Text, Int, Int) -> Text")</code>; <code>code("Text -> Option<Int>")</code>; <code>code("(Text, Text, Text) -> Text")</code></li>
<li><b>Files</b> — Builtins: <code>code("read_file")</code>; <code>code("write_file")</code>; <code>code("temp_dir")</code>; Types: <code>code("Text -> Result<Text, Text>")</code>; <code>code("(Text, Text) -> Action")</code>; <code>code("() -> Text")</code></li>
</ul>

<code>code("open_document(name)")</code> (bound to <code>code("Ctrl+O")</code>, asking <code>code("Open: ")</code>) enters a document looked for in <code>code("~/sw")</code>, then the working directory, then the library directory. Paths are relative to the working directory, with <code>code(".sw")</code> added when they have no extension; a name found nowhere is a new document of <code>code("~/sw")</code>.

<h3>Events and keys</h3>

The window has no built-in behavior: every key and click goes to the document. Events pass through <code>code("on_event")</code> handlers in document order until one returns something other than <code>code("pass()")</code>; key events then reach <code>code("key")</code> bindings. A failing handler is skipped and reported.

<code>code(
  "on_event((), fn(s, ev) match ev with\n  | Click(\"Left\", _, p) => (s, move(To(p)))\n  | ClickOutside(\"Left\", _) => (s, no_cursor())\n  | _ => (s, pass())\nend end);\nkey(\"Tab\", either(expand(), insert(\"  \")));"
)</code>

Key names: a typed character names itself (<code>code("\"a\"")</code>, <code>code("\" \"")</code>); named keys are <code>code("Enter")</code>, <code>code("Backspace")</code>, <code>code("Delete")</code>, <code>code("Tab")</code>, <code>code("Escape")</code>, arrows, <code>code("Home")</code>, <code>code("End")</code>, <code>code("PageUp")</code>, <code>code("PageDown")</code>, <code>code("Insert")</code>, <code>code("F1")</code>…; modifiers prefix in the order <code>code("Ctrl+")</code>, <code>code("Alt+")</code>, <code>code("Shift+")</code>.

<h3>Expansions and markup items</h3>

<code>code("expansion(name, template)")</code> offers a code template with <code>code("?")</code> holes while typing a slot; <code>code("prose_expansion")</code> offers one after <code>code("\\")</code> in text; <code>code("markup(name, kind)")</code> offers formatting after <code>code("\\")</code> (kinds: <code>code("bold")</code>, <code>code("italic")</code>, <code>code("link")</code>, <code>code("code")</code>, <code>code("block")</code>, <code>code("heading")</code>/<code>code("heading1")</code>…<code>code("heading6")</code>, <code>code("bullet")</code>, <code>code("numbered")</code>, <code>code("check")</code>). Every name in scope is also an expansion; a function expands to a call with one hole per argument.

<code>code(
  "expansion(\"if\", \"if ? then ? else ?\");\nprose_expansion(\"let\", \"let ? = ?\");\nmarkup(\"*\", \"bold\");"
)</code>

<h3>Incremental evaluation</h3>

Each cell is resolved, type checked and evaluated, and each phase is cached with the fingerprints of its inputs. A cell is retyped only when a dependency's type changes, and re-evaluated only when a dependency's value changes: replacing <code>code("let base = 10")</code> with <code>code("let base = 5 + 5")</code> re-evaluates nothing else. Files read by <code>code("read_file")</code> and modules on disk are inputs too.

<h2>The editor</h2>

The editor is the <code>code("std/editor")</code> module, written in the language. The window has no keys or mouse behavior of its own; every document being edited gets <code>code("std/editor")</code>'s items as if it imported them first. A document's own keys win over the editor's, its event handlers run before the editor's mouse handler, and the editor's names are not in scope.

<h3>Text and code on screen</h3>

<ul>
<li><b>Text</b> is edited in place like a plain-text editor with a proportional font. Spaces and line breaks are kept and long lines wrap. All text between two code blocks is one piece of text: word motions, selections and multiple cursors go through bold text, titles and lists as through plain text.</li>
<li><b>Markup is hidden</b> and the text shows formatted. A marker (<code>code("*")</code> around bold, <code>code("/")</code> around italic, <code>code("[…](target)")</code> around a link, <code>code("#1")</code> before a title, <code>code("1. ")</code> before a numbered item) shows only while the cursor is on it. A bullet always shows its dot and a checklist item its box; clicking the box toggles it.</li>
<li><b>Code blocks</b> show each cell's code with its result below (computed text in blue, or an output). A closed cell (<code>code("toggle_code()")</code>, <code>code("<pre closed>")</code>) shows only its result, or a gray chip when it has no visible content.</li>
<li><b>Inline code</b> is part of the text, like an image in a word processor: the cursor steps over it and onto it.</li>
<li><b>Gaps:</b> the cursor can stop between two cells and before the first or after the last; typing there starts new text. Empty text disappears when the cursor leaves it.</li>
<li><b>Source view:</b> <code>code("toggle_source()")</code> opens the text of the cell under the cursor (or a whole text with its markup). Each keystroke reparses it; while it does not parse, the last valid version stays.</li>
<li>If the cell holding the key bindings breaks, its last valid bindings stay active, so it can always be fixed.</li>
</ul>

<h3>Structural editing</h3>

Putting the cursor on code opens the cell's structure in place: code is edited as the graph it is, slot by slot. A slot is a node or a binder's name; an empty slot is a hole, shown and saved as <code>code("?")</code>. A cell with holes is an error until they are filled; its result stays visible below and updates live.

<ul>
<li><b>Move through the tree</b> — Default key: arrows; Effect: <code>code("Left")</code>/<code>code("Right")</code> previous and next sibling (past the ends, the parent); <code>code("Up")</code> parent; <code>code("Down")</code> first child. From the cell itself they leave it</li>
<li><b>Type into a slot</b> — Default key: characters; Effect: Starts a token parsed as what the slot holds (expression, pattern, type, name or whole item) and evaluated live. Unparsable text keeps the last valid version and shows the error</li>
<li><b>Commit / next hole</b> — Default key: <code>code("Enter")</code>; Effect: Commits the token and selects its first hole; with nothing to commit, adds an element after the selected one</li>
<li><b>Expand</b> — Default key: <code>code("Tab")</code>; Effect: Accepts the selected expansion; otherwise goes to the next hole, otherwise inserts two spaces</li>
<li><b>Choose expansion</b> — Default key: <code>code("Ctrl+N")</code>, <code>code("Ctrl+P")</code>; Effect: Next and previous suggestion</li>
<li><b>Previous hole</b> — Default key: <code>code("Shift+Tab")</code>; Effect: The hole before the cursor (around the cell)</li>
<li><b>Select parent</b> — Default key: <code>code("Ctrl+Up")</code>; Effect: Selects the enclosing node</li>
<li><b>Add element</b> — Default key: <code>code("Alt+Enter")</code>; Effect: Adds a hole after the selected argument, list element, arm or parameter, or a new cell after the selected one</li>
<li><b>Unwrap</b> — Default key: <code>code("Ctrl+U")</code>; Effect: Replaces the enclosing call with its argument under the cursor; in text, removes the formatting around the cursor</li>
<li><b>Delete</b> — Default key: <code>code("Backspace")</code>; Effect: Empties a slot; on a hole, removes it from its list; on a whole cell, removes the cell</li>
<li><b>New code cell</b> — Default key: <code>code("Ctrl+Enter")</code>; Effect: Starts a cell as a hole (splitting the text when in its middle)</li>
</ul>

<b>Carets around expressions.</b> On an expression, <code>code("Right")</code> first stops right after it and <code>code("Left")</code> right before it. What is typed there is read together with the expression: <code>code("- 3")</code> after <code>code("2 * y")</code> gives <code>code("2 * y - 3")</code>. An expansion starting with a hole takes the expression as its left operand (<code>code("+")</code> after <code>code("f(x)")</code> gives <code>code("f(x) + ?")</code>); one ending with a hole, typed before it, takes it as its right operand (<code>code("*")</code> before <code>code("f(x)")</code> gives <code>code("? * f(x)")</code>).

<b>Suggestions.</b> The last word before the caret (a name or an operator) is matched against the document's expansions, then against every name in scope: definitions, imports, parameters, local definitions and pattern variables. Code can be typed in reading order: in <code>code("x * fact")</code>, expanding <code>code("fact")</code> gives <code>code("x * factorial(?)")</code>. A function expands to a call with one hole per argument.

<b>Expanding over a node.</b> When the template's holes match the selected node's children one for one, they are kept: <code>code("let f = …")</code> with <code>code("rec")</code> gives <code>code("let rec f = …")</code>; <code>code("a * b")</code> with <code>code("+")</code> gives <code>code("a + b")</code>. Otherwise the node goes into the first hole: <code>code("5")</code> with <code>code("+")</code> gives <code>code("5 + ?")</code>.

<code>code("std/editor")</code>'s code expansions are <code>code("let")</code>, <code>code("rec")</code>, <code>code("fn")</code>, <code>code("if")</code>, <code>code("match")</code>, <code>code("call")</code>, <code>code("list")</code>, <code>code("tuple")</code>, <code>code("quote")</code>, <code>code("splice")</code>, <code>code("key")</code>, <code>code("button")</code> and every binary operator.

<h3>Formatting text</h3>

Typing a marker character only types it (<code>code("*")</code> is a star). Formatting starts with its name after a backslash, accepted with <code>code("Tab")</code>; a prefix works too (<code>code("\\bo")</code>).

<ul>
<li><b><code>code("\\bold")</code>, <code>code("\\italic")</code></b> — Where: Anywhere in text, not inside a span of the same kind; Result: An empty span, cursor inside</li>
<li><b><code>code("\\link")</code></b> — Where: Anywhere in text, not inside a link; Result: Asks <code>code("Link to:")</code> and inserts a link whose text is the target</li>
<li><b><code>code("\\code")</code></b> — Where: Anywhere in text; Result: Inline code (a hole)</li>
<li><b><code>code("\\block")</code></b> — Where: Alone at the start of a line; Result: A code block (a hole)</li>
<li><b><code>code("\\title")</code>, <code>code("\\h1")</code>…<code>code("\\h6")</code></b> — Where: Alone at the start of a line; Result: The line becomes a title</li>
<li><b><code>code("\\item")</code>, <code>code("\\numbered")</code>, <code>code("\\check")</code></b> — Where: Alone at the start of a line, indented two spaces per level; Result: A bullet, numbered or checklist item</li>
<li><b><code>code("\\let")</code>, <code>code("\\fn")</code>, <code>code("\\key")</code>, <code>code("\\button")</code></b> — Where: Anywhere in text; Result: Code from that template, split into the text at the cursor</li>
</ul>

Deleting a marker removes its formatting and keeps the text: <code>code("Backspace")</code> right after an opening or closing marker, <code>code("Delete")</code> right before one, <code>code("Backspace")</code> at the start of a formatted line. <code>code("Enter")</code> in a list item starts the next one, and in an empty item ends the list; in a title it continues in plain text.

Formatting is ranges over one text, so a span edge has two cursor places: <code>code("a |*b*")</code> is outside the span, <code>code("a *|b*")</code> inside. Text typed before a closing marker goes in the span; after it, outside.

<h3>Cursors and selections</h3>

The editor kernel keeps selections valid across edits, undo and re-evaluation, and merges overlapping ones. There can be several cursors; typing, deleting and moving apply to all of them and undo as one step. Documents open with no cursor; a motion then starts one.

<h3>Default keys</h3>

<ul>
<li><b>Motion</b> — arrows; <code>code("Home")</code>/<code>code("End")</code> line; <code>code("Ctrl+Home")</code>/<code>code("Ctrl+End")</code> document; <code>code("Ctrl+Left")</code>/<code>code("Ctrl+Right")</code> word</li>
<li><b>Selection</b> — <code>code("Shift")</code> plus any motion; <code>code("Ctrl+A")</code> all; <code>code("Ctrl+L")</code> line</li>
<li><b>Cursors</b> — <code>code("Alt+Up")</code>/<code>code("Alt+Down")</code> add a cursor; <code>code("Escape")</code> cancel a prompt, else keep one cursor</li>
<li><b>Editing</b> — <code>code("Backspace")</code>, <code>code("Delete")</code>; <code>code("Ctrl+Backspace")</code>/<code>code("Ctrl+Delete")</code> word; <code>code("Ctrl+Shift+K")</code> delete line; <code>code("Enter")</code> submit a prompt, else newline</li>
<li><b>Clipboard</b> — <code>code("Ctrl+C")</code>, <code>code("Ctrl+X")</code>, <code>code("Ctrl+V")</code>, <code>code("Shift+Insert")</code></li>
<li><b>History</b> — <code>code("Ctrl+Z")</code> undo; <code>code("Ctrl+Y")</code>, <code>code("Ctrl+Shift+Z")</code> redo</li>
<li><b>Code</b> — <code>code("Ctrl+E")</code> source view; <code>code("Ctrl+Shift+E")</code> close or open code; <code>code("Ctrl+Enter")</code> new cell; structural keys above</li>
<li><b>Documents</b> — <code>code("Ctrl+S")</code> save; <code>code("Ctrl+Q")</code> quit; <code>code("Ctrl+T")</code> new; <code>code("Ctrl+O")</code> open; <code>code("Ctrl+R")</code> rename; <code>code("Alt+Left")</code> return</li>
<li><b>Links</b> — <code>code("Ctrl+Shift+L")</code> copy link to here; <code>code("Ctrl+K")</code> make link</li>
</ul>

The mouse is handled by <code>code("std/editor")</code>'s event handler: a click places the cursor, a double click selects a word and a triple click a line; Shift+click extends the selection, Alt+click adds a cursor, dragging selects, and a click outside the text leaves no cursor.
