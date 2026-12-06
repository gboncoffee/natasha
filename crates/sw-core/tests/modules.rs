mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use common::*;
use sw_core::Engine;

/// A fresh directory with the given files.
fn dir(files: &[(&str, &str)]) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!("sw-modules-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    for (name, src) in files {
        write(&d.join(name), src);
    }
    d
}

fn write(path: &Path, src: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let src = if path.extension().is_some_and(|e| e == "sw") { fenced(src) } else { src.to_string() };
    std::fs::write(path, src).unwrap();
}

fn engine_in(d: &Path, src: &str) -> Engine {
    Engine::load_code_in(src, Some(d.to_path_buf())).unwrap()
}

fn ok_in(d: &Path, src: &str) -> Engine {
    let e = engine_in(d, src);
    assert!(e.diagnostics().is_empty(), "unexpected diagnostics: {:#?}", e.diagnostics());
    e
}

/// Waits until a file's modification time can differ from its last write.
fn last_in(d: &Path, src: &str) -> String {
    let e = ok_in(d, src);
    val(&e, e.items().len() - 1)
}

fn tick() {
    std::thread::sleep(std::time::Duration::from_millis(20));
}

#[test]
fn an_import_is_bound_to_a_name() {
    assert_eq!(last("let list = import \"std/list\"; list.length([1, 2, 3]);"), "3");
    assert_eq!(last("let l = import \"std/list\"; l.reverse([1, 2]);"), "[2, 1]");
    // The extension is optional, and the same module can have two names.
    assert_eq!(last("let a = import \"std/list.sw\"; let b = import \"std/list\"; a.length(b.range(0, 2));"), "2");
    // Bringing a name in unqualified is a definition like any other.
    assert_eq!(last("let text = import \"std/text\"; let join = text.join; join(\"-\", text.split(\"a b c\", \" \"));"), "\"a-b-c\"");
}

#[test]
fn prelude_is_implicit_and_shadowable() {
    assert_eq!(last("map(fn(x) x * 2 end, [1, 2]);"), "[2, 4]");
    // A definition of the document shadows the prelude.
    assert_eq!(last("let map = 3; map + 1;"), "4");
    // A non-recursive definition referring to its name sees the prelude's.
    assert_eq!(last("let map = fn(f, xs) map(f, reverse(xs)) end; map(fn(x) x end, [1, 2]);"), "[2, 1]");
}

#[test]
fn no_prelude_hides_builtins() {
    let d = errors("#no_prelude\ntitle(1, /*x*/);");
    assert!(d.iter().any(|m| m.contains("unbound name `title`")), "{d:?}");
    // Types and constructors are always there.
    assert_eq!(last("#no_prelude\nlet builtin = import \"builtin\"; builtin.int_to_text(3);"), "\"3\"");
    assert_eq!(last("#no_prelude\nlet x: Option<Int> = Some(1); x;"), "Some(1)");
}

#[test]
fn directive_errors() {
    let d = errors("let a = 1;\n#no_prelude");
    assert!(d.iter().any(|m| m.contains("must come before any code")), "{d:?}");
    let d = errors("#nope\n1;");
    assert!(d.iter().any(|m| m.contains("unknown directive `#nope`")), "{d:?}");
    // Prose may come before the directive.
    assert_eq!(last("/*intro*/\n#no_prelude\n1 + 1;"), "2");
}

#[test]
fn import_errors() {
    let d = errors("let x = import \"std/nothing\";");
    assert!(d.iter().any(|m| m.contains("cannot read module") && m.contains("nothing.sw")), "{d:?}");
    let d = errors("let list = import \"std/list\"; list.nope;");
    assert!(d.iter().any(|m| m.contains("list.nope")), "{d:?}");
    let d = errors("let m = import \"std/list\"; let m = import \"std/text\";");
    assert!(d.iter().any(|m| m.contains("already names a module")), "{d:?}");
    let dir = dir(&[]);
    let e = engine_in(&dir, "let m = import \"./missing\";");
    assert!(e.diagnostics().iter().any(|m| m.contains("cannot read module")), "{:?}", e.diagnostics());
}

