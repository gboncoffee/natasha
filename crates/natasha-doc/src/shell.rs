//! Running blocks of shell: a block of code whose language is a shell
//! (`sh`, `bash`, `zsh`…) is run by it, in its document's tangle directory
//! (see `tangle::dir`), and what it prints goes, as it prints it, to a
//! document of its own, `shell/<time>` (tagged `read_only`): a link to the
//! block run, a block of code holding its output, and, once it ends, a
//! paragraph saying how.
//!
//! ```html
//! <a href="notes@12">notes@12</a>
//! <pre>
//! ls: cannot access 'x': No such file or directory
//! </pre>
//! exit status 2
//! ```

use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};

use crate::document::Document;
use crate::markup::Markup;
use crate::text::{At, RichText, Shift};
use crate::{docs, format, tags};

/// The languages of blocks of code that are run, each by the program of
/// its name, as `<shell> -c <text>`.
pub const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh", "fish"];

/// Whether blocks of code in a language are run (see [`SHELLS`]).
pub fn is_shell(lang: &str) -> bool {
    SHELLS.contains(&lang.trim())
}

/// What a block of shell running does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// It printed text (to its output or its errors).
    Output(String),
    /// It ended, with its exit status (`None`: killed by a signal).
    Ended(Option<i32>),
}

/// How a block of shell ended: `exit status 0`, `killed by a signal`.
pub fn ending(status: Option<i32>) -> String {
    match status {
        Some(n) => format!("exit status {n}"),
        None => "killed by a signal".into(),
    }
}

/// A block of shell running, in a process group of its own: what it does
/// comes as [`Event`]s. Dropped before it ends, it is ended (its group
/// is sent `SIGTERM`).
pub struct Running {
    events: Receiver<Event>,
    /// Its process, which leads its group.
    pid: u32,
    ended: Arc<AtomicBool>,
}

impl Running {
    /// What it did since last asked, in order, without waiting.
    pub fn events(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }

    /// What it does next, waiting for it (`None`: it has ended).
    pub fn next(&self) -> Option<Event> {
        self.events.recv().ok()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if !self.ended.load(Ordering::SeqCst) {
            // SAFETY: kill(2) on the process group the block leads.
            unsafe { libc::kill(-(self.pid as libc::pid_t), libc::SIGTERM) };
        }
    }
}

/// The text of the bytes read so far, as far as they are whole characters
/// (all of them at the end: `eof`); bytes that are no UTF-8 read as `�`.
fn decode(pending: &mut Vec<u8>, eof: bool) -> String {
    let mut out = String::new();
    let mut rest: &[u8] = pending;
    loop {
        match std::str::from_utf8(rest) {
            Ok(s) => {
                out.push_str(s);
                rest = &[];
                break;
            }
            Err(e) => {
                let (good, bad) = rest.split_at(e.valid_up_to());
                out.push_str(std::str::from_utf8(good).unwrap_or_default());
                match e.error_len() {
                    Some(n) => {
                        out.push('\u{FFFD}');
                        rest = &bad[n..];
                    }
                    // A character cut in two: its end comes next.
                    None if !eof => {
                        rest = bad;
                        break;
                    }
                    None => {
                        out.push('\u{FFFD}');
                        rest = &[];
                        break;
                    }
                }
            }
        }
    }
    *pending = rest.to_vec();
    out
}

/// Starts running a script by a shell (`sh -c <script>`) in a directory,
/// nothing to read; what it prints (its output and its errors, as one) and
/// how it ends come as it goes.
pub fn spawn(shell: &str, script: &str, dir: &Path) -> Result<Running, String> {
    let cannot = |e: std::io::Error| format!("cannot run {shell} in {}: {e}", dir.display());
    let (mut reader, writer) = std::io::pipe().map_err(cannot)?;
    let mut child = {
        let mut cmd = Command::new(shell);
        cmd.arg("-c").arg(script).current_dir(dir).stdin(Stdio::null()).process_group(0);
        cmd.stdout(writer.try_clone().map_err(cannot)?).stderr(writer);
        // The command, holding the pipe's end to write, goes: the end to
        // read ends when the script does.
        cmd.spawn().map_err(cannot)?
    };
    let (send, events) = mpsc::channel();
    let ended = Arc::new(AtomicBool::new(false));
    let pid = child.id();
    let done = ended.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        let mut pending = vec![];
        loop {
            let n = match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            pending.extend_from_slice(&buf[..n]);
            let text = decode(&mut pending, false);
            if !text.is_empty() {
                let _ = send.send(Event::Output(text));
            }
        }
        let text = decode(&mut pending, true);
        if !text.is_empty() {
            let _ = send.send(Event::Output(text));
        }
        let status = child.wait().ok().and_then(|s| s.code());
        done.store(true, Ordering::SeqCst);
        let _ = send.send(Event::Ended(status));
    });
    Ok(Running { events, pid, ended })
}

/// What a block of shell printed, and how it ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    /// What it printed, its last line break left out.
    pub text: String,
    /// Its exit status (`None`: it was killed by a signal).
    pub status: Option<i32>,
}

/// Runs a script by a shell until it ends (see [`spawn`]).
pub fn run(shell: &str, script: &str, dir: &Path) -> Result<Output, String> {
    let running = spawn(shell, script, dir)?;
    let mut text = String::new();
    while let Some(e) = running.next() {
        match e {
            Event::Output(s) => text.push_str(&s),
            Event::Ended(status) => {
                if text.ends_with('\n') {
                    text.pop();
                }
                return Ok(Output { text, status });
            }
        }
    }
    Err(format!("{shell} ended without saying how"))
}

