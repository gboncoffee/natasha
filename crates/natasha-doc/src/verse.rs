//! Scansion of verses: the lines of a verse split in poetic syllables, some
//! of them stressed, and how many syllables a line has up to its last
//! stressed one (its meter).
//!
//! Scansion is text, in the lines of a verse: [`SEPARATOR`] separates two
//! syllables, and [`STRESS`] at the start of a syllable makes it stressed.
//! Spaces do not separate syllables (`e os` is one):
//! `ˈAs‧ˈ ar‧mas‧ˈ e os‧ ba‧ˈrões‧ as‧si‧na‧ˈla‧dos` has 10 syllables up to
//! its last stressed one. A verse is scanned when a line of it is.

use crate::Markup;
use crate::text::{At, RichText, Shift};

/// Separates two syllables of a line of a verse (HYPHENATION POINT).
pub const SEPARATOR: char = '\u{2027}';

/// Makes the syllable it starts stressed (MODIFIER LETTER VERTICAL LINE).
pub const STRESS: char = '\u{02C8}';

/// A syllable of a line: bytes `start..end` of the text, without the
/// separators around it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Syllable {
    pub start: usize,
    pub end: usize,
    pub stressed: bool,
}

/// The syllables of bytes `from..to` of a text (a line): what is between
/// its separators, empty ones too.
pub fn syllables(text: &str, from: usize, to: usize) -> Vec<Syllable> {
    let syllable = |start: usize, end: usize| Syllable { start, end, stressed: text[start..end].contains(STRESS) };
    let mut out = vec![];
    let mut start = from;
    for (i, _) in text[from..to].match_indices(SEPARATOR) {
        out.push(syllable(start, from + i));
        start = from + i + SEPARATOR.len_utf8();
    }
    out.push(syllable(start, to));
    out
}

/// Whether a line is scanned: it separates syllables or stresses one.
pub fn is_scanned(line: &str) -> bool {
    line.contains([SEPARATOR, STRESS])
}

/// How many syllables a line has up to its last stressed one (all of them
/// when none is stressed); `None` when the line is not scanned.
pub fn count(line: &str) -> Option<usize> {
    if !is_scanned(line) {
        return None;
    }
    let all = syllables(line, 0, line.len());
    Some(all.iter().rposition(|s| s.stressed).map_or(all.len(), |i| i + 1))
}

/// Whether the verse holding an offset is scanned: a line of it is.
pub fn in_scanned_verse(t: &RichText, offset: usize) -> bool {
    // The lines of the same verse (in a quote, or not).
    let Some(kind) = t.line_kind(offset).filter(|k| k.is_verse()) else { return false };
    let verse = |o: usize| t.line_kind(o) == Some(kind);
    let mut start = t.line_start(offset);
    while start > 0 && verse(start - 1) {
        start = t.line_start(start - 1);
    }
    loop {
        let end = t.line_end(start);
        if is_scanned(&t.text[start..end]) {
            return true;
        }
        if end >= t.text.len() || !verse(end + 1) {
            return false;
        }
        start = end + 1;
    }
}

/// Whether a space typed at an offset breaks the syllable there: the verse
/// is scanned, the syllable has more than spaces before the offset, and it
/// does not end there with a separator already.
pub fn breaks_at(t: &RichText, offset: usize) -> bool {
    let (start, _) = syllable_at(t, offset);
    t.text[start..offset].chars().any(|c| c != ' ' && c != STRESS)
        && !t.text[offset..].starts_with(SEPARATOR)
        && in_scanned_verse(t, offset)
}

/// The syllable holding an offset: `start..end`. On a separator, the
/// syllable before it ends there and the one after it starts there.
pub fn syllable_at(t: &RichText, offset: usize) -> (usize, usize) {
    let (ls, le) = (t.line_start(offset), t.line_end(offset));
    let start = t.text[ls..offset].rfind(SEPARATOR).map_or(ls, |k| ls + k + SEPARATOR.len_utf8());
    let end = t.text[offset..le].find(SEPARATOR).map_or(le, |k| offset + k);
    (start, end)
}

/// Where the syllable before an offset of a verse starts: its own, when
/// the offset is inside it; else the one before it, on the line before at
/// the start of a line. `None` at the start of the verse, or out of one.
pub fn prev_syllable(t: &RichText, offset: usize) -> Option<usize> {
    // The lines of the same verse (in a quote, or not).
    let Some(kind) = t.line_kind(offset).filter(|k| k.is_verse()) else { return None };
    let verse = |o: usize| t.line_kind(o) == Some(kind);
    let (start, _) = syllable_at(t, offset);
    if start < offset {
        return Some(start);
    }
    let ls = t.line_start(offset);
    if start > ls {
        return Some(syllable_at(t, start - SEPARATOR.len_utf8()).0);
    }
    (ls > 0 && verse(ls - 1)).then(|| syllable_at(t, ls - 1).0)
}

