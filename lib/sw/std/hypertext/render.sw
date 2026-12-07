Render backends. A document shows in the window when it is evaluated; a backend renders the same content into a text format instead. A backend is a function from the document's content (List&lt;Content&gt;: paragraphs of rich text as Rich trees, outputs and errors) to text, and export(path, backend) is the action that writes what it returns:

  button("Export", export("doc.html", render.html));

From the command line: sw export std/hypertext/render.html doc.sw doc.html. Any function of that type is a backend, in any module.

In the text of a paragraph, a line break is an explicit line break, and a blank line (two or more line breaks) starts a new paragraph. Titles (Heading) and list items (Item) are blocks of their own.
<pre>
let builtin = import "builtin";
let list = import "std/list";
let text = import "std/text";
let hypertext = import "std/hypertext";
</pre>
Text of rich text, without its attributes.
<pre>
let rec plain_text = fn(xs)
  text.concat(
    list.map(
      fn(x)
        match x with
        | Plain(t) => t
        | Styled(_, ys) => plain_text(ys)
        end
      end,
      xs
    )
  )
end;
</pre>
Adds a paragraph piece to the pieces found so far (in reverse order): its first part continues the current paragraph, the others start new ones.
<pre>
let merge_pieces = fn(acc, pieces)
  match (acc, pieces) with
  | (Cons(current, done), Cons(first, rest)) =>
    list.fold_left(
      fn(a, p)
        Cons(p, a)
      end,
      Cons(list.append(current, first), done),
      rest
    )
  | _ => acc
  end
end;
</pre>
Rich text split at blank lines (a style that spans a blank line is kept on both sides).
<pre>
let rec split_paragraphs = fn(xs)
  let pieces = fn(x)
    match x with
    | Plain(t) =>
      list.map(
        fn(s)
          if text.is_empty(s) then
            []
          else
            [Plain(s)]
        end,
        text.split(t, "\n\n")
      )
    | Styled(a, ys) =>
      list.map(
        fn(p)
          if list.is_empty(p) then
            []
          else
            [Styled(a, p)]
        end,
        split_paragraphs(ys)
      )
    end
  end in
  list.reverse(
    list.fold_left(
      fn(acc, x)
        merge_pieces(acc, pieces(x))
      end,
      [[]],
      xs
    )
  )
end;
</pre>
Rich text without the white space at its start.
<pre>
let rec trim_start = fn(xs)
  match xs with
  | [] => []
  | Cons(Plain(t), rest) =>
    let t2 = text.trim_start(t) in
    if text.is_empty(t2) then
      trim_start(rest)
    else
      Cons(Plain(t2), rest)
  | Cons(Styled(a, ys), rest) =>
    let ys2 = trim_start(ys) in
    if list.is_empty(ys2) then
      trim_start(rest)
    else
      Cons(Styled(a, ys2), rest)
  end
end;
</pre>
Rich text without the white space at its end.
<pre>
let rec trim_end = fn(xs)
  match list.reverse(xs) with
  | [] => []
  | Cons(Plain(t), before) =>
    let t2 = text.trim_end(t) in
    if text.is_empty(t2) then
      trim_end(list.reverse(before))
    else
      list.reverse(Cons(Plain(t2), before))
  | Cons(Styled(a, ys), before) =>
    let ys2 = trim_end(ys) in
    if list.is_empty(ys2) then
      trim_end(list.reverse(before))
    else
      list.reverse(Cons(Styled(a, ys2), before))
  end
end;
</pre>
The paragraphs of rich text: split at blank lines, white space trimmed at their edges, empty ones dropped. The line breaks left are explicit line breaks.
<pre>
let paragraphs = fn(xs)
  list.filter(
    fn(p)
      !list.is_empty(p)
    end,
    list.map(
      fn(p)
        trim_end(trim_start(p))
      end,
      split_paragraphs(xs)
    )
  )
end;
</pre>
The parts of a backend: how a title, a list item (its level of indentation and its marker: -, 1., [ ] or [X]), a paragraph, an output and an error look. Renders the content as blocks.
<pre>
let blocks = fn(title, item, para, output, error, content)
  list.concat_map(
    fn(c)
      match c with
      | Paragraph(xs) => list.map(para, paragraphs(xs))
      | Heading(level, xs) => [title(level, trim_end(trim_start(xs)))]
      | Item(indent, marker, xs) =>
        [item(indent, marker, trim_end(trim_start(xs)))]
      | Output(value, ty) => [output(value, ty)]
      | Error(e) => [error(e)]
      end
    end,
    content
  )
end;
</pre>
Spaces around text stay outside of markup put around it (Markdown emphasis cannot start or end with a space).
<pre>
let around = fn(before, after, s)
  let core = text.trim(s) in
  if text.is_empty(core) then
    s
  else
    let lead = text.slice(s, 0, text.first_non_space(s, 0)) in
    let trail = text.slice(
      s,
      text.last_non_space(s, text.length(s)),
      text.length(s)
    ) in
    lead ++ before ++ core ++ after ++ trail
end;
</pre>
Text escaped for Markdown: punctuation that is markup gets a backslash.
<pre>
let escape_markdown = fn(t)
  list.fold_left(
    fn(acc, c)
      text.replace(acc, c, "\\" ++ c)
    end,
    t,
    ["\\", "`", "*", "_", "[", "]", "<", ">", "#", "~", "|"]
  )
end;
</pre>
Text of a code span: as it is, between enough backticks.
<pre>
let code_span = fn(t)
  if text.contains(t, "`") then
    "`` " ++ t ++ " ``"
  else
    "`" ++ t ++ "`"