#[test]
fn paths_are_absolute_relative_or_in_the_library() {
    let d = dir(&[("a.sw", "let x = 1;"), ("sub/b.sw", "let a = import \"../a\"; let y = a.x + 1;")]);
    let abs = d.join("a.sw");
    let e = ok_in(&d, &format!("let a = import \"{}\"; let b = import \"./sub/b\"; a.x + b.y;", abs.display()));
    assert_eq!(val(&e, 2), "3");
    // Without a prefix, a path is in the library, never next to the document.
    let e = engine_in(&d, "let a = import \"a\";");
    assert!(e.diagnostics().iter().any(|m| m.contains("cannot read module")), "{:?}", e.diagnostics());
    // The same file through two paths is one module.
    let e = ok_in(&d, &format!("let a = import \"{}\"; let b = import \"./sub/../a\"; a.x + b.x;", abs.display()));
    assert_eq!(e.modules().iter().filter(|m| m.to_string().ends_with("a.sw")).count(), 1);
}

#[test]
fn local_modules_and_types() {
    let d = dir(&[
        ("shapes.sw", "type Shape = Circle(Int) | Square(Int);\nlet area = fn(s) match s with | Circle(r) => 3 * r * r | Square(a) => a * a end end;"),
        // Imports are relative to the importing file.
        ("sub/deep.sw", "let sizes = import \"./sizes\";\nlet big = sizes.big;"),
        ("sub/sizes.sw", "let big = 10;"),
    ]);
    let e = ok_in(
        &d,
        "let shapes = import \"./shapes\"; let deep = import \"./sub/deep\"; let s: shapes.Shape = shapes.Circle(1); shapes.area(s) + shapes.area(shapes.Square(deep.big));",
    );
    assert_eq!(val(&e, 3), "103");
    // Patterns with qualified constructors.
    let e = ok_in(&d, "let shapes = import \"./shapes\"; match shapes.Circle(2) with | shapes.Circle(r) => r | _ => 0 end;");
    assert_eq!(val(&e, 1), "2");
}

#[test]
fn import_cycles_are_errors() {
    let d = dir(&[("a.sw", "let b = import \"./b\"; let x = 1;"), ("b.sw", "let a = import \"./a\"; let y = 2;")]);
    let e = engine_in(&d, "let a = import \"./a\"; a.x;");
    assert!(e.diagnostics().iter().any(|m| m.contains("cycle")), "{:?}", e.diagnostics());
}

#[test]
fn imported_items_apply_once() {
    let d = dir(&[
        ("keys.sw", "import \"./common\";\nkey(\"F1\", insert(\"a\"));\nlet unused = 1;\n/*not shown*/"),
        ("common.sw", "key(\"F2\", insert(\"b\"));\ntitle(1, /*not shown either*/);"),
    ]);
    let e = ok_in(&d, "#no_editor\nimport \"./keys\"; let common = import \"./common\"; /*text*/");
    let doc = e.document();
    assert!(doc.key("F1").is_some() && doc.key("F2").is_some());
    assert_eq!(doc.keys.len(), 2, "each module once");
    assert_eq!(doc.to_markdown().trim(), "text");
}

#[test]
fn the_editor_module_binds_keys_and_mouse() {
    let e = ok("let editor = import \"std/editor\";");
    let doc = e.document();
    assert!(doc.key("a").is_some() && doc.key("Ctrl+Z").is_some() && doc.key("ç").is_some());
    assert_eq!(doc.handlers.len(), 1);
}

#[test]
fn broken_module_shows_an_error_and_keeps_working_items() {
    let d = dir(&[("m.sw", "key(\"F1\", insert(\"a\"));\nlet bad = 1 + true;")]);
    let e = engine_in(&d, "import \"./m\";");
    assert!(e.document().key("F1").is_some());
    assert!(e.document().to_markdown().contains("m.sw: cell 1"), "{}", e.document().to_markdown());
}

