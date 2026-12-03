#no_prelude
/*Rich text (Inline): what text means, made from a few typographic primitives. The builtins only know fonts (any installed family, by name), sizes in points, italic, bold, underline, strikethrough and the colors of the text and behind it (as #rrggbb or #rrggbbaa); titles, code and everything else that gives text a meaning are defined here in terms of them.*/
let builtin = import "builtin";
let list = import "std/list";

/*The primitives. Inner attributes win over outer ones.*/
let font = builtin.font;
let size = builtin.size;
let italic = builtin.italic;
let bold = builtin.bold;
let underline = builtin.underline;
let strike = builtin.strike;
let color = builtin.color;
let background = builtin.background;
/*Text as rich text, kept as it is (spaces and newlines included).*/
let text = builtin.text;
let from_text = builtin.text;
let cat = builtin.cat;
/*Rich text as a block of its own.*/
let paragraph = builtin.paragraph;
/*Rich text as data (List<Rich>), to look into it: what render backends do.*/
let rich = builtin.rich;
/*Any value as rich text (text and rich text are kept as they are).*/
let show = builtin.show_inline;

/*Font families.*/
let sans = "Liberation Sans";
let mono = "Liberation Mono";

/*The Tomorrow Night Bright palette.*/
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

/*Size in points of a title of a level (1 is the largest).*/
let title_size = fn(level)
  if level <= 1 then 24
  else if level == 2 then 19
  else if level == 3 then 15
  else 13
end;
/*A title, as a block of its own: level 1 is the document's title, 2 a section, 3 a subsection…*/
let title = fn(level, body) paragraph(size(title_size(level), bold(body))) end;
/*Text that is code: monospace, colored, on a lifted background.*/
let code = fn(t) font(mono, color(orange, background(surface, text(t)))) end;
/*Text that is emphasized, or that is important.*/
let emph = italic;
let strong = bold;

/*Rich text pieces separated by sep.*/
let join = fn(sep, xs)
  match xs with
  | [] => cat([])
  | Cons(first, rest) => cat(Cons(first, list.concat_map(fn(x) [sep, x] end, rest)))
  end
end;
/*Lines of text as one rich text, each on its own line.*/
let from_lines = fn(ls)
  match ls with
  | [] => from_text("")
  | Cons(first, rest) => from_text(list.fold_left(fn(acc, l) acc ++ "\n" ++ l end, first, rest))
  end
end;
