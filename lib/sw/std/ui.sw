```
#no_prelude
```
Interface elements inside the text: buttons where they are written, links to other documents, and commands whose output shows in a window of its own.
```
let builtin = import "builtin";
let text = import "std/text";
let list = import "std/list";
```
A button in the text, where it is written: clicking it runs the action (ui.button("Save", save()) between two pieces of prose shows inside the paragraph).
```
let button = builtin.inline_button;
```
A button visiting a document (return() comes back), and one opening it in a new window.
```
let link = fn(label, path)
  let d = builtin.load(path) in button(label, d())
end;
let window = fn(label, path)
  button(label, builtin.open_window(builtin.load(path)))
end;
```
Text as a Text literal of the language (quoted and escaped).
```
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
```
A file name made of a command: its letters, digits, dashes and dots.
```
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
```
The document showing the output of a command, read from the file log as the command writes it.
```
let output_document = fn(cmd, log)
  text.join(
    "\n",
    [
      "```",
      "let fs = import \"std/fs\";",
      "let ui = import \"std/ui\";",
      "title(1, code(" ++ literal("$ " ++ cmd) ++ "));",
      "```",
      "`ui.button(\"Run again\", command(" ++ literal(cmd) ++ ", "
        ++ literal(log)
        ++ "))` `ui.button(\"Close\", quit())`",
      "",
      "```",
      "code(fs.read_or(" ++ literal(log) ++ ", \"\"));",
      "```",
      ""
    ]
  )
end;
```
The action of running a shell command and showing its output, live, in a new window: an anonymous document (in memory, never saved unless written somewhere), that can run the command again.
```
let run = fn(cmd)
  let base = "mem:run/" ++ slug(cmd) in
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
```