end;
</pre>
Rich text as Markdown. Bold, italic and strikethrough are Markdown's; underline is HTML; text in the monospace family is code; sizes, colors and other fonts have no Markdown and are left out. A line break is a hard line break.
<pre>
let rec markdown_rich = fn(xs)
  text.concat(
    list.map(
      fn(x)
        match x with
        | Plain(t) => text.replace(escape_markdown(t), "\n", "\\\n")
        | Styled(Font(f), ys) =>
          if f == hypertext.mono then
            code_span(plain_text(ys))
          else
            markdown_rich(ys)
        | Styled(Bold, ys) => around("**", "**", markdown_rich(ys))
        | Styled(Italic, ys) => around("*", "*", markdown_rich(ys))
        | Styled(Strike, ys) => around("~~", "~~", markdown_rich(ys))
        | Styled(Underline, ys) => around("<u>", "</u>", markdown_rich(ys))
        | Styled(_, ys) => markdown_rich(ys)
        end
      end,
      xs
    )
  )
end;
</pre>
The Markdown backend.
<pre>
let markdown = fn(content)
  let title = fn(level, body)
    text.repeat("#", level) ++ " "
      ++ text.replace(markdown_rich(body), "\\\n", " ")
  end in
  let item = fn(indent, marker, body)
    let bullet = if marker == "-" then
      "-"
    else
      if text.contains(marker, "[") then
        "- " ++ marker
      else
        marker in
    text.repeat("  ", indent) ++ bullet ++ " "
      ++ text.replace(markdown_rich(body), "\\\n", " ")
  end in
  let output = fn(value, ty)
    "```\n" ++ value ++ " : " ++ ty ++ "\n```"
  end in
  let error = fn(e)
    "> **error:** " ++ escape_markdown(e)
  end in
  text.join("\n\n", blocks(title, item, markdown_rich, output, error, content))
    ++ "\n"
end;
</pre>
Text escaped for HTML (also inside attribute values).
<pre>
let escape_html = fn(t)
  text.replace(
    text.replace(
      text.replace(text.replace(t, "&", "&amp;"), "<", "&lt;"),
      ">",
      "&gt;"
    ),
    "\"",
    "&quot;"
  )
end;
let span = fn(css, s)
  "<span style=\"" ++ escape_html(css) ++ "\">" ++ s ++ "</span>"
end;
</pre>
Rich text as HTML, every attribute kept. A line break is a &lt;br&gt;.
<pre>
let rec html_rich = fn(xs)
  text.concat(
    list.map(
      fn(x)
        match x with
        | Plain(t) => text.replace(escape_html(t), "\n", "<br>\n")
        | Styled(a, ys) =>
          let s = html_rich(ys) in
          match a with
          | Font(f) =>
            if f == hypertext.mono then
              "<code>" ++ s ++ "</code>"
            else
              span("font-family: '" ++ f ++ "'", s)
          | Size(n) => span("font-size: " ++ text.from_int(n) ++ "pt", s)
          | Italic => "<em>" ++ s ++ "</em>"
          | Bold => "<strong>" ++ s ++ "</strong>"
          | Underline => "<u>" ++ s ++ "</u>"
          | Strike => "<s>" ++ s ++ "</s>"
          | Color(c) => span("color: " ++ c, s)
          | Background(c) => span("background-color: " ++ c, s)
          end
        end
      end,
      xs
    )
  )
end;
</pre>
The text of the first title of the content.
<pre>
let first_title = fn(content)
  let titles = list.concat_map(
    fn(c)
      match c with
      | Heading(_, xs) => [plain_text(xs)]
      | _ => []
      end
    end,
    content
  ) in
  match titles with
  | Cons(t, _) => Some(t)
  | [] => None
  end
end;
</pre>
The HTML backend: a whole page.
<pre>
let html = fn(content)
  let title = fn(level, body)
    let h = "h" ++ text.from_int(level) in
    "<" ++ h ++ ">" ++ html_rich(body) ++ "</" ++ h ++ ">"
  end in
  let item = fn(indent, marker, body)
    let glyph = if marker == "-" then
      "&bull;"
    else
      if marker == "[ ]" then
        "&#9744;"
      else
        if marker == "[X]" then
          "&#9745;"
        else
          marker in
    "<p style=\"margin-left: " ++ text.from_int(2 * indent) ++ "em\">" ++ glyph
      ++ " "
      ++ html_rich(body)
      ++ "</p>"
  end in
  let para = fn(p)
    "<p>" ++ html_rich(p) ++ "</p>"
  end in
  let output = fn(value, ty)
    "<pre><code>" ++ escape_html(value ++ " : " ++ ty) ++ "</code></pre>"
  end in
  let error = fn(e)
    "<p class=\"error\"><strong>error:</strong> " ++ escape_html(e) ++ "</p>"
  end in
  let name = match first_title(content) with
  | Some(t) => t
  | None => "Document"
  end in
  text.concat(
    [
      "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n",
      "<title>",
      escape_html(name),
      "</title>\n",
      "<style>\nbody { max-width: 40em; margin: 2em auto; padding: 0 1em; font-family: '",
      hypertext.sans,
      "', sans-serif; line-height: 1.4; }\n",
      "code, pre { font-family: '",
      hypertext.mono,
      "', monospace; }\n",
      ".error { color: ",
      hypertext.red,
      "; }\n</style>\n",
      "</head>\n<body>\n",
      text.join("\n", blocks(title, item, para, output, error, content)),
      "\n</body>\n</html>\n"
    ]
  )
end;
</pre>