/// Where the syllable after an offset of a verse starts: past the next
/// separator, or at the start of the next line of the verse; at the end of
/// the verse, its end. `None` there, or out of a verse.
pub fn next_syllable(t: &RichText, offset: usize) -> Option<usize> {
    // The lines of the same verse (in a quote, or not).
    let Some(kind) = t.line_kind(offset).filter(|k| k.is_verse()) else { return None };
    let verse = |o: usize| t.line_kind(o) == Some(kind);
    let (_, end) = syllable_at(t, offset);
    let le = t.line_end(offset);
    if end < le {
        return Some(end + SEPARATOR.len_utf8());
    }
    if le < t.text.len() && verse(le + 1) {
        return Some(le + 1);
    }
    (le > offset).then_some(le)
}

/// The separator before the syllable holding an offset of a verse (its
/// start), when it is not the first of its line.
pub fn separator_before(t: &RichText, offset: usize) -> Option<usize> {
    if !t.line_kind(offset).is_some_and(Markup::is_verse) {
        return None;
    }
    let (start, _) = syllable_at(t, offset);
    (start > t.line_start(offset)).then(|| start - SEPARATOR.len_utf8())
}

/// Where a stress goes at the start of a syllable: after the markers of the
/// spans ending there, before those starting there.
fn stress_place(t: &RichText, start: usize) -> At {
    let closers = t.boundaries(start).iter().take_while(|k| !k.open).count();
    At::new(start, closers as u8)
}

/// Stresses the syllable holding an offset, or unstresses it when it is.
pub fn toggle_stress(t: &mut RichText, offset: usize) -> Shift {
    let (start, _) = syllable_at(t, offset);
    if t.text[start..].starts_with(STRESS) {
        let at = stress_place(t, start);
        return t.delete(at, start + STRESS.len_utf8());
    }
    let at = stress_place(t, start);
    t.insert(at, &STRESS.to_string()).1
}

/// Puts every stress of the verses at the start of its syllable, one per
/// syllable: a stress typed or joined elsewhere in a syllable stresses it.
/// `Shift::None` when every stress already is.
pub fn settle(t: &mut RichText) -> Shift {
    if !t.text.contains(STRESS) {
        return Shift::None;
    }
    let mut lines: Vec<(usize, usize)> = t.marks.iter().filter(|m| m.kind.is_verse()).map(|m| (m.start, m.end)).collect();
    lines.sort_unstable();
    let mut shifts = vec![];
    // From the end, so that the edits leave the places before them as they are.
    for &(from, to) in lines.iter().rev() {
        for s in syllables(&t.text, from, to).into_iter().rev() {
            let stresses: Vec<usize> = t.text[s.start..s.end].match_indices(STRESS).map(|(k, _)| s.start + k).collect();
            if stresses.is_empty() || stresses == [s.start] {
                continue;
            }
            for &k in stresses.iter().rev() {
                shifts.push(t.delete(At::new(k, 0), k + STRESS.len_utf8()));
            }
            let at = stress_place(t, s.start);
            shifts.push(t.insert(at, &STRESS.to_string()).1);
        }
    }
    if shifts.is_empty() {
        Shift::None
    } else {
        Shift::Seq(shifts)
    }
}