#[test]
fn modules_are_not_recomputed_by_document_edits() {
    let mut e = ok("let text = import \"std/text\"; text.length(\"abc\");");
    e.set_item(1, "text.length(\"abcd\");").unwrap();
    e.update();
    let module_cells = |cells: &[sw_graph::NodeId]| cells.iter().filter(|c| e.cell_index(**c).is_none()).count();
    assert_eq!(module_cells(&e.stats.resolved), 0);
    assert_eq!(module_cells(&e.stats.evaluated), 0);
    assert_eq!(val(&e, 1), "4");
}

#[test]
fn changed_module_files_are_reloaded() {
    let d = dir(&[("m.sw", "let x = 1;")]);
    let mut e = ok_in(&d, "let m = import \"./m\"; m.x + 1; 5;");
    assert_eq!(val(&e, 1), "2");
    tick();
    write(&d.join("m.sw"), "let x = 41;");
    assert!(e.files_changed());
    e.update();
    assert_eq!(val(&e, 1), "42");
    assert!(e.stats.evaluated.iter().all(|c| e.cell_index(*c) != Some(2)));
}

// ------------------------------------------------------------------ text

#[test]
fn text_counts_characters() {
    assert_eq!(last("let text = import \"std/text\"; text.length(\"aç😀\");"), "3");
    assert_eq!(last("let text = import \"std/text\"; text.slice(\"aç😀b\", 1, 3);"), "\"ç😀\"");
    assert_eq!(last("let text = import \"std/text\"; text.slice(\"abc\", -5, 99);"), "\"abc\"");
    assert_eq!(last("let text = import \"std/text\"; text.char_at(\"ação\", 1);"), "Some(\"ç\")");
    assert_eq!(last("let text = import \"std/text\"; text.to_int(\" 42 \");"), "Some(42)");
    assert_eq!(last("let text = import \"std/text\"; text.to_int(\"x\");"), "None");
}

#[test]
fn stdlib_functions() {
    let cases = [
        ("let list = import \"std/list\"; list.fold_left(fn(a, x) a - x end, 10, [1, 2]);", "7"),
        ("let list = import \"std/list\"; list.fold_right(fn(x, a) x - a end, [1, 2], 0);", "-1"),
        ("let list = import \"std/list\"; list.append([1], [2, 3]);", "[1, 2, 3]"),
        ("let list = import \"std/list\"; list.concat([[1], [], [2]]);", "[1, 2]"),
        ("let list = import \"std/list\"; list.filter(fn(x) x > 1 end, [1, 2, 3]);", "[2, 3]"),
        ("let list = import \"std/list\"; (list.any(fn(x) x == 2 end, [1, 2]), list.all(fn(x) x == 2 end, [1, 2]));", "(true, false)"),
        ("let list = import \"std/list\"; (list.find(fn(x) x > 1 end, [1, 2, 3]), list.nth([1, 2], 5));", "(Some(2), None)"),
        ("let list = import \"std/list\"; list.range(0, 3);", "[0, 1, 2]"),
        ("let option = import \"std/option\"; (option.map(fn(x) x + 1 end, Some(1)), option.with_default(None, 0));", "(Some(2), 0)"),
        ("let option = import \"std/option\"; option.and_then(Some(1), fn(x) if x > 0 then Some(x) else None end);", "Some(1)"),
        ("let result = import \"std/result\"; (result.map(fn(x) x + 1 end, Ok(1)), result.map_err(fn(e) e ++ \"!\" end, Err(\"no\")));", "(Ok(2), Err(\"no!\"))"),
        ("let result = import \"std/result\"; (result.with_default(Err(\"e\"), 0), result.to_option(Ok(3)));", "(0, Some(3))"),
        ("let text = import \"std/text\"; text.split(\"a,,b\", \",\");", "[\"a\", \"\", \"b\"]"),
        ("let text = import \"std/text\"; text.lines(\"a\\nb\");", "[\"a\", \"b\"]"),
        ("let text = import \"std/text\"; text.trim(\"  a b \\n\");", "\"a b\""),
        ("let text = import \"std/text\"; (text.trim(\"r\"), text.trim_start(\" \\r\\na \"), text.trim_end(\" a\\r \"));", "(\"r\", \"a \", \" a\")"),
        ("let text = import \"std/text\"; text.replace(\"a-b-c\", \"-\", \"+\");", "\"a+b+c\""),
        ("let text = import \"std/text\"; (text.starts_with(\"abc\", \"ab\"), text.ends_with(\"abc\", \"bc\"), text.contains(\"abc\", \"x\"));", "(true, true, false)"),
        ("let text = import \"std/text\"; (text.index_of(\"abcb\", \"b\"), text.repeat(\"ab\", 2), text.from_chars([\"o\", \"i\"]));", "(Some(1), \"abab\", \"oi\")"),
        ("let hypertext = import \"std/hypertext\"; hypertext.join(hypertext.from_text(\", \"), [/*a*/, hypertext.bold(/*b*/)]);", "/*a, **b***/"),
        ("let hypertext = import \"std/hypertext\"; hypertext.from_lines([\"a\", \"b\"]);", "/*a\nb*/"),
    ];
    for (src, expected) in cases {
        assert_eq!(last(src), expected, "{src}");
    }
}

