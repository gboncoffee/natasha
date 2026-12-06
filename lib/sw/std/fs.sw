```
#no_prelude
```
Files, read and written whole, as UTF-8 text. Relative paths are relative to the document.

Reading happens while the document is evaluated: a cell that reads a file is evaluated again when the file changes. Writing is an action, done when a key or button runs it.
```
let builtin = import "builtin";
let result = import "std/result";
let read = builtin.read_file;
let write = builtin.write_file;
```
The file's text, or default if it cannot be read.
```
let read_or = fn(path, default)
  result.with_default(read(path), default)
end;
```
