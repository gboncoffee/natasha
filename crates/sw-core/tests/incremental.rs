mod common;

use common::*;
use sw_core::Engine;
use sw_graph::NodeId;

const DOC: &str = r#"
/*Intro text.*/
let base = 10;
let f = fn(x) x + base end;
let unrelated = 5;
f(1);
unrelated * 2;
"#;

fn idx(e: &Engine, cells: &[NodeId]) -> Vec<usize> {
    // Cells of the document only (loading also evaluates the prelude's).
    let mut v: Vec<usize> = cells.iter().filter_map(|c| e.cell_index(*c)).collect();
    v.sort();
    v
}

fn edit(e: &mut Engine, index: usize, src: &str) -> (Vec<usize>, Vec<usize>, Vec<usize>) {
    e.set_item(index, src).unwrap();
    e.update();
    let s = e.stats.clone();
    (idx(e, &s.resolved), idx(e, &s.typechecked), idx(e, &s.evaluated))
}

#[test]
fn initial_load_computes_everything() {
    let e = ok(DOC);
    assert_eq!(idx(&e, &e.stats.evaluated), vec![0, 1, 2, 3, 4, 5]);
    assert_eq!(val(&e, 4), "11");
}

#[test]
fn nothing_changes_nothing_recomputes() {
    let mut e = ok(DOC);
    e.update();
    assert!(e.stats.resolved.is_empty() && e.stats.typechecked.is_empty() && e.stats.evaluated.is_empty());
}

#[test]
fn editing_prose_touches_only_that_cell() {
    let mut e = ok(DOC);
    assert_eq!(edit(&mut e, 0, "/*New intro.*/"), (vec![0], vec![0], vec![0]));
    assert_eq!(e.document().to_markdown().lines().next(), Some("New intro."));
}

#[test]
fn same_type_does_not_retype_dependents() {
    let mut e = ok(DOC);
    // `base` keeps type Int but changes value: dependents are re-evaluated, not re-typechecked.
    let (resolved, typechecked, evaluated) = edit(&mut e, 1, "let base = 20;");
    assert_eq!(resolved, vec![1]);
    assert_eq!(typechecked, vec![1]);
    assert_eq!(evaluated, vec![1, 2, 4]);
    assert_eq!(val(&e, 4), "21");
}

#[test]
fn same_value_does_not_reevaluate_dependents() {
    let mut e = ok(DOC);
    let (_, _, evaluated) = edit(&mut e, 1, "let base = 5 + 5;");
    assert_eq!(evaluated, vec![1]);
}

#[test]
fn changing_a_function_reevaluates_its_callers() {
    let mut e = ok(DOC);
    let (_, typechecked, evaluated) = edit(&mut e, 2, "let f = fn(y) y * base end;");
    assert_eq!(typechecked, vec![2]);
    assert_eq!(evaluated, vec![2, 4]);
    assert_eq!(val(&e, 4), "10");
}

#[test]
fn changing_a_type_retypes_dependents() {
    let mut e = ok(DOC);
    let (_, typechecked, _) = edit(&mut e, 1, "let base = \"ten\";");
    assert_eq!(typechecked, vec![1, 2]);
    assert!(e.diagnostics()[0].contains("type mismatch"));
    // Fixing it brings everything back.
    edit(&mut e, 1, "let base = 1;");
    assert!(e.diagnostics().is_empty(), "{:?}", e.diagnostics());
    assert_eq!(val(&e, 4), "2");
}

#[test]
fn undo_and_redo() {
    let mut e = ok(DOC);
    edit(&mut e, 1, "let base = 100;");
    assert_eq!(val(&e, 4), "101");
    assert!(e.undo());
    e.update();
    assert_eq!(val(&e, 4), "11");
    assert!(e.redo());
    e.update();
    assert_eq!(val(&e, 4), "101");
}

#[test]
fn structural_edits() {
    let mut e = engine("double(4);");
    assert!(e.diagnostics()[0].contains("unbound name `double`"));
    e.append("let double = fn(x) x * 2 end;").unwrap();
    e.update();
    assert!(e.diagnostics().is_empty());
    assert_eq!(val(&e, 0), "8");
    // Only the new definition and the cell that looked the name up are resolved again.
    assert_eq!(idx(&e, &e.stats.resolved), vec![0, 1]);

    e.remove_item(1).unwrap();
    e.update();
    assert!(e.diagnostics()[0].contains("unbound name `double`"));
}

#[test]
fn cell_identity_survives_edits() {
    let mut e = ok(DOC);
    let cell = e.items()[4];
    edit(&mut e, 4, "f(2) + f(3);");
    assert_eq!(e.items()[4], cell);
    assert_eq!(val(&e, 4), "25");
}

#[test]
fn source_roundtrips_after_edits() {
    let mut e = ok(DOC);
    edit(&mut e, 3, "let unrelated = [1, 2];");
    let src = e.source();
    let e2 = Engine::load(&src).unwrap();
    assert_eq!(e2.source(), src);
    // Text before a block of code gets its line break in the file.
    assert_eq!(e2.document().to_markdown(), e.document().to_markdown());
    assert_eq!(e2.document().keys, e.document().keys);
}