/// The document of the output of a block of shell, before it prints
/// anything, tagged `read_only`: a link to the block (`link`, a link
/// target: `notes@12`), then an empty block of code, where its output goes
/// (see [`output_at`]).
pub fn document(link: &str) -> Document {
    let src = format!("<a href=\"{}\">{}</a>\n<pre>\n\n</pre>\n", format::escape_attr(link), format::escape(link));
    let mut doc = Document::parse(&src).expect("the markup of the output of a block of shell reads");
    doc.set_meta("creation", &docs::now());
    doc.set_meta(tags::META, tags::READ_ONLY);
    doc
}

/// Where the output of a block of shell goes in its document: the end of
/// its first block of code (none, when it has none).
pub fn output_at(t: &RichText) -> Option<At> {
    let first = t.marks.iter().filter(|m| m.is_line()).find(|m| matches!(m.kind, Markup::Pre { .. }))?;
    let mut end = first.end;
    while end < t.text.len() && t.line_kind(end + 1) == Some(first.kind) {
        end = t.line_end(end + 1);
    }
    Some(At::new(end, 0))
}

/// Says how a block of shell ended (see [`ending`]) in its document: in a
/// paragraph right after its output (after its first block of code; at its
/// end, when it has none).
pub fn write_ending(t: &mut RichText, status: Option<i32>) -> Shift {
    let end = output_at(t).map_or(t.text.len(), |at| at.offset);
    let line = t.line_after(end);
    let (_, text) = t.insert(At::new(end + 1, 0), &ending(status));
    Shift::Seq(vec![line, text])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantics;

    #[test]
    fn scripts_print_and_end() {
        let dir = std::env::temp_dir();
        let out = run("sh", "echo out; echo err >&2; exit 3", &dir).unwrap();
        assert_eq!(out, Output { text: "out\nerr".into(), status: Some(3) });
        assert_eq!(ending(out.status), "exit status 3");
        let out = run("sh", "pwd", &dir).unwrap();
        assert_eq!(std::fs::canonicalize(&out.text).unwrap(), std::fs::canonicalize(&dir).unwrap());
        assert_eq!(ending(out.status), "exit status 0");
        let out = run("sh", "kill -9 $$", &dir).unwrap();
        assert_eq!(ending(out.status), "killed by a signal");
        assert!(run("sh", "true", &dir.join("no such directory")).err().unwrap().starts_with("cannot run sh in "));
        assert!(run("no-such-shell", "true", &dir).is_err());
        assert!(is_shell("bash") && is_shell(" sh ") && !is_shell("rust") && !is_shell(""));
    }

    #[test]
    fn output_comes_as_it_is_printed() {
        let running = spawn("sh", "echo one; sleep 0.3; echo two", &std::env::temp_dir()).unwrap();
        assert_eq!(running.next(), Some(Event::Output("one\n".into())));
        assert_eq!(running.next(), Some(Event::Output("two\n".into())));
        assert_eq!(running.next(), Some(Event::Ended(Some(0))));
        assert_eq!(running.next(), None);
    }

    #[test]
    fn dropped_it_ends() {
        let mark = std::env::temp_dir().join(format!("natasha-shell-dropped-{}", std::process::id()));
        let _ = std::fs::remove_file(&mark);
        let script = format!("sleep 0.5; touch '{}'", mark.display());
        let running = spawn("sh", &script, &std::env::temp_dir()).unwrap();
        drop(running);
        std::thread::sleep(std::time::Duration::from_millis(900));
        assert!(!mark.exists());
    }

    #[test]
    fn characters_cut_in_two_are_whole() {
        let mut pending = "aé".as_bytes().to_vec();
        let cut = pending.pop().unwrap();
        assert_eq!(decode(&mut pending, false), "a");
        pending.push(cut);
        assert_eq!(decode(&mut pending, false), "é");
        let mut pending = vec![b'x', 0xff, b'y', 0xc3];
        assert_eq!(decode(&mut pending, false), "x\u{FFFD}y");
        assert_eq!(decode(&mut pending, true), "\u{FFFD}");
        assert!(pending.is_empty());
    }

    #[test]
    fn outputs_are_documents() {
        let mut doc = document("~/x y/notes.nat@12");
        assert!(doc.meta("creation").is_some());
        assert!(doc.read_only());
        let links = semantics::links(&doc.text);
        assert_eq!((links.len(), links[0].target.as_str()), (1, "~/x y/notes.nat@12"));
        assert_eq!(semantics::code_blocks(&doc.text).len(), 1);
        // The output goes in the block, line by line.
        let at = output_at(&doc.text).unwrap();
        doc.text.insert(at, "a <b> & c\n\n</pre>");
        let at = output_at(&doc.text).unwrap();
        doc.text.insert(at, "\nmore");
        let blocks = semantics::code_blocks(&doc.text);
        assert_eq!((blocks.len(), blocks[0].text.as_str()), (1, "a <b> & c\n\n</pre>\nmore"));
        // How it ended, in a paragraph after it.
        write_ending(&mut doc.text, Some(1));
        assert_eq!(
            doc.body(),
            "<a href=\"~/x y/notes.nat@12\">~/x y/notes.nat@12</a>\n<pre>\na &lt;b&gt; & c\n\n&lt;/pre&gt;\nmore\n</pre>\nexit status 1"
        );
        // With text after the block, before it; without a block, at the end.
        let mut doc = document("notes@1");
        let at = doc.text.text.len();
        doc.text.line_after(at);
        doc.text.insert(At::new(at + 1, 0), "after");
        write_ending(&mut doc.text, None);
        assert!(doc.body().ends_with("<pre>\n\n</pre>\nkilled by a signal\nafter"), "{}", doc.body());
        let mut t = RichText::plain("text");
        write_ending(&mut t, Some(0));
        assert_eq!(t.text, "text\nexit status 0");
    }
}
