//! `sw`: command line front end for The Software.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use sw_doc::index::Index;
use sw_doc::{Document, docs, export, files, semantics};

const USAGE: &str = "\
usage:
  sw render <doc>                print the document as Markdown
  sw export md|html <doc> [out]  render the document as Markdown or HTML,
                                 to out or to standard output
  sw fmt <doc>                   print the document in canonical form
  sw outline <doc>               print its titles
  sw tasks [<doc>]               print its tasks (without a document, the
                                 open tasks of every document of ~/sw)
  sw links <doc>                 print its links, those leading nowhere marked
  sw backlinks <doc>             print the links of documents of ~/sw to it

<doc> is a file, or the name of a document of ~/sw (`notes`).";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["render", doc] => load(doc).map(|(_, d)| print!("{}", export::to_markdown(&d.text))),
        ["export", format, doc] => export_to(format, doc, None),
        ["export", format, doc, out] => export_to(format, doc, Some(out)),
        ["fmt", doc] => load(doc).map(|(_, d)| print!("{}", d.source())),
        ["outline", doc] => load(doc).map(|(_, d)| outline(&d)),
        ["tasks", doc] => load(doc).map(|(_, d)| tasks(&d)),
        ["tasks"] => {
            all_tasks();
            Ok(())
        }
        ["links", doc] => load(doc).map(|(p, d)| links(&p, &d)),
        ["backlinks", doc] => path_of(doc).map(|p| backlinks(&p)),
        _ => Err(USAGE.to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// The file of a document named on the command line: a file, or a name of `~/sw`.
fn path_of(name: &str) -> Result<PathBuf, String> {
    let p = Path::new(name);
    if files::exists(p) {
        return Ok(p.to_path_buf());
    }
    let cwd = std::env::current_dir().ok();
    let found = docs::find_document(name, cwd.as_deref());
    if files::exists(&found) { Ok(found) } else { Err(format!("no document {name}")) }
}

fn load(name: &str) -> Result<(PathBuf, Document), String> {
    let path = path_of(name)?;
    let doc = Document::open(&path)?;
    Ok((path, doc))
}

fn export_to(format: &str, name: &str, out: Option<&str>) -> Result<(), String> {
    let (path, doc) = load(name)?;
    let text = match format {
        "md" | "markdown" => export::to_markdown(&doc.text),
        "html" => {
            let title = semantics::outline(&doc.text).first().map_or_else(|| docs::short_name(&path), |h| h.text.clone());
            export::to_html(&doc.text, &title)
        }
        _ => return Err(format!("no format {format} (md or html)")),
    };
    match out {
        Some(out) => files::write(Path::new(out), text.as_bytes()).map_err(|e| format!("{out}: {e}")),
        None => {
            print!("{text}");
            Ok(())
        }
    }
}

fn outline(doc: &Document) {
    for h in semantics::outline(&doc.text) {
        println!("{:>5}  {}{}  #{}", h.line, "  ".repeat(h.level.saturating_sub(1) as usize), h.text, h.slug);
    }
}

fn tasks(doc: &Document) {
    for t in semantics::tasks(&doc.text) {
        let section = if t.section.is_empty() { String::new() } else { format!("  ({})", t.section.join(" / ")) };
        println!("{:>5}  [{}] {}{section}", t.line, if t.done { 'x' } else { ' ' }, t.text);
    }
}

fn all_tasks() {
    let index = Index::docs();
    for (e, t) in index.open_tasks() {
        println!("{}@{}  [ ] {}", e.name, t.line, t.text);
    }
}

fn links(path: &Path, doc: &Document) {
    let index = Index::docs();
    for l in semantics::links(&doc.text) {
        let why = index.check(path, &l).map(|b| format!("  ({b})")).unwrap_or_default();
        println!("{:>5}  {} \u{2192} {}{why}", l.line, l.text, l.target);
    }
}

fn backlinks(path: &Path) {
    let index = Index::docs();
    for (e, l) in index.backlinks(path) {
        println!("{}@{}  {} \u{2192} {}", e.name, l.line, l.text, l.target);
    }
}
