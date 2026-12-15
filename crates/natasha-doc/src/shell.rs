//! Running blocks of shell: a block of code whose language is a shell
//! (`sh`, `bash`, `zsh`…) is run by it, in its document's tangle directory
//! (see `tangle::dir`), and what it prints goes, as it prints it, to a
//! document of its own, `shell/<time>` (tagged `read_only`): a link to the
//! block run (or the command run, see [`command_document`]), a block of
//! code holding its output, and, once it ends, a paragraph saying how.
//!
//! ```html
//! <a href="notes@12">notes@12</a>
//! <pre>
//! ls: cannot access 'x': No such file or directory
//! </pre>
//! exit status 2
//! ```
//!
//! It runs as Emacs runs its `async-shell-command`s: in a pseudo-terminal of
//! its own, which echoes nothing (what is typed to it is in the document
//! already) and says it is `dumb` (`TERM=dumb`: no colors, no cursor moved),
//! with no pager (`PAGER=cat`). What it reads is what is sent to it (see
//! [`Running::send`]), a line at a time; it can be interrupted, and told
//! its input ended, as `Ctrl+C` and `Ctrl+D` would on a terminal. What it
//! prints comes without escape sequences, a line break each `\r\n` (see
//! [`Filter`]).
//!
//! Blocks of shell tagged `task` (see `tags::TASK`) are *tasks*, listed to
//! run by name (see [`tasks`]).

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

use crate::document::Document;
use crate::markup::Markup;
use crate::text::{At, RichText, Shift};
use crate::{docs, format, semantics, tags, tangle};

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
    /// It printed text (to its output or its errors), without escape
    /// sequences; a `\r` alone goes back to the start of the line (see
    /// [`Filter`]).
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

/// A block of shell running, in a pseudo-terminal and a session of its own
/// (its process leads its group): what it does comes as [`Event`]s, what it
/// reads is sent to it. Dropped before it ends, it is ended (its group is
/// sent `SIGTERM`).
pub struct Running {
    events: Receiver<Event>,
    /// What is written to its terminal, as typed to it.
    input: Sender<Vec<u8>>,
    /// Its terminal's characters interrupting it and ending its input
    /// (`^C`, `^D`).
    intr: u8,
    eof: u8,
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

    /// Sends text to what it reads, as typed to its terminal: it reads a
    /// line once its line break is sent.
    pub fn send(&self, text: &str) {
        let _ = self.input.send(text.as_bytes().to_vec());
    }

    /// Interrupts it, as `Ctrl+C` does on a terminal: what runs in it is
    /// sent `SIGINT`.
    pub fn interrupt(&self) {
        let _ = self.input.send(vec![self.intr]);
    }

