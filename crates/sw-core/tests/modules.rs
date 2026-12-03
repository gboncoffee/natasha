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
    std::fs::write(path, src).unwrap();
}

fn engine_in(d: &Path, src: &str) -> Engine {
    Engine::load_in(src, Some(d.to_path_buf())).unwrap()
}

fn ok_in(d: &Path, src: &str) -> Engine {
    let e = engine_in(d, src);
    assert!(e.diagnostics().is_empty(), "unexpected diagnostics: {:#?}", e.diagnostics());
    e
}

/// Waits until a file's modification time can differ from its last write.
fn tick() {
    std::thread::sleep(std::time::Duration::from_millis(20));
}

#[test]
fn qualified_listed_and_aliased_imports() {
    assert_eq!(last("import std.list; list.length([1, 2, 3]);"), "3");
    assert_eq!(last("import std.list as l; l.reverse([1, 2]);"), "[2, 1]");
    assert_eq!(last("import std.text (join, split); join(\"-\", split(\"a b c\", \" \"));"), "\"a-b-c\"");
    // A listed import keeps the qualified names too.
    assert_eq!(last("import std.text (join); text.length(\"abc\");"), "3");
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
    assert_eq!(last("#no_prelude\nimport builtin; builtin.int_to_text(3);"), "\"3\"");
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
    let d = errors("import std.nothing;");
    assert!(d.iter().any(|m| m.contains("no module `std.nothing`")), "{d:?}");
    let d = errors("import std.list (nope);");
    assert!(d.iter().any(|m| m.contains("does not define `nope`")), "{d:?}");
    let dir = dir(&[]);
    let e = engine_in(&dir, "import missing;");
    assert!(e.diagnostics().iter().any(|m| m.contains("cannot read module")), "{:?}", e.diagnostics());
}

#[test]
fn ambiguous_names() {
    let d = dir(&[("a.sw", "let x = 1;"), ("b.sw", "let x = 2;")]);
    let e = engine_in(&d, "import a (x); import b (x); x;");
    assert!(e.diagnostics().iter().any(|m| m.contains("imported from both")), "{:?}", e.diagnostics());
    // Qualified names stay usable.
    let e = ok_in(&d, "import a (x); import b; x + b.x;");
    assert_eq!(val(&e, 2), "3");
}

#[test]
fn local_modules_and_types() {
    let d = dir(&[
        ("shapes.sw", "type Shape = Circle(Int) | Square(Int);\nlet area = fn(s) match s with | Circle(r) => 3 * r * r | Square(a) => a * a end end;"),
        // Imports are relative to the importing file.
        ("sub/deep.sw", "import sizes;\nlet big = sizes.big;"),
        ("sub/sizes.sw", "let big = 10;"),
    ]);
    let e = ok_in(&d, "import shapes (Shape); import sub.deep; let s: Shape = Circle(1); shapes.area(s) + shapes.area(Square(deep.big));");
    assert_eq!(val(&e, 3), "103");
    // Patterns with qualified constructors.
    let e = ok_in(&d, "import shapes; match shapes.Circle(2) with | shapes.Circle(r) => r | _ => 0 end;");
    assert_eq!(val(&e, 1), "2");
}

#[test]
fn import_cycles_are_errors() {
    let d = dir(&[("a.sw", "import b; let x = 1;"), ("b.sw", "import a; let y = 2;")]);
    let e = engine_in(&d, "import a; a.x;");
    assert!(e.diagnostics().iter().any(|m| m.contains("cycle")), "{:?}", e.diagnostics());
}

#[test]
fn imported_items_apply_once() {
    let d = dir(&[
        ("keys.sw", "import common;\nkey(\"F1\", insert(\"a\"));\nlet unused = 1;\n/*not shown*/"),
        ("common.sw", "key(\"F2\", insert(\"b\"));\ntitle(1, /*not shown either*/);"),
    ]);
    let e = ok_in(&d, "import keys; import common; /*text*/");
    let doc = e.document();
    assert!(doc.key("F1").is_some() && doc.key("F2").is_some());
    assert_eq!(doc.keys.len(), 2, "each module once");
    assert_eq!(doc.to_markdown().trim(), "text");
}

#[test]
fn the_editor_module_binds_keys_and_mouse() {
    let e = ok("import std.editor;");
    let doc = e.document();
    assert!(doc.key("a").is_some() && doc.key("Ctrl+Z").is_some() && doc.key("ç").is_some());
    assert_eq!(doc.handlers.len(), 1);
}

#[test]
fn broken_module_shows_an_error_and_keeps_working_items() {
    let d = dir(&[("m.sw", "key(\"F1\", insert(\"a\"));\nlet bad = 1 + true;")]);
    let e = engine_in(&d, "import m;");
    assert!(e.document().key("F1").is_some());
    assert!(e.document().to_markdown().contains("m.sw: cell 1"), "{}", e.document().to_markdown());
}

