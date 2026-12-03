#no_prelude
/*Rich text (Inline) made from text and other values.*/
import builtin;
import std.list;
import std.text;
/*Text as rich text, kept as it is (spaces and newlines included).*/
let from_text = builtin.text;
let italic = builtin.italic;
let bold = builtin.bold;
let code = builtin.code;
let cat = builtin.cat;
/*Any value as rich text (text and rich text are kept as they are).*/
let show = builtin.show_inline;
/*Rich text pieces separated by sep.*/
let join = fn(sep, xs)
  match xs with
  | [] => cat([])
  | Cons(first, rest) => cat(Cons(first, list.concat_map(fn(x) [sep, x] end, rest)))
  end
end;
/*Lines of text as one rich text, each on its own line.*/
let from_lines = fn(ls) from_text(text.join("\n", ls)) end;
