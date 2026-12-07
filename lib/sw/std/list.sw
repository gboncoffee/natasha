Lists: the functions every other module builds on.
<pre>
let rec map = fn(f, xs)
  match xs with
  | [] => []
  | Cons(x, rest) => Cons(f(x), map(f, rest))
  end
end;
let rec filter = fn(keep, xs)
  match xs with
  | [] => []
  | Cons(x, rest) =>
    if keep(x) then
      Cons(x, filter(keep, rest))
    else
      filter(keep, rest)
  end
end;
</pre>
fold_left(f, acc, [a, b]) is f(f(acc, a), b).
<pre>
let rec fold_left = fn(f, acc, xs)
  match xs with
  | [] => acc
  | Cons(x, rest) => fold_left(f, f(acc, x), rest)
  end
end;
</pre>
fold_right(f, [a, b], acc) is f(a, f(b, acc)).
<pre>
let rec fold_right = fn(f, xs, acc)
  match xs with
  | [] => acc
  | Cons(x, rest) => f(x, fold_right(f, rest, acc))
  end
end;
let length = fn(xs)
  fold_left(
    fn(n, _)
      n + 1
    end,
    0,
    xs
  )
end;
let reverse = fn(xs)
  fold_left(
    fn(acc, x)
      Cons(x, acc)
    end,
    [],
    xs
  )
end;
let append = fn(xs, ys)
  fold_right(
    fn(x, acc)
      Cons(x, acc)
    end,
    xs,
    ys
  )
end;
let concat = fn(xss)
  fold_right(append, xss, [])
end;
let concat_map = fn(f, xs)
  concat(map(f, xs))
end;
let rec any = fn(p, xs)
  match xs with
  | [] => false
  | Cons(x, rest) => p(x) || any(p, rest)
  end
end;
let all = fn(p, xs)
  !any(
    fn(x)
      !p(x)
    end,
    xs
  )
end;
let rec find = fn(p, xs)
  match xs with
  | [] => None
  | Cons(x, rest) =>
    if p(x) then
      Some(x)
    else
      find(p, rest)
  end
end;
</pre>
The element at an index (from 0).
<pre>
let rec nth = fn(xs, i)
  match xs with
  | [] => None
  | Cons(x, rest) =>
    if i == 0 then
      Some(x)
    else
      nth(rest, i - 1)
  end
end;
</pre>
The integers from start to end, end excluded.
<pre>
let rec range = fn(start, end_)
  if start < end_ then
    Cons(start, range(start + 1, end_))
  else
    []
end;
let is_empty = fn(xs)
  match xs with
  | [] => true
  | _ => false
  end
end;
</pre>
