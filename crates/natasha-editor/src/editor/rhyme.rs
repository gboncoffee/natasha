//! Rhymes of a word (see `natasha_doc::rhymes`): found apart from the
//! window, in the dictionary of `~/nat`, and shown in a new window, a
//! document of their own.

use std::thread::JoinHandle;

use natasha_doc::verse::{SEPARATOR, STRESS};
use natasha_doc::{Document, rhymes};

use super::{Editor, Pos};

/// The rhymes being found: of which word, and the markup of their
/// document (or why there is none).
pub(super) struct Rhyming {
    word: String,
    handle: JoinHandle<Result<String, String>>,
}

/// A character of a word: a letter, a hyphen in it, or the scansion of a
/// verse.
fn in_word(c: char) -> bool {
    // A stress is a letter to Unicode (a modifier letter).
    c.is_alphabetic() || c == '-' || c == SEPARATOR || c == '\''
}

/// A word without the scansion of a verse, nor what is not a letter at
/// its ends.
fn clean(s: &str) -> String {
    let s: String = s.chars().filter(|&c| c != SEPARATOR && c != STRESS).collect();
    s.trim_matches(|c: char| !c.is_alphabetic()).to_string()
}

/// The word of a line to rhyme with, at a place in it (byte offset): the
/// word the place is in or at the end of, else the last one before it.
pub(super) fn word_at(line: &str, at: usize) -> Option<String> {
    let mut start = at;
    while let Some(c) = line[..start].chars().next_back().filter(|&c| in_word(c)) {
        start -= c.len_utf8();
    }
    let mut end = at;
    while let Some(c) = line[end..].chars().next().filter(|&c| in_word(c)) {
        end += c.len_utf8();
    }
    let word = clean(&line[start..end]);
    if !word.is_empty() {
        return Some(word);
    }
    // The last word before it.
    line[..at].split(|c: char| !in_word(c)).map(clean).rfind(|w| !w.is_empty())
}

impl Editor {
    /// The word to rhyme with: the text of the main selection, else the
    /// word at the main cursor (or the last before it on its line).
    fn rhyme_word(&self) -> Option<String> {
        let s = *self.selections.get(self.primary)?;
        let (lo, hi) = self.ordered(s);
        let t = &self.doc.text.text;
        if let (Pos::Text(a), Pos::Text(b)) = (lo, hi)
            && a.offset < b.offset
        {
            let word = clean(&t[a.offset..b.offset]);
            return (!word.is_empty()).then_some(word);
        }
        let at = Editor::text_at(s.head)?.offset;
        let start = t[..at].rfind('\n').map_or(0, |i| i + 1);
        let end = t[at..].find('\n').map_or(t.len(), |i| at + i);
        word_at(&t[start..end], at - start)
    }

    /// Finds the rhymes of the word at the cursor apart from the window
    /// (see `poll_rhymes`).
    pub(super) fn rhymes(&mut self) -> bool {
        if self.rhyming.is_some() {
            self.status = "wait: rhymes are being found".into();
            return false;
        }
        let Some(word) = self.rhyme_word() else {
            self.status = "no word to rhyme with".into();
            return false;
        };
        let w = word.clone();
        let handle = std::thread::spawn(move || rhymes::rhymes(&w));
        self.status = format!("finding the rhymes of “{word}”\u{2026}");
        self.rhyming = Some(Rhyming { word, handle });
        true
    }

    /// Whether rhymes are being found for this window.
    pub(super) fn rhyming(&self) -> bool {
        self.rhyming.is_some()
    }

    /// Once the rhymes are found, shows them in a new window, a document
    /// without a name. Whether they were.
    pub(super) fn poll_rhymes(&mut self) -> bool {
        if !self.rhyming.as_ref().is_some_and(|r| r.handle.is_finished()) {
            return false;
        }
        let r = self.rhyming.take().expect("rhymes being found");
        let src = match r.handle.join() {
            Ok(Ok(src)) => src,
            Ok(Err(e)) => {
                self.status = e;
                return true;
            }
            Err(_) => {
                self.status = "finding rhymes failed".into();
                return true;
            }
        };
        let doc = match Document::parse(&src) {
            Ok(d) => d,
            Err(e) => {
                self.status = format!("cannot show the rhymes: {e}");
                return true;
            }
        };
        let mut out = Editor::new(doc, None);
        out.clipboard = self.clipboard.clone();
        out.refresh();
        out.set_saved(out.content());
        out.status = format!("the rhymes of “{}”", r.word);
        self.status = format!("the rhymes of “{}” are in a new window", r.word);
        self.windows.push(out);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::word_at;

    #[test]
    fn the_word_is_the_one_at_the_place_or_the_last_before_it() {
        let line = "As‧ˈ ar‧mas‧ e os‧ ba‧ˈrões,‧ as‧si‧na‧ˈla‧dos";
        let at = |s: &str| line.find(s).unwrap();
        assert_eq!(word_at(line, at("mas")).as_deref(), Some("armas"));
        assert_eq!(word_at(line, at(",")).as_deref(), Some("barões"));
        assert_eq!(word_at(line, at(",") + 1).as_deref(), Some("barões"));
        assert_eq!(word_at(line, line.len()).as_deref(), Some("assinalados"));
        assert_eq!(word_at(line, 0).as_deref(), Some("As"));
        assert_eq!(word_at("guarda-chuva!", 13).as_deref(), Some("guarda-chuva"));
        assert_eq!(word_at("  ", 1), None);
    }
}
