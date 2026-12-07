Interface elements inside the text: buttons where they are written, links to other documents, and commands whose output shows in a window of its own.
<pre>
let builtin = import "builtin";
let text = import "std/text";
let list = import "std/list";
</pre>
A button in the text, where it is written: clicking it runs the action (ui.button("Save", save()) between two pieces of prose shows inside the paragraph).
<pre>
let button = builtin.inline_button;
</pre>
A button going to a link target (a document, an anchor in it, a cell…, see goto; return() comes back), and one opening a document in a new window.
<pre>
let link = fn(label, target)
  button(label, builtin.goto(target))
end;
let window = fn(label, path)
  button(label, builtin.open_window(builtin.load(path)))
end;
</pre>
Text as a Text literal of the language (quoted and escaped).
<pre>
let literal = fn(t)
  "\""
    ++ text.replace(
      text.replace(
        text.replace(text.replace(t, "\\", "\\\\"), "\"", "\\\""),
        "\n",
        "\\n"
      ),
      "\t",
      "\\t"
    )
    ++ "\""
end;
</pre>
A file name made of a command: its letters, digits, dashes and dots.
<pre>
let slug = fn(cmd)
  let kept = list.filter(
    fn(c)
      text.contains(
        "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_.",
        c
      )
    end,
    builtin.chars(text.replace(cmd, " ", "_"))
  ) in
  text.slice(text.concat(kept), 0, 60)
end;
</pre>
The document showing the output of a command, read from the file log as the command writes it.
<pre>
let output_document = fn(cmd, log)
  text.join(
    "\n",
    [
      "<pre>",
      "let fs = import \"std/fs\";",
      "let ui = import \"std/ui\";",
      "title(1, code(" ++ literal("$ " ++ cmd) ++ "));",
      "</pre>",
      "<code>ui.button(\"Run again\", command(" ++ literal(cmd) ++ ", "
        ++ literal(log)
        ++ "))</code> <code>ui.button(\"Close\", quit())</code>",
      "",
      "<pre>",
      "code(fs.read_or(" ++ literal(log) ++ ", \"\"));",
      "</pre>",
      ""
    ]
  )
end;
</pre>
The action of running a shell command and showing its output, live, in a new window: a document in a temporary directory (builtin.temp_dir()), that can run the command again.
<pre>
let run = fn(cmd)
  let base = builtin.temp_dir() ++ "/run/" ++ slug(cmd) in
  let log = base ++ ".log" in
  let doc = base ++ ".sw" in
  builtin.seq(
    [
      builtin.write_file(doc, output_document(cmd, log)),
      builtin.command(cmd, log),
      builtin.open_window(builtin.load(doc))
    ]
  )
end;
</pre>
