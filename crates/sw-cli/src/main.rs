//! `sw`: command line front end for The Software.

use std::process::ExitCode;

use rustyline::DefaultEditor;
use rustyline::error::ReadlineError;
use sw_core::{Action, Engine};
use sw_graph::NodeId;

const USAGE: &str = "\
usage:
  sw render <file>   print the document as Markdown, plus its key and button bindings
  sw export <backend> <file> [out]
                     render the document with a backend, a module path and a name
                     (std/hypertext/render.markdown, std/hypertext/render.html,
                     or ./module.name next to the file)
                     to out, or to standard output
  sw check <file>    print the type (or errors) of every cell
  sw fmt <file>      print the document in canonical form
  sw repl [file]     edit a document interactively";

const REPL_HELP: &str = "\
commands (N is a cell index, see :list):
  <items>            append items to the document
  :list              show cells with their types
  :set N <item>      replace cell N (keeps its identity)
  :insert N <items>  insert items before cell N
  :delete N          remove cell N
  :undo / :redo
  :render            show the rendered document
  :stats             show what the last update recomputed
  :expand N          show cell N after macro expansion
  :key K             run the action bound to key K
  :click LABEL       run the action of button LABEL
  :source            print the document source
  :save PATH         write the document source to PATH
  :help / :quit";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["render", path] => load(path).map(|e| render(&e)),
        ["export", backend, path] => load(path).and_then(|e| export(&e, backend, None)),
        ["export", backend, path, out] => load(path).and_then(|e| export(&e, backend, Some(out))),
        ["check", path] => load(path).map(|e| check(&e)),
        ["fmt", path] => load(path).map(|e| {
            print!("{}", e.source());
            e.diagnostics().is_empty()
        }),
        ["repl"] => repl(Engine::new()),
        ["repl", path] => load(path).and_then(repl),
        _ => Err(USAGE.to_string()),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn load(path: &str) -> Result<Engine, String> {
    Engine::open(std::path::Path::new(path))
}

fn print_diagnostics(e: &Engine) -> bool {
    let d = e.diagnostics();
    for m in &d {
        eprintln!("error: {m}");
    }
    d.is_empty()
}

fn bindings(e: &Engine) -> String {
    let doc = e.document();
    let mut out = String::new();
    // The editor's own keys (std/editor) are only counted.
    if doc.implicit_keys > 0 {
        out.push_str(&format!("({} keys of the editor)\n", doc.implicit_keys));
    }
    for (k, a) in &doc.keys[doc.implicit_keys..] {
        out.push_str(&format!("key {k} -> {a}\n"));
    }
    for (l, a) in &doc.buttons {
        out.push_str(&format!("button \"{l}\" -> {a}\n"));
    }
    out
}

fn render(e: &Engine) -> bool {
    println!("{}", e.document().to_markdown());
    let b = bindings(e);
    if !b.is_empty() {
        println!("\n--- bindings ---\n{}", b.trim_end());
    }
    print_diagnostics(e)
}

fn export(e: &Engine, backend: &str, out: Option<&str>) -> Result<bool, String> {
    let text = e.export_with(backend)?;
    match out {
        Some(path) => std::fs::write(path, text.as_bytes()).map_err(|err| format!("cannot write {path}: {err}"))?,
        None => print!("{text}"),
    }
    Ok(print_diagnostics(e))
}

fn summary(e: &Engine, cell: NodeId) -> String {
    let mut s = sw_syntax::print_item(e.graph(), cell).replace('\n', " ");
    if s.chars().count() > 50 {
        s = s.chars().take(47).collect::<String>() + "...";
    }
    s
}

fn cell_line(e: &Engine, i: usize, cell: NodeId) -> String {
    let status = match e.cell_type(cell) {
        _ if !e.cell_errors(cell).is_empty() => "<error>".to_string(),
        Some(t) => t.to_string(),
        None => "?".to_string(),
    };
    format!("[{i}] {:<52} : {status}", summary(e, cell))
}

fn check(e: &Engine) -> bool {
    for (i, &cell) in e.items().iter().enumerate() {
        println!("{}", cell_line(e, i, cell));
    }
    print_diagnostics(e)
}

fn write_file(path: &str, text: &str) {
    match std::fs::write(path, text.as_bytes()) {
        Ok(()) => println!("wrote {path}"),
        Err(err) => println!("cannot write {path}: {err}"),
    }
}

fn run_action(e: &Engine, a: &Action) {
    match a {
        Action::WriteFile(path, text) => write_file(path, text),
        Action::Export(path, backend) => match e.export(&backend.0) {
            Ok(text) => write_file(path, &text),
            Err(err) => println!("cannot export {path}: {err}"),
        },
        Action::Seq(xs) => xs.iter().for_each(|x| run_action(e, x)),
        Action::Command(cmd, None) => {
            println!("$ {cmd}");
            match std::process::Command::new("sh").arg("-c").arg(&**cmd).status() {
                Ok(s) if !s.success() => println!("(exit status: {s})"),
                Ok(_) => {}
                Err(err) => println!("failed to run: {err}"),
            }
        }
        Action::Command(cmd, Some(out)) => {
            println!("$ {cmd} > {out}");
            match std::process::Command::new("sh").arg("-c").arg(format!("exec 2>&1; {cmd}")).output() {
                Ok(o) => {
                    if let Err(err) = sw_core::files::write(std::path::Path::new(&**out), &o.stdout) {
                        println!("cannot write {out}: {err}");
                    }
                }
                Err(err) => println!("failed to run: {err}"),
            }
        }
        other => println!("`{other}` is an editing action; it only works in the GUI"),
    }
}