    /// Ends what it reads, as `Ctrl+D` does at the start of a line of a
    /// terminal (after text not ended by a line break, that text is read,
    /// and it takes another).
    pub fn eof(&self) {
        let _ = self.input.send(vec![self.eof]);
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

/// Where a [`Filter`] is in what is printed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Escape {
    /// In text.
    #[default]
    None,
    /// After `ESC`.
    Start,
    /// After `ESC` and a character taking one more (`ESC ( B`).
    One,
    /// In a control sequence (`ESC [ 1 ; 31 m`), until its final character.
    Csi,
    /// In an operating system command (`ESC ] 0 ; title BEL`), until `BEL`
    /// or `ESC \`.
    Osc,
    /// In one, after `ESC`.
    OscEsc,
}

/// What a terminal shows of what is printed to it, as text: escape
/// sequences (colors, cursor moved, titles) left out, `\r\n` a line break,
/// a `\r` alone kept (it goes back to the start of the line: what comes
/// after it on the line replaces what was there), tabs and line breaks
/// kept, other control characters (a bell, a backspace) left out. It reads
/// text as it comes, pieces of a sequence cut in two too.
#[derive(Clone, Debug, Default)]
pub struct Filter {
    escape: Escape,
    /// A `\r` read last: a line break when `\n` comes next.
    cr: bool,
}

impl Filter {
    /// What a terminal shows of `s`, read after what was read before; at
    /// the end (`eof`), a `\r` read last goes, nothing coming after it.
    pub fn text(&mut self, s: &str, eof: bool) -> String {
        let mut out = String::new();
        for c in s.chars() {
            // In an escape sequence, its characters go.
            if self.escape != Escape::None {
                self.escape = match (self.escape, c) {
                    (Escape::Start, '[') => Escape::Csi,
                    (Escape::Start, ']') => Escape::Osc,
                    (Escape::Start, '(' | ')' | '*' | '+' | '#' | '%') => Escape::One,
                    (Escape::Csi, '\u{1b}') => Escape::Start,
                    (Escape::Csi, '\u{40}'..='\u{7e}') | (Escape::Osc, '\u{7}') | (Escape::OscEsc, '\\') => Escape::None,
                    (Escape::Csi, _) => Escape::Csi,
                    (Escape::Osc, '\u{1b}') => Escape::OscEsc,
                    (Escape::Osc | Escape::OscEsc, _) => Escape::Osc,
                    _ => Escape::None,
                };
                continue;
            }
            if std::mem::take(&mut self.cr) && c != '\n' {
                out.push('\r');
            }
            match c {
                '\u{1b}' => self.escape = Escape::Start,
                '\r' => self.cr = true,
                '\n' | '\t' => out.push(c),
                c if c.is_control() => {}
                c => out.push(c),
            }
        }
        if eof {
            self.cr = false;
        }
        out
    }
}

/// A pseudo-terminal (its main side and the side a program runs in) that
/// echoes nothing and ends lines with `\n` alone, 80 columns wide; and its
/// characters interrupting and ending input.
fn pseudo_terminal() -> std::io::Result<(OwnedFd, OwnedFd, u8, u8)> {
    let last = std::io::Error::last_os_error;
    let (mut main, mut side) = (-1, -1);
    let size = libc::winsize { ws_row: 24, ws_col: 80, ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: openpty(3) opens two descriptors and writes them where told.
    if unsafe { libc::openpty(&mut main, &mut side, std::ptr::null_mut(), std::ptr::null(), &size) } != 0 {
        return Err(last());
    }
    // SAFETY: both are open, and only ours.
    let (main, side) = unsafe { (OwnedFd::from_raw_fd(main), OwnedFd::from_raw_fd(side)) };
    for fd in [&main, &side] {
        // SAFETY: fcntl(2) on a descriptor of ours: what is run does not
        // keep them (but as its standard input, output and errors).
        if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
            return Err(last());
        }
    }
    // SAFETY: termios is plain data, filled by tcgetattr(3).
    let mut t: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: tcgetattr(3) and tcsetattr(3) on the terminal just opened.
    unsafe {
        if libc::tcgetattr(side.as_raw_fd(), &mut t) != 0 {
            return Err(last());
        }
        t.c_lflag &= !(libc::ECHO | libc::ECHONL);
        t.c_oflag &= !libc::ONLCR;
        if libc::tcsetattr(side.as_raw_fd(), libc::TCSANOW, &t) != 0 {
            return Err(last());
        }
    }
    Ok((main, side, t.c_cc[libc::VINTR], t.c_cc[libc::VEOF]))
}

/// Starts running a script by a shell (`sh -c <script>`) in a directory, in
/// a pseudo-terminal of its own (see the module's documentation): what it
/// prints (its output and its errors, as one) and how it ends come as it
/// goes, what it reads is sent to it.
pub fn spawn(shell: &str, script: &str, dir: &Path) -> Result<Running, String> {
    let cannot = |e: std::io::Error| format!("cannot run {shell} in {}: {e}", dir.display());
    let (main, side, intr, eof) = pseudo_terminal().map_err(cannot)?;
    let mut child = {
        let mut cmd = Command::new(shell);
        cmd.arg("-c").arg(script).current_dir(dir).env("TERM", "dumb").env("PAGER", "cat");
        cmd.stdin(Stdio::from(side.try_clone().map_err(cannot)?));
        cmd.stdout(Stdio::from(side.try_clone().map_err(cannot)?));
        cmd.stderr(Stdio::from(side));
        // SAFETY: only async-signal-safe calls, between fork and exec: the
        // script leads a session of its own, whose terminal is its own; and,
        // as a terminal starts its shell, it takes signals as by default,
        // whatever Natasha was started ignoring or blocking (`nohup`, `&`:
        // `SIGINT`, `SIGHUP`), so that `interrupt` interrupts it.
        unsafe {
            cmd.pre_exec(|| {
                for sig in [libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM, libc::SIGTSTP, libc::SIGTTIN, libc::SIGTTOU, libc::SIGPIPE] {
                    libc::signal(sig, libc::SIG_DFL);
                }
                let mut none: libc::sigset_t = std::mem::zeroed();
                libc::sigemptyset(&mut none);
                libc::sigprocmask(libc::SIG_SETMASK, &none, std::ptr::null_mut());
                if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        // The command, holding the side of the terminal it runs in, goes:
        // the main side reads to its end when the script ends.
        cmd.spawn().map_err(cannot)?
    };
    let mut reader = File::from(main.try_clone().map_err(cannot)?);
    let mut writer = File::from(main);
    let (input, typed) = mpsc::channel::<Vec<u8>>();
    // Written apart: a script not reading does not hold the window up.
    std::thread::spawn(move || {
        for bytes in typed {
            if writer.write_all(&bytes).is_err() {
                break;
            }
        }
    });
    let (send, events) = mpsc::channel();
    let ended = Arc::new(AtomicBool::new(false));
    let pid = child.id();
    let done = ended.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        let mut pending = vec![];
        let mut filter = Filter::default();
        loop {
            // Once nothing has the terminal open but this side, it reads
            // an error (EIO): the end.
            let n = match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            pending.extend_from_slice(&buf[..n]);
            let text = filter.text(&decode(&mut pending, false), false);
            if !text.is_empty() {
                let _ = send.send(Event::Output(text));
            }
        }
        let text = filter.text(&decode(&mut pending, true), true);
        if !text.is_empty() {
            let _ = send.send(Event::Output(text));
        }
        let status = child.wait().ok().and_then(|s| s.code());
        done.store(true, Ordering::SeqCst);
        let _ = send.send(Event::Ended(status));
    });
    Ok(Running { events, input, intr, eof, pid, ended })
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
    output_document(&format!("<a href=\"{}\">{}</a>", format::escape_attr(link), format::escape(link)))
}

/// The document of the output of a shell command run (rather than a block),
/// before it prints anything: as [`document`], but the command, as code, in
/// place of the link.
pub fn command_document(command: &str) -> Document {
    output_document(&format!("<code>{}</code>", format::escape(command.trim())))
}

/// The document of an output, its first line (markup) saying what runs.
fn output_document(first: &str) -> Document {
    let src = format!("{first}\n<pre>\n\n</pre>\n");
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
/// end, when it has none). The line break it printed last ends its last
/// line: the empty line after it, where what it read was typed, goes.
pub fn write_ending(t: &mut RichText, status: Option<i32>) -> Shift {
    let mut shifts = vec![];
    if let Some(at) = output_at(t) {
        let end = at.offset;
        if end > 0 && t.line_start(end) == end && t.line_kind(end - 1) == t.line_kind(end) {
            shifts.push(t.delete(At::new(end - 1, 0), end));
        }
    }
    let end = output_at(t).map_or(t.text.len(), |at| at.offset);
    shifts.push(t.line_after(end));
    shifts.push(t.insert(At::new(end + 1, 0), &ending(status)).1);
    Shift::Seq(shifts)
}

/// A task: a block of shell tagged `task` (see `tags::TASK`), listed by
/// name to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    /// What it is called: the title right before it (blank lines between
    /// them aside), or else its first line that is not blank.
    pub name: String,
    /// Its first line (from 1), and where it starts in the text.
    pub line: usize,
    pub offset: usize,
    /// The shell running it (its language, or the document's).
    pub lang: String,
    pub text: String,
}

/// The tasks of a document, in order: its blocks tagged `task` whose
/// language (or, naming none, the document's) is a shell.
pub fn tasks(doc: &Document) -> Vec<Task> {
    let t = &doc.text;
    let headings = semantics::outline(t);
    semantics::code_blocks(t)
        .into_iter()
        .filter(|b| tags::has(&b.tags, tags::TASK))
        .filter_map(|b| {
            let (lang, _) = tangle::effective(&doc.meta, &b.lang, &b.tangle);
            if !is_shell(&lang) {
                return None;
            }
            let first = || b.text.lines().map(str::trim).find(|l| !l.is_empty()).map(str::to_string);
            let name = title_before(t, &headings, b.offset).or_else(first).unwrap_or_else(|| format!("line {}", b.line));
            Some(Task { name, line: b.line, offset: b.offset, lang, text: b.text })
        })
        .collect()
}

/// The text of the title right before the line starting at `offset`, blank
/// lines between them aside.
fn title_before(t: &RichText, headings: &[semantics::Heading], mut offset: usize) -> Option<String> {
    while offset > 0 {
        let start = t.line_start(offset - 1);
        let heading = matches!(t.line_kind(start), Some(Markup::Heading(..)));
        if !heading && t.text[start..offset - 1].trim().is_empty() {
            offset = start;
            continue;
        }
        let h = headings.iter().find(|h| h.offset == start)?;
        return Some(h.text.trim().to_string()).filter(|n| !n.is_empty());
    }
    None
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

    /// What a script running prints until it ends, and how it ends.
    fn rest(running: &Running) -> (String, Option<i32>) {
        let mut text = String::new();
        while let Some(e) = running.next() {
            match e {
                Event::Output(s) => text.push_str(&s),
                Event::Ended(status) => return (text, status),
            }
        }
        panic!("it ended without saying how: {text}");
    }

    /// Waits for a script running to print `want`: what it printed.
    fn until(running: &Running, want: &str) -> String {
        let mut text = String::new();
        while !text.contains(want) {
            match running.next() {
                Some(Event::Output(s)) => text.push_str(&s),
                e => panic!("it never printed {want}: {text} ({e:?})"),
            }
        }
        text
    }

    #[test]
    fn scripts_run_in_a_dumb_terminal() {
        let dir = std::env::temp_dir();
        let out = run("sh", "[ -t 0 ] && [ -t 1 ] && [ -t 2 ] && echo tty; echo $TERM $PAGER; tput cols", &dir).unwrap();
        assert_eq!(out.text, "tty\ndumb cat\n80");
    }

    #[test]
    fn what_scripts_read_is_sent_to_them() {
        let running = spawn("sh", "printf 'name? '; read x; echo \"got $x\"", &std::env::temp_dir()).unwrap();
        assert_eq!(until(&running, "name? "), "name? ");
        running.send("Bob\n");
        // Not echoed: what was typed shows where it was typed.
        assert_eq!(rest(&running), ("got Bob\n".into(), Some(0)));
    }

    #[test]
    fn scripts_are_interrupted_and_their_input_ended() {
        let running = spawn("sh", "echo ready; sleep 10", &std::env::temp_dir()).unwrap();
        until(&running, "ready");
        let start = std::time::Instant::now();
        running.interrupt();
        assert_eq!(rest(&running), (String::new(), None));
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
        let running = spawn("sh", "cat; echo done", &std::env::temp_dir()).unwrap();
        running.send("a\n");
        running.eof();
        assert_eq!(rest(&running), ("a\ndone\n".into(), Some(0)));
    }

    #[test]
    fn terminals_show_text() {
        let mut f = Filter::default();
        assert_eq!(f.text("\u{1b}[1;31mred\u{1b}[0m \u{1b}]0;title\u{7}a\u{1b}]2;t\u{1b}\\b\u{1b}(Bc\u{1b}=d", false), "red abcd");
        // Bells and backspaces go, tabs stay.
        assert_eq!(f.text("a\u{7}b\u{8}c\td", false), "abc\td");
        // Sequences and \r\n cut in two; a \r alone stays.
        assert_eq!(f.text("a\u{1b}[3", false), "a");
        assert_eq!(f.text("1mb\r", false), "b");
        assert_eq!(f.text("\nc\r", false), "\nc");
        assert_eq!(f.text("d\r\n", false), "\rd\n");
        // At the end, nothing comes after a \r.
        assert_eq!(f.text("e\r", true), "e");
        // Printed so, it comes so.
        let out = run("sh", "printf 'one\\r\\ntwo\\rTWO\\n\\033[32mthree\\033[m\\n'", &std::env::temp_dir()).unwrap();
        assert_eq!(out.text, "one\ntwo\rTWO\nthree");
    }

    #[test]
    fn tasks_are_named_by_the_title_before_them() {
        let src = "<meta lang=\"sh\"/>\n<h2>Build</h2>\n<pre tags=\"task\">\ncargo build\n</pre>\n<h2>Test</h2>\n\n<pre lang=\"bash\" tags=\"raw task\">\ncargo test\n</pre>\nNot a title\n<pre tags=\"task\">\n\n  make install\n</pre>\n<pre>\nls\n</pre>\n<pre lang=\"rust\" tags=\"task\">\nfn main() {}\n</pre>\n";
        let doc = Document::parse(src).unwrap();
        let found: Vec<(String, usize, String, String)> = tasks(&doc).into_iter().map(|t| (t.name, t.line, t.lang, t.text)).collect();
        let want = [("Build", 2, "sh", "cargo build"), ("Test", 5, "bash", "cargo test"), ("make install", 7, "sh", "\n  make install")];
        assert_eq!(found, want.map(|(n, l, g, t)| (n.to_string(), l, g.to_string(), t.to_string())));
        assert_eq!(&doc.text.text[tasks(&doc)[1].offset..][..10], "cargo test");
    }

    #[test]
    fn outputs_of_commands_are_documents() {
        let mut doc = command_document(" ls -l <x> ");
        assert!(doc.read_only());
        assert!(doc.body().starts_with("<code>ls -l &lt;x&gt;</code>\n<pre>\n"), "{}", doc.body());
        // The line break printed last ends the last line: none is left empty.
        let at = output_at(&doc.text).unwrap();
        doc.text.insert(at, "one\n");
        write_ending(&mut doc.text, Some(0));
        assert!(doc.body().ends_with("<pre>\none\n</pre>\nexit status 0"), "{}", doc.body());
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
