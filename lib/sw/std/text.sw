Text, made of characters (Unicode scalar values): lengths and indices count characters.
<pre>
let builtin = import "builtin";
let list = import "std/list";
let length = builtin.text_length;
</pre>
The characters from index start to end, end excluded (indices are clamped to the text).
<pre>
let slice = builtin.text_slice;
let chars = builtin.chars;
let from_int = builtin.int_to_text;
let to_int = builtin.text_to_int;
</pre>
Every occurrence of a part replaced by another (from must not be empty).
<pre>
let replace = builtin.text_replace;
let char_at = fn(t, i)
  if i < 0 || i >= length(t) then
    None
  else
    Some(slice(t, i, i + 1))
end;
let concat = fn(ts)
  list.fold_left(
    fn(acc, t)
      acc ++ t
    end,
    "",
    ts
  )
end;
let from_chars = concat;
let join = fn(sep, ts)
  match ts with
  | [] => ""
  | Cons(first, rest) =>
    list.fold_left(
      fn(acc, t)
        acc ++ sep ++ t
      end,
      first,
      rest
    )
  end
end;
let rec repeat = fn(t, n)
  if n <= 0 then
    ""
  else
    t ++ repeat(t, n - 1)
end;
let is_empty = fn(t)
  length(t) == 0
end;
let starts_with = fn(t, prefix)
  slice(t, 0, length(prefix)) == prefix
end;
let ends_with = fn(t, suffix)
  slice(t, length(t) - length(suffix), length(t)) == suffix
end;
</pre>
Index of the first occurrence of part at or after from.
<pre>
let rec index_from = fn(t, part, from)
  if from + length(part) > length(t) then
    None
  else
    if slice(t, from, from + length(part)) == part then
      Some(from)
    else
      index_from(t, part, from + 1)
end;
let index_of = fn(t, part)
  index_from(t, part, 0)
end;
let contains = fn(t, part)
  match index_of(t, part) with
  | Some(_) => true
  | None => false
  end
end;
</pre>
Pieces of t between occurrences of sep (sep must not be empty).
<pre>
let rec split_from = fn(t, sep, from)
  match index_from(t, sep, from) with
  | Some(i) => Cons(slice(t, from, i), split_from(t, sep, i + length(sep)))
  | None => [slice(t, from, length(t))]
  end
end;
let split = fn(t, sep)
  if is_empty(sep) then
    chars(t)
  else
    split_from(t, sep, 0)
end;
let lines = fn(t)
  split(t, "\n")
end;
let is_space = fn(c)
  c == " " || c == "\n" || c == "\t" || c == "\r"
end;
let rec first_non_space = fn(t, i)
  if i < length(t) && is_space(slice(t, i, i + 1)) then
    first_non_space(t, i + 1)
  else
    i
end;
let rec last_non_space = fn(t, i)
  if i > 0 && is_space(slice(t, i - 1, i)) then
    last_non_space(t, i - 1)
  else
    i
end;
let trim_start = fn(t)
  slice(t, first_non_space(t, 0), length(t))
end;
let trim_end = fn(t)
  slice(t, 0, last_non_space(t, length(t)))
end;
let trim = fn(t)
  let start = first_non_space(t, 0) in
  slice(t, start, last_non_space(t, length(t)))
end;
</pre>