fn index_and_rest(rest: &str) -> Result<(usize, &str), String> {
    let rest = rest.trim_start();
    let (n, tail) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let n = n.parse::<usize>().map_err(|_| format!("expected a cell index, found `{n}`"))?;
    Ok((n, tail.trim()))
}

fn report_update(e: &mut Engine) {
    e.update();
    let s = &e.stats;
    println!(
        "updated: {} resolved, {} type checked, {} evaluated",
        s.resolved.len(),
        s.typechecked.len(),
        s.evaluated.len()
    );
    print_diagnostics(e);
}

fn cells_of(e: &Engine, cells: &[NodeId]) -> String {
    let mut v: Vec<usize> = cells.iter().filter_map(|c| e.cell_index(*c)).collect();
    v.sort();
    format!("{v:?}")
}

/// Executes one REPL line. Returns false to quit.
fn command(e: &mut Engine, line: &str) -> Result<bool, String> {
    let line = line.trim();
    if line.is_empty() {
        return Ok(true);
    }
    if !line.starts_with(':') {
        e.append(line).map_err(|err| err.to_string())?;
        report_update(e);
        return Ok(true);
    }
    let (cmd, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let rest = rest.trim();
    match cmd {
        ":quit" | ":q" => return Ok(false),
        ":help" | ":h" => println!("{REPL_HELP}"),
        ":list" | ":l" => {
            for (i, &cell) in e.items().iter().enumerate() {
                println!("{}", cell_line(e, i, cell));
            }
        }
        ":set" => {
            let (n, src) = index_and_rest(rest)?;
            e.set_item(n, src).map_err(|err| err.to_string())?;
            report_update(e);
        }
        ":insert" => {
            let (n, src) = index_and_rest(rest)?;
            e.insert_items(n, src).map_err(|err| err.to_string())?;
            report_update(e);
        }
        ":delete" => {
            let (n, _) = index_and_rest(rest)?;
            e.remove_item(n).map_err(|err| err.to_string())?;
            report_update(e);
        }
        ":undo" | ":redo" => {
            let done = if cmd == ":undo" { e.undo() } else { e.redo() };
            if !done {
                return Err(format!("nothing to {}", &cmd[1..]));
            }
            report_update(e);
        }
        ":render" | ":r" => {
            render(e);
        }
        ":stats" => {
            let s = &e.stats;
            println!("resolved:     {}", cells_of(e, &s.resolved));
            println!("type checked: {}", cells_of(e, &s.typechecked));
            println!("evaluated:    {}", cells_of(e, &s.evaluated));
            println!("macro expansions: {}", s.expansions);
        }
        ":expand" => {
            let (n, _) = index_and_rest(rest)?;
            let cell = *e.items().get(n).ok_or("no such cell")?;
            match e.elaborated(cell) {
                Some(x) => println!("{x}"),
                None => return Err("cell has no elaborated code".into()),
            }
        }
        ":key" => match e.document().key(rest).cloned() {
            Some(a) => run_action(e, &a),
            None => return Err(format!("no binding for key `{rest}`")),
        },
        ":click" => match e.document().button(rest).cloned() {
            Some(a) => run_action(e, &a),
            None => return Err(format!("no button `{rest}`")),
        },
        ":source" => print!("{}", e.source()),
        ":save" => {
            if rest.is_empty() {
                return Err("usage: :save PATH".into());
            }
            std::fs::write(rest, e.source()).map_err(|err| err.to_string())?;
            println!("saved to {rest}");
        }
        other => return Err(format!("unknown command `{other}` (try :help)")),
    }
    Ok(true)
}

fn repl(mut e: Engine) -> Result<bool, String> {
    let mut rl = DefaultEditor::new().map_err(|err| err.to_string())?;
    println!("The Software — :help for commands");
    print_diagnostics(&e);
    loop {
        match rl.readline("sw> ") {
            Ok(line) => {
                let _ = rl.add_history_entry(line.as_str());
                match command(&mut e, &line) {
                    Ok(true) => {}
                    Ok(false) => return Ok(true),
                    Err(err) => println!("error: {err}"),
                }
            }
            Err(ReadlineError::Interrupted | ReadlineError::Eof) => return Ok(true),
            Err(err) => return Err(err.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repl_commands_edit_the_document() {
        let mut e = Engine::new();
        assert!(command(&mut e, "let x = 1;").unwrap());
        assert!(command(&mut e, "x + 1").unwrap());
        assert_eq!(e.cell_value(e.items()[1]).unwrap().to_string(), "2");
        command(&mut e, ":set 0 let x = 41;").unwrap();
        assert_eq!(e.cell_value(e.items()[1]).unwrap().to_string(), "42");
        command(&mut e, ":undo").unwrap();
        assert_eq!(e.cell_value(e.items()[1]).unwrap().to_string(), "2");
        command(&mut e, ":delete 1").unwrap();
        assert_eq!(e.items().len(), 1);
        assert!(command(&mut e, ":bogus").is_err());
        assert!(!command(&mut e, ":quit").unwrap());
    }
}