#[test]
fn modules_are_not_recomputed_by_document_edits() {
    let mut e = ok("import std.text; text.length(\"abc\");");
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
    let mut e = ok_in(&d, "import m; m.x + 1; 5;");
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
    assert_eq!(last("import std.text; text.length(\"aç😀\");"), "3");
    assert_eq!(last("import std.text; text.slice(\"aç😀b\", 1, 3);"), "\"ç😀\"");
    assert_eq!(last("import std.text; text.slice(\"abc\", -5, 99);"), "\"abc\"");
    assert_eq!(last("import std.text; text.char_at(\"ação\", 1);"), "Some(\"ç\")");
    assert_eq!(last("import std.text; text.to_int(\" 42 \");"), "Some(42)");
    assert_eq!(last("import std.text; text.to_int(\"x\");"), "None");
}

#[test]
fn stdlib_functions() {
    let cases = [
        ("import std.list; list.fold_left(fn(a, x) a - x end, 10, [1, 2]);", "7"),
        ("import std.list; list.fold_right(fn(x, a) x - a end, [1, 2], 0);", "-1"),
        ("import std.list; list.append([1], [2, 3]);", "[1, 2, 3]"),
        ("import std.list; list.concat([[1], [], [2]]);", "[1, 2]"),
        ("import std.list; list.filter(fn(x) x > 1 end, [1, 2, 3]);", "[2, 3]"),
        ("import std.list; (list.any(fn(x) x == 2 end, [1, 2]), list.all(fn(x) x == 2 end, [1, 2]));", "(true, false)"),
        ("import std.list; (list.find(fn(x) x > 1 end, [1, 2, 3]), list.nth([1, 2], 5));", "(Some(2), None)"),
        ("import std.list; list.range(0, 3);", "[0, 1, 2]"),
        ("import std.option; (option.map(fn(x) x + 1 end, Some(1)), option.with_default(None, 0));", "(Some(2), 0)"),
        ("import std.option; option.and_then(Some(1), fn(x) if x > 0 then Some(x) else None end);", "Some(1)"),
        ("import std.result; (result.map(fn(x) x + 1 end, Ok(1)), result.map_err(fn(e) e ++ \"!\" end, Err(\"no\")));", "(Ok(2), Err(\"no!\"))"),
        ("import std.result; (result.with_default(Err(\"e\"), 0), result.to_option(Ok(3)));", "(0, Some(3))"),
        ("import std.text; text.split(\"a,,b\", \",\");", "[\"a\", \"\", \"b\"]"),
        ("import std.text; text.lines(\"a\\nb\");", "[\"a\", \"b\"]"),
        ("import std.text; text.trim(\"  a b \\n\");", "\"a b\""),
        ("import std.text; (text.trim(\"r\"), text.trim_start(\" \\r\\na \"), text.trim_end(\" a\\r \"));", "(\"r\", \"a \", \" a\")"),
        ("import std.text; text.replace(\"a-b-c\", \"-\", \"+\");", "\"a+b+c\""),
        ("import std.text; (text.starts_with(\"abc\", \"ab\"), text.ends_with(\"abc\", \"bc\"), text.contains(\"abc\", \"x\"));", "(true, true, false)"),
        ("import std.text; (text.index_of(\"abcb\", \"b\"), text.repeat(\"ab\", 2), text.from_chars([\"o\", \"i\"]));", "(Some(1), \"abab\", \"oi\")"),
        ("import std.hypertext; hypertext.join(hypertext.from_text(\", \"), [/*a*/, hypertext.bold(/*b*/)]);", "/*a, **b***/"),
        ("import std.hypertext; hypertext.from_lines([\"a\", \"b\"]);", "/*a\nb*/"),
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
    let e = ok_in(&d, "import std.fs; fs.read(\"a.txt\"); fs.read(\"none.txt\"); fs.read(\"bad.txt\"); fs.read_or(\"none.txt\", \"?\");");
    assert_eq!(val(&e, 1), "Ok(\"olá\\n\")");
    assert!(val(&e, 2).starts_with("Err("), "{}", val(&e, 2));
    assert!(val(&e, 3).contains("not valid UTF-8"), "{}", val(&e, 3));
    assert_eq!(val(&e, 4), "\"?\"");
}

#[test]
fn a_changed_file_reevaluates_only_its_readers() {
    let d = dir(&[("a.txt", "one")]);
    let mut e = ok_in(&d, "import std.fs; let t = fs.read_or(\"a.txt\", \"\"); t ++ \"!\"; 1 + 1;");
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
    let e = ok_in(&d, "import std.fs; fs.write(\"out.txt\", \"olá\");");
    assert!(!d.join("out.txt").exists(), "evaluation does not write");
    let shown = val(&e, 1);
    assert!(shown.starts_with("write_file(") && shown.contains("out.txt"), "{shown}");
}

#[test]
fn every_std_module_loads_cleanly() {
    for m in sw_core::module::std_modules() {
        ok(&format!("import std.{m};"));
    }
}