// ----------------------------------------------------------------- files

#[test]
fn reading_files() {
    let d = dir(&[("a.txt", "olá\n")]);
    std::fs::write(d.join("bad.txt"), [0xff, 0xfe]).unwrap();
    let e = ok_in(&d, "let fs = import \"std/fs\"; fs.read(\"a.txt\"); fs.read(\"none.txt\"); fs.read(\"bad.txt\"); fs.read_or(\"none.txt\", \"?\");");
    assert_eq!(val(&e, 1), "Ok(\"olá\\n\")");
    assert!(val(&e, 2).starts_with("Err("), "{}", val(&e, 2));
    assert!(val(&e, 3).contains("not valid UTF-8"), "{}", val(&e, 3));
    assert_eq!(val(&e, 4), "\"?\"");
}

#[test]
fn a_changed_file_reevaluates_only_its_readers() {
    let d = dir(&[("a.txt", "one")]);
    let mut e = ok_in(&d, "let fs = import \"std/fs\"; let t = fs.read_or(\"a.txt\", \"\"); t ++ \"!\"; 1 + 1;");
    assert_eq!(val(&e, 2), "\"one!\"");
    e.update();
    assert!(e.stats.evaluated.is_empty());
    tick();
    write(&d.join("a.txt"), "two");
    e.update();
    assert_eq!(val(&e, 2), "\"two!\"");
    let evaluated: Vec<usize> = e.stats.evaluated.iter().filter_map(|c| e.cell_index(*c)).collect();
    assert!(evaluated.contains(&1) && evaluated.contains(&2) && !evaluated.contains(&3), "{evaluated:?}");
}

#[test]
fn writing_is_an_action() {
    let d = dir(&[]);
    let e = ok_in(&d, "let fs = import \"std/fs\"; fs.write(\"out.txt\", \"olá\");");
    assert!(!d.join("out.txt").exists(), "evaluation does not write");
    let shown = val(&e, 1);
    assert!(shown.starts_with("write_file(") && shown.contains("out.txt"), "{shown}");
}

#[test]
fn every_std_module_loads_cleanly() {
    fn visit(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let p = entry.unwrap().path();
            if p.is_dir() {
                visit(&p, out);
            } else if p.extension().is_some_and(|e| e == "sw") {
                out.push(p);
            }
        }
    }
    let lib = sw_core::module::lib_dir();
    let mut modules = vec![];
    visit(&lib.join("std"), &mut modules);
    assert!(modules.len() >= 9, "{modules:?}");
    for m in modules {
        let path = m.strip_prefix(lib).unwrap().with_extension("");
        ok(&format!("let m = import \"{}\";", path.display()));
    }
}

