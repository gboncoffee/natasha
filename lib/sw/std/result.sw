```
#no_prelude
```
Results of operations that can fail: Ok(value) or Err(error).
```
let map = fn(f, r)
  match r with
  | Ok(x) => Ok(f(x))
  | Err(e) => Err(e)
  end
end;
let map_err = fn(f, r)
  match r with
  | Ok(x) => Ok(x)
  | Err(e) => Err(f(e))
  end
end;
let and_then = fn(r, f)
  match r with
  | Ok(x) => f(x)
  | Err(e) => Err(e)
  end
end;
let with_default = fn(r, default)
  match r with
  | Ok(x) => x
  | Err(_) => default
  end
end;
let to_option = fn(r)
  match r with
  | Ok(x) => Some(x)
  | Err(_) => None
  end
end;
let is_ok = fn(r)
  match r with
  | Ok(_) => true
  | Err(_) => false
  end
end;
```