/// A line without its scansion: as it is read.
pub fn plain(s: &str) -> String {
    s.chars().filter(|&c| c != SEPARATOR && c != STRESS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::Mark;

    const CAMOES: &str = "ˈAs‧ˈ ar‧mas‧ˈ e os‧ ba‧ˈrões‧ as‧si‧na‧ˈla‧dos";

    fn verse(text: &str) -> RichText {
        let mut t = RichText::plain(text);
        let lines: Vec<(usize, usize)> = t.lines().collect();
        t.marks = lines.into_iter().map(|(s, e)| Mark::span(s, e, Markup::Verse { quote: false })).collect();
        t
    }

    #[test]
    fn lines_count_their_syllables_up_to_the_last_stressed_one() {
        assert_eq!(syllables(CAMOES, 0, CAMOES.len()).len(), 11);
        assert_eq!(count(CAMOES), Some(10));
        // Without a stress, all of them; empty ones count too.
        assert_eq!(count("a‧b‧c"), Some(3));
        assert_eq!(count("ˈAs‧"), Some(1));
        assert_eq!(count("As‧"), Some(2));
        assert_eq!(count("ˈSol"), Some(1));
        // A line not scanned has no count.
        assert_eq!(count("As armas"), None);
        assert_eq!(count(""), None);
    }

    #[test]
    fn a_syllable_is_between_separators() {
        let t = verse("ab‧cd\nef");
        assert_eq!(syllable_at(&t, 0), (0, 2));
        assert_eq!(syllable_at(&t, 2), (0, 2));
        assert_eq!(syllable_at(&t, 5), (5, 7));
        assert_eq!(syllable_at(&t, 7), (5, 7));
        assert_eq!(syllable_at(&t, 9), (8, 10));
    }

    #[test]
    fn stresses_toggle_at_the_start_of_their_syllable() {
        let mut t = verse("ab‧cd");
        let sh = toggle_stress(&mut t, 7);
        assert_eq!(t.text, "ab‧ˈcd");
        // A place at the start of the syllable goes after the stress.
        assert_eq!(sh.map(At::new(5, 0)), At::new(7, 0));
        toggle_stress(&mut t, 9);
        assert_eq!(t.text, "ab‧cd");
        // After the span ending there, before the one starting there.
        let mut t = verse("ab‧cd");
        t.marks.push(Mark::span(0, 5, Markup::Bold));
        t.marks.push(Mark::span(5, 7, Markup::Italic));
        toggle_stress(&mut t, 6);
        assert_eq!(t.text, "ab‧ˈcd");
        assert!(t.marks.contains(&Mark::span(0, 5, Markup::Bold)));
        assert!(t.marks.contains(&Mark::span(7, 9, Markup::Italic)));
    }

    #[test]
    fn stresses_settle_at_the_start_of_their_syllable() {
        // Typed before it, joined from the next syllable, twice in one.
        let mut t = verse("‧xˈar\nAsˈ ar\nˈaˈb");
        let sh = settle(&mut t);
        assert_eq!(t.text, "‧ˈxar\nˈAs ar\nˈab");
        // A place right after what was typed stays there.
        assert_eq!(sh.map(At::new(4, 0)), At::new(6, 0));
        // Only verses: elsewhere, it is a character like any other.
        let mut t = RichText::plain("aˈb");
        settle(&mut t);
        assert_eq!(t.text, "aˈb");
        let mut t = verse(CAMOES);
        assert_eq!(settle(&mut t), Shift::None);
    }

    #[test]
    fn syllables_follow_one_another_through_the_verse() {
        // ab‧cd / ef, then a line that is not of the verse: a 0, ‧ 2, c 5,
        // \n 7, e 8, \n 10, x 11.
        let mut t = verse("ab‧cd\nef\nx");
        t.marks.pop();
        assert_eq!(prev_syllable(&t, 6), Some(5));
        assert_eq!(prev_syllable(&t, 5), Some(0));
        assert_eq!(prev_syllable(&t, 8), Some(5));
        assert_eq!(prev_syllable(&t, 0), None);
        assert_eq!(next_syllable(&t, 0), Some(5));
        assert_eq!(next_syllable(&t, 2), Some(5));
        assert_eq!(next_syllable(&t, 5), Some(8));
        assert_eq!(next_syllable(&t, 8), Some(10));
        assert_eq!(next_syllable(&t, 10), None);
        assert_eq!((prev_syllable(&t, 11), next_syllable(&t, 11)), (None, None));
        assert_eq!(separator_before(&t, 6), Some(2));
        assert_eq!(separator_before(&t, 2), None);
        assert_eq!(separator_before(&t, 9), None);
    }

    #[test]
    fn spaces_break_syllables_of_scanned_verses() {
        // ab‧ cd ef: offsets 0 a, 2 ‧, 5 space, 6 c, 8 space, 9 e.
        let t = verse("ab‧ cd ef\ngh\n\n\nij");
        assert!(breaks_at(&t, 8));
        // Only spaces before it in its syllable, or a separator after it.
        assert!(!breaks_at(&t, 5));
        assert!(!breaks_at(&t, 6));
        assert!(!breaks_at(&t, 2));
        // Another line of the verse is scanned: this one is too.
        assert!(breaks_at(&t, 13));
        let t = verse("ab cd\nef");
        assert!(!breaks_at(&t, 2));
        // Separate verses: the scansion of one does not scan the other.
        let mut t = verse("a‧b\nx\ncd");
        t.marks.remove(1);
        assert!(!breaks_at(&t, 9));
        assert!(breaks_at(&t, 5));
    }

    #[test]
    fn plain_lines_have_no_scansion() {
        assert_eq!(plain(CAMOES), "As armas e os barões assinalados");
    }
}
