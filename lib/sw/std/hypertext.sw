Rich text (Inline): what text means, made from a few typographic primitives. The builtins only know fonts (any installed family, by name), sizes in points, italic, bold, underline, strikethrough and the colors of the text and behind it (as #rrggbb or #rrggbbaa); code and everything else that gives text a meaning are defined here in terms of them (titles, lists, bold and italic text are markup in the text of a document).
<pre>
let builtin = import "builtin";
let list = import "std/list";
</pre>
The primitives. Inner attributes win over outer ones.
<pre>
let font = builtin.font;
let size = builtin.size;
let italic = builtin.italic;
let bold = builtin.bold;
let underline = builtin.underline;
let strike = builtin.strike;
let color = builtin.color;
let background = builtin.background;
</pre>
Text as rich text, kept as it is (spaces and newlines included).
<pre>
let text = builtin.text;
let from_text = builtin.text;
let cat = builtin.cat;
</pre>
Rich text as a block of its own.
<pre>
let paragraph = builtin.paragraph;
</pre>
Rich text as data (List&lt;Rich&gt;), to look into it: what render backends do.
<pre>
let rich = builtin.rich;
</pre>
Any value as rich text (text and rich text are kept as they are).
<pre>
let show = builtin.show_inline;
</pre>
Font families.
<pre>
let sans = "Liberation Sans";
let mono = "Liberation Mono";
</pre>
The Tomorrow Night Bright palette.
<pre>
let foreground = "#eaeaea";
let comment = "#969896";
let red = "#d54e53";
let orange = "#e78c45";
let yellow = "#e7c547";
let green = "#b9ca4a";
let aqua = "#70c0b1";
let blue = "#7aa6da";
let purple = "#c397d8";
let surface = "#141414";
</pre>
A title, as a block of its own: level 1 is the document's title, 2 a section, 3 a subsection… (what a line starting with # is).
<pre>
let title = builtin.heading;
</pre>
Text that is code: monospace, colored, on a lifted background.
<pre>
let code = fn(t)
  font(mono, color(orange, background(surface, text(t))))
end;
</pre>
Text that is emphasized, or that is important.
<pre>
let emph = italic;
let strong = bold;
</pre>
Rich text pieces separated by sep.
<pre>
let join = fn(sep, xs)
  match xs with
  | [] => cat([])
  | Cons(first, rest) =>
    cat(
      Cons(
        first,
        list.concat_map(
          fn(x)
            [sep, x]
          end,
          rest
        )
      )
    )
  end
end;
</pre>
Lines of text as one rich text, each on its own line.
<pre>
let from_lines = fn(ls)
  match ls with
  | [] => from_text("")
  | Cons(first, rest) =>
    from_text(
      list.fold_left(
        fn(acc, l)
          acc ++ "\n" ++ l
        end,
        first,
        rest
      )
    )
  end
end;
</pre>
