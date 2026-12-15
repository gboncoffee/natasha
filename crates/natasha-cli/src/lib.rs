//! `natasha`: command line front end for Natasha. The window's program
//! (`natasha-gui`, installed as `natasha`) runs it when given arguments.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use natasha_doc::index::Index;
use natasha_doc::{Document, docs, export, files, rhymes, scansion, semantics, site, tangle, verse};

const USAGE: &str = "\
usage:
  natasha                             open the window, at ~/nat/first.nat
  natasha render <doc>                print the document as Markdown
  natasha export md|html <doc> [out]  render the document as Markdown or HTML,
                                      to out or to standard output
  natasha export site <doc> <dir>     write the document and those it links to,
                                      recursively, as pages of HTML, to dir, with
                                      the files they link to and show
  natasha fmt <doc>                   print the document in canonical form
  natasha outline <doc>               print its titles
  natasha tasks [<doc>]               print its tasks (without a document, the
                                      open tasks of every document of ~/nat and
                                      of those first links to)
  natasha links <doc>                 print its links, those leading nowhere marked
  natasha backlinks <doc>             print the links of the documents known
                                      with it to it (those of ~/nat, those first
                                      links to and, from a document outside
                                      ~/nat, those it links to, recursively)
  natasha tangle <doc>...             write the blocks of code of the documents
                                      to the files they are tangled to
  natasha scan <line>                 print the line of verse scanned (Portuguese)
                                      and its count of syllables
  natasha rhymes <word>               print the document of the rhymes of the
                                      word, from the dictionary of ~/nat (VERO's
                                      pt_BR.dic and pt_BR.aff; see the README)

<doc> is a file, or the name of a document of ~/nat (`notes`).";

/// Runs the command of the arguments (without the program's name).
pub fn run(args: &[String]) -> ExitCode {
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["render", doc] => load(doc).map(|(_, d)| print!("{}", export::to_markdown(&d.text))),
        ["export", "site", doc, dir] => export_site(doc, dir),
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
        ["tangle", docs @ ..] if !docs.is_empty() => tangle(docs),
        ["scan", line] => {
            let scanned = scansion::render(line);
            println!("{scanned}\t{}", verse::count(&scanned).unwrap_or(0));
            Ok(())
        }
        ["rhymes", word] => rhymes::rhymes(word).map(|src| println!("{src}")),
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

/// The file of a document named on the command line: a file, or a name of `~/nat`.
fn path_of(name: &str) -> Result<PathBuf, String> {
    let p = Path::new(name);
    if files::exists(p) {
        return Ok(p.to_path_buf());
    }
    let found = docs::doc_path(name, None);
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
            let title = export::title(&doc.text).unwrap_or_else(|| docs::short_name(&path));
            let page = export::Page { date: export::date(&doc), ..export::Page::of(&doc.text, &title, &export::Alone) };
            page.html()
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

/// Exports a document and those it links to as a website: each page and
/// file, written or not (already as exported), then what was not exported.
fn export_site(name: &str, dir: &str) -> Result<(), String> {
    let (path, doc) = load(name)?;
    let report = site::export(&path, &doc, Path::new(dir))?;
    for (p, written) in report.pages.iter().chain(&report.files) {
        println!("{}  {}", if *written { "written  " } else { "unchanged" }, Path::new(dir).join(p).display());
    }
    for s in &report.skipped {
        eprintln!("not exported  {s}");
    }
    Ok(())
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
    let index = Index::docs(None);
    for (e, t) in index.open_tasks() {
        println!("{}@{}  [ ] {}", e.name, t.line, t.text);
    }
}

fn links(path: &Path, doc: &Document) {
    let index = Index::docs(Some(path));
    for l in semantics::links(&doc.text) {
        let why = index.check(path, &l).map(|b| format!("  ({b})")).unwrap_or_default();
        println!("{:>5}  {} \u{2192} {}{why}", l.line, l.text, l.target);
    }
}

fn backlinks(path: &Path) {
    let index = Index::docs(Some(path));
    for (e, l) in index.backlinks(path) {
        println!("{}@{}  {} \u{2192} {}", e.name, l.line, l.text, l.target);
    }
}

/// Tangles documents together: each file they are tangled to, written or
/// not (already as tangled), and from how many blocks.
fn tangle(names: &[&str]) -> Result<(), String> {
    let docs = names.iter().map(|n| load(n).map(|(p, d)| (Some(p), d))).collect::<Result<Vec<_>, _>>()?;
    let files = tangle::tangle(&docs)?;
    if files.is_empty() {
        return Err("nothing to tangle".into());
    }
    let mut failed = false;
    for (f, done) in files {
        let n = f.from.len();
        let blocks = format!("{n} block{}", if n == 1 { "" } else { "s" });
        match done {
            Ok(tangle::Outcome::Written) => println!("written    {}  ({blocks})", f.path.display()),
            Ok(tangle::Outcome::Unchanged) => println!("unchanged  {}  ({blocks})", f.path.display()),
            Err(e) => {
                eprintln!("{e}");
                failed = true;
            }
        }
    }
    if failed { Err("some files were not written".into()) } else { Ok(()) }
}
