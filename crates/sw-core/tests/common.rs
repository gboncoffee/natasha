#![allow(dead_code)]

use sw_core::Engine;

pub fn engine(src: &str) -> Engine {
    let e = Engine::load_code(src).unwrap_or_else(|err| panic!("parse error: {err}"));
    e
}

pub fn ok(src: &str) -> Engine {
    let e = engine(src);
    let d = e.diagnostics();
    assert!(d.is_empty(), "unexpected diagnostics: {d:#?}\n--- source ---\n{src}");
    e
}

/// Type of the item at `index`, as text.
pub fn ty(e: &Engine, index: usize) -> String {
    let cell = e.items()[index];
    e.cell_type(cell).map(|t| t.to_string()).unwrap_or_else(|| format!("<no type: {:?}>", e.cell_errors(cell)))
}

/// Value of the item at `index`, as text.
pub fn val(e: &Engine, index: usize) -> String {
    let cell = e.items()[index];
    e.cell_value(cell).map(|v| v.to_string()).unwrap_or_else(|| format!("<no value: {:?}>", e.cell_errors(cell)))
}

/// Value of the last item.
pub fn last(src: &str) -> String {
    let e = ok(src);
    val(&e, e.items().len() - 1)
}

/// Diagnostics of a document expected to fail.
pub fn errors(src: &str) -> Vec<String> {
    let e = engine(src);
    let d = e.diagnostics();
    assert!(!d.is_empty(), "expected diagnostics\n--- source ---\n{src}");
    d
}

/// Code as the text of a document: in a block of code.
pub fn fenced(src: &str) -> String {
    format!("<pre>\n{src}\n</pre>\n")
}
