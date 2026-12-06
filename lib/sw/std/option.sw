```
#no_prelude
```
Optional values: None or Some(x).
```
let map = fn(f, o)
  match o with
  | Some(x) => Some(f(x))
  | None => None
  end
end;
let and_then = fn(o, f)
  match o with
  | Some(x) => f(x)
  | None => None
  end
end;
let with_default = fn(o, default)
  match o with
  | Some(x) => x
  | None => default
  end
end;
let is_some = fn(o)
  match o with
  | Some(_) => true
  | None => false
  end
end;
let is_none = fn(o)
  !is_some(o)
end;
```