// ----------------------------------------------------------------- load

#[test]
fn load_brings_only_the_names() {
    let d = dir(&[(
        "other.sw",
        "let n = 41;\nlet id = fn(x) x end;\nlet greet = fn(who) \"hi \" ++ who end;\nkey(\"F1\", insert(\"a\"));\n/*not shown*/",
    )]);
    let e = ok_in(
        &d,
        "let f = fn(path) let d = load(path) in d.n + 1 end;\nf(\"./other\");\nlet d = load(\"./other\");\n(d.greet(\"you\"), d.id(true));",
    );
    assert_eq!(val(&e, 1), "42");
    assert_eq!(val(&e, 3), "(\"hi you\", true)");
    // Its keys and text are not applied.
    assert!(e.document().key("F1").is_none());
    assert!(!e.document().to_markdown().contains("not shown"));
    assert_eq!(e.items().len(), 4);
}

#[test]
fn loaded_definitions_are_checked_against_their_use() {
    let d = dir(&[("other.sw", "let n = 41;\nlet t = \"x\";")]);
    let e = engine_in(&d, "let d = load(\"./other\");\nd.t + 1;\nd.nope;\nlet x: Int = d.n;\nx;");
    let found = e.diagnostics();
    assert!(found.iter().any(|m| m.contains("`t` of") && m.contains("is `Text`, but it is used here as `Int`")), "{found:?}");
    assert!(found.iter().any(|m| m.contains("does not define `nope`")), "{found:?}");
    assert_eq!(val(&e, 4), "41");
    // A definition whose type says nothing of the one it uses is refused:
    // other cells could use it as anything.
    let e = engine_in(&d, "let d = load(\"./other\");\nlet m = d.n;");
    assert!(e.diagnostics().iter().any(|m| m.contains("used here as `a`")), "{:?}", e.diagnostics());
    assert_eq!(last_in(&d, "let d = load(\"./other\");\nshow(d.n);"), "\"41\"");
    let e = engine_in(&d, "let m = load(\"./missing\");\nm.x + 1;");
    assert!(e.diagnostics().iter().any(|m| m.contains("cannot read module")), "{:?}", e.diagnostics());
    let d = errors("let d = load(\"x\"); d.T;");
    assert!(d.iter().any(|m| m.contains("only the values")), "{d:?}");
}

#[test]
fn changed_loaded_documents_reevaluate_their_users() {
    let d = dir(&[("other.sw", "let n = 1;")]);
    let mut e = ok_in(&d, "let get: () -> Int = fn() let d = load(\"./other\") in d.n end;\nget() + 1;\n5;");
    assert_eq!(val(&e, 1), "2");
    tick();
    write(&d.join("other.sw"), "let n = 10;");
    assert!(e.files_changed());
    e.update();
    assert_eq!(val(&e, 1), "11");
    let evaluated: Vec<usize> = e.stats.evaluated.iter().filter_map(|c| e.cell_index(*c)).collect();
    assert!(!evaluated.contains(&2), "{evaluated:?}");
    // Changing its type is caught where it is used.
    tick();
    write(&d.join("other.sw"), "let n = \"ten\";");
    e.update();
    assert!(e.diagnostics().iter().any(|m| m.contains("is `Text`")), "{:?}", e.diagnostics());
}

#[test]
fn calling_a_document_visits_it() {
    let d = dir(&[("other.sw", "let n = 1;")]);
    let e = ok_in(&d, "let visit = fn(doc) let d = load(doc) in d() end;\nvisit(\"./other\");\nreturn();");
    let shown = val(&e, 1);
    assert!(shown.starts_with("visit(") && shown.contains("other.sw"), "{shown}");
    assert_eq!(val(&e, 2), "return()");
    assert_eq!(ty(&e, 0), "Text -> Action");
    // Visiting does not load the document.
    assert_eq!(e.modules().len(), ok("1;").modules().len());
}

#[test]
fn handlers_load_documents_when_called() {
    let d = dir(&[("other.sw", "let n = 7;")]);
    let mut e = ok_in(&d, "let f = fn(x) let d = load(\"./other\") in d.n + x end;\nf;");
    let f = e.cell_value(e.items()[1]).unwrap().clone();
    assert!(e.call(&f, vec![sw_core::Value::Int(1)]).is_err());
    assert_eq!(e.call_loading(&f, vec![sw_core::Value::Int(1)]).unwrap().to_string(), "8");
}

#[test]
fn anonymous_files_live_in_memory() {
    use sw_core::files;
    let p = std::path::Path::new("mem:test/notes");
    files::write(p, b"one").unwrap();
    let mut e = ok("let fs = import \"std/fs\";\nfs.read_or(\"mem:test/notes\", \"?\");");
    assert_eq!(val(&e, 1), "\"one\"");
    files::append(p, b" two").unwrap();
    assert!(e.files_changed());
    e.update();
    assert_eq!(val(&e, 1), "\"one two\"");
    assert!(!p.exists(), "never on disk");
    // An anonymous document is loaded, imported or visited like a file.
    let e = engine("let d = load(\"mem:test/doc\");\nlet n: Int = d.n;\nn;");
    assert!(e.diagnostics().iter().any(|m| m.contains("cannot read module mem:test/doc.sw")), "{:?}", e.diagnostics());
    files::write(std::path::Path::new("mem:test/doc.sw"), fenced("let n = 5;").as_bytes()).unwrap();
    let e = ok("let d = load(\"mem:test/doc\");\nlet n: Int = d.n;\nn;");
    assert_eq!(val(&e, 2), "5");
    assert_eq!(last("let m = import \"mem:test/doc\"; m.n + 1;"), "6");
}

#[test]
fn names_pick_their_backend() {
    use std::path::Path;
    use sw_core::files;
    let d = dir(&[("a.txt", "disk")]);
    let on_disk = format!("file:{}", d.join("a.txt").display());
    assert_eq!(files::read_text(Path::new(&on_disk)).unwrap(), "disk");
    assert_eq!(files::protocol(Path::new("mem:x")).as_deref(), Some("mem"));
    // A name with an unknown protocol is a file on disk like any other.
    assert_eq!(files::protocol(Path::new("notes:x")), None);
    // Names with a protocol are absolute, and normalized.
    assert_eq!(files::resolve(Some(Path::new("mem:a/b")), "../c/./d"), Path::new("mem:a/c/d"));
    assert_eq!(files::resolve(Some(Path::new("/x")), "mem:y"), Path::new("mem:y"));
    // Relative names of an anonymous document stay anonymous.
    files::write(Path::new("mem:names/lib.sw"), fenced("let k = 3;").as_bytes()).unwrap();
    files::write(Path::new("mem:names/doc.sw"), fenced("let lib = import \"./lib\";\nlib.k + 1;").as_bytes()).unwrap();
    let e = sw_core::Engine::open(Path::new("mem:names/doc.sw")).unwrap();
    assert!(e.diagnostics().is_empty(), "{:?}", e.diagnostics());
    assert_eq!(val(&e, 1), "4");
    // Custom backends.
    struct Upper;
    impl files::Backend for Upper {
        fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
            Ok(path.to_string_lossy().to_uppercase().into_bytes())
        }
        fn write(&self, _: &Path, _: &[u8]) -> std::io::Result<()> {
            Err(std::io::ErrorKind::PermissionDenied.into())
        }
        fn append(&self, _: &Path, _: &[u8]) -> std::io::Result<()> {
            Err(std::io::ErrorKind::PermissionDenied.into())
        }
        fn stamp(&self, _: &Path) -> Option<files::Stamp> {
            Some(files::Stamp { len: 0, modified: None, version: 0 })
        }
    }
    files::register("upper", std::sync::Arc::new(Upper));
    assert_eq!(last("let fs = import \"std/fs\"; fs.read_or(\"upper:hi\", \"\");"), "\"UPPER:HI\"");
}
