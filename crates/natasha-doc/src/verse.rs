//! Scansion of verses: the lines of a verse split in poetic syllables, some
//! of them stressed, and how many syllables a line has up to its last
//! stressed one (its meter).
//!
//! Scansion is text, in the lines of a verse: [`SEPARATOR`] separates two
//! syllables, and [`STRESS`] at the start of a syllable makes it stressed.
//! Spaces do not separate syllables (`e os` is one):
//! `ˈAs‧ˈ ar‧mas‧ˈ e os‧ ba‧ˈrões‧ as‧si‧na‧ˈla‧dos` has 10 syllables up to
//! its last stressed one. A verse is scanned when a line of it is.
//!
//! The editor scans the lines of verses as they are typed (see [`rescan`]
//! and `scansion`), keeping what was scanned by hand; [`scan_lines`] scans
//! them anew, in place of what they had.

use crate::Markup;
use crate::scansion::{self, Gap};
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

/// The lines of the verse holding an offset: from the start of its first
/// to the end of its last (in a quote, or not). `None` out of a verse.
pub fn verse_at(t: &RichText, offset: usize) -> Option<(usize, usize)> {
    let kind = t.line_kind(offset).filter(|k| k.is_verse())?;
    let verse = |o: usize| t.line_kind(o) == Some(kind);
    let mut start = t.line_start(offset);
    while start > 0 && verse(start - 1) {
        start = t.line_start(start - 1);
    }
    let mut end = t.line_end(offset);
    while end < t.text.len() && verse(end + 1) {
        end = t.line_end(end + 1);
    }
    Some((start, end))
}

/// A line of a text as it is scanned: its characters as read, what goes
/// before each of them and before its end, and the bytes of the text
/// holding that.
struct ScannedLine {
    plain: Vec<char>,
    gaps: Vec<Gap>,
    places: Vec<std::ops::Range<usize>>,
    /// It is a line of a verse.
    verse: bool,
    /// It has a separator or a stress.
    scanned: bool,
}

impl ScannedLine {
    fn read(t: &RichText, from: usize, to: usize) -> ScannedLine {
        let (mut plain, mut gaps, mut places) = (vec![], vec![], vec![]);
        let mut gap = Gap::default();
        let mut start = from;
        for (i, c) in t.text[from..to].char_indices() {
            match c {
                SEPARATOR => gap.separators = gap.separators.saturating_add(1),
                STRESS => gap.stress = true,
                _ => {
                    gaps.push(std::mem::take(&mut gap));
                    places.push(start..from + i);
                    plain.push(c);
                    start = from + i + c.len_utf8();
                }
            }
        }
        gaps.push(gap);
        places.push(start..to);
        let verse = t.line_kind(from).is_some_and(Markup::is_verse);
        let scanned = is_scanned(&t.text[from..to]);
        ScannedLine { plain, gaps, places, verse, scanned }
    }

    /// The automatic scansion of its text (see `scansion::scan`).
    fn auto(&self) -> Vec<Gap> {
        scansion::scan(&self.plain.iter().collect::<String>())
    }
}

/// The lines of bytes `from..=to` of a text (`to` in the last one).
fn read_lines(t: &RichText, from: usize, to: usize) -> Vec<ScannedLine> {
    let mut out = vec![];
    let mut start = t.line_start(from);
    loop {
        let end = t.line_end(start);
        out.push(ScannedLine::read(t, start, end));
        if end >= to || end >= t.text.len() {
            return out;
        }
        start = end + 1;
    }
}

/// How a gap is written: its separators, then its stress.
fn written(g: Gap) -> String {
    let mut s: String = std::iter::repeat_n(SEPARATOR, g.separators as usize).collect();
    if g.stress {
        s.push(STRESS);
    }
    s
}

/// Writes gaps of the lines of a text, `(line, gap, what)`, in order:
/// those not written so already.
fn rewrite(t: &mut RichText, lines: &[ScannedLine], wanted: &[(usize, usize, Gap)]) -> Shift {
    let mut shifts = vec![];
    // From the end, so that the edits leave the places before them as they are.
    for &(l, k, g) in wanted.iter().rev() {
        let place = lines[l].places[k].clone();
        let s = written(g);
        if t.text[place.clone()] == s {
            continue;
        }
        if !place.is_empty() {
            shifts.push(t.delete(At::new(place.start, 0), place.end));
        }
        if !s.is_empty() {
            let at = stress_place(t, place.start);
            shifts.push(t.insert(at, &s).1);
        }
    }
    if shifts.is_empty() { Shift::None } else { Shift::Seq(shifts) }
}

/// Scans the lines of the verses of bytes `from..=to` automatically (see
/// `scansion`), in place of whatever scansion they had.
pub fn scan_lines(t: &mut RichText, from: usize, to: usize) -> Shift {
    let lines = read_lines(t, from, to);
    let mut wanted = vec![];
    for (l, line) in lines.iter().enumerate().filter(|(_, l)| l.verse) {
        wanted.extend(line.auto().into_iter().enumerate().map(|(k, g)| (l, k, g)));
    }
    rewrite(t, &lines, &wanted)
}

/// After an edit of a text (`before` it), scans the lines of its verses
/// that the edit changed, as they are typed, keeping what was scanned by
/// hand.
///
/// What goes before each character (its separators, its stress) is decided
/// apart. Before a character typed, it is what the automatic scansion of
/// the line says (see `scansion`). Before a character that was there, it is
/// what the automatic scansion says now when, before the edit, it was what
/// the automatic scansion said then, and the edit did not change it; else
/// it was scanned by hand (now or before), and it stays. A line that had no
/// scansion at all, or was not of a verse, is scanned whole. `Shift::None`
/// when nothing changes.
pub fn rescan(before: &RichText, t: &mut RichText) -> Shift {
    if before.text == t.text {
        return Shift::None;
    }
    let (p, q) = common_affix(&before.text, &t.text);
    let old = read_lines(before, p, before.text.len() - q);
    let new = read_lines(t, p, t.text.len() - q);
    if !new.iter().any(|l| l.verse) {
        return Shift::None;
    }
    // The gaps of the lines, one after the other (a line break is a
    // character between two lines): `(line, gap)`.
    let flat = |lines: &[ScannedLine]| -> (Vec<char>, Vec<(usize, usize)>) {
        let mut chars = vec![];
        let mut gaps = vec![];
        for (l, line) in lines.iter().enumerate() {
            if l > 0 {
                chars.push('\n');
            }
            chars.extend(&line.plain);
            gaps.extend((0..=line.plain.len()).map(|k| (l, k)));
        }
        (chars, gaps)
    };
    let (old_chars, old_gaps) = flat(&old);
    let (new_chars, new_gaps) = flat(&new);
    let k1 = old_chars.iter().zip(&new_chars).take_while(|(a, b)| a == b).count();
    let room = old_chars.len().min(new_chars.len()) - k1;
    let k2 = old_chars.iter().rev().zip(new_chars.iter().rev()).take(room).take_while(|(a, b)| a == b).count();
    // The character there was where a character is: before or after what
    // the edit changed.
    let (n0, n1) = (old_chars.len(), new_chars.len());
    let was = |i: usize| {
        if i < k1 {
            Some(i)
        } else if i + k2 >= n1 {
            Some(i + n0 - n1)
        } else {
            None
        }
    };
    // The gap there was where a gap is: between the same two characters,
    // or at the start or the end of a line before the same character.
    let aligned = |f: usize| {
        let (l, k) = new_gaps[f];
        let left = if f == 0 { None } else { was(f - 1) };
        let right = if f == n1 { None } else { was(f) };
        match (left, right) {
            (Some(a), Some(b)) if b == a + 1 => Some(b),
            (_, Some(b)) if k == 0 && old_gaps[b].1 == 0 => Some(b),
            (Some(a), _) if k == new[l].plain.len() && old_gaps[a + 1].1 == old[old_gaps[a + 1].0].plain.len() => Some(a + 1),
            _ => None,
        }
    };
    // The lines with a character typed or taken away, or a line broken or
    // joined, in them; a line that had no scansion and was not edited
    // stays as it was (only the line next to one edited).
    let mut edited = vec![false; new.len()];
    let mut unscanned = vec![false; new.len()];
    for (f, &(l, _)) in new_gaps.iter().enumerate() {
        match aligned(f) {
            None => edited[l] = true,
            Some(g) => unscanned[l] |= !old[old_gaps[g].0].scanned || !old[old_gaps[g].0].verse,
        }
    }
    let old_auto: Vec<Option<Vec<Gap>>> = old.iter().map(|l| (l.verse && l.scanned).then(|| l.auto())).collect();
    let new_auto: Vec<Option<Vec<Gap>>> = new.iter().enumerate().map(|(l, line)| (line.verse && (edited[l] || !unscanned[l])).then(|| line.auto())).collect();
    let mut wanted = vec![];
    for (f, &(l, k)) in new_gaps.iter().enumerate() {
        let Some(auto) = &new_auto[l] else { continue };
        let now = new[l].gaps[k];
        let keep = aligned(f).is_some_and(|g| {
            let (ol, ok) = old_gaps[g];
            let was = old[ol].gaps[ok];
            let was_auto = old_auto[ol].as_ref().map_or(was, |a| a[ok]);
            now != was || was != was_auto
        });
        wanted.push((l, k, if keep { now } else { auto[k] }));
    }
    rewrite(t, &new, &wanted)
}

/// The lengths of what two texts have in common at their start and at
/// their end (bytes, whole characters, not overlapping).
fn common_affix(a: &str, b: &str) -> (usize, usize) {
    let p: usize = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum();
    let q: usize = a[p..].chars().rev().zip(b[p..].chars().rev()).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum();
    (p, q)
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

    /// Types a line at the end of a verse, a character at a time, scanning
    /// it as the editor does.
    fn type_in(t: &mut RichText, line: &str) {
        for c in line.chars() {
            let before = t.clone();
            let end = t.text.len();
            t.insert(At::new(end, 0), &c.to_string());
            rescan(&before, t);
            settle(t);
        }
    }

    /// Edits a verse with `f`, then scans it as the editor does.
    fn edit(t: &mut RichText, f: impl FnOnce(&mut RichText)) {
        let before = t.clone();
        f(t);
        rescan(&before, t);
        settle(t);
    }

    #[test]
    fn lines_are_scanned_as_they_are_typed() {
        let mut t = verse("");
        type_in(&mut t, "As armas e os barões assinalados");
        assert_eq!(t.text, scansion::render("As armas e os barões assinalados"));
        assert_eq!(count(&t.text), Some(11));
        // Lines after it too.
        let mut t = verse("");
        type_in(&mut t, "Que da ocidental\npraia Lusitana");
        assert_eq!(t.text, "Que‧ da‧ o‧ci‧den‧ˈtal\nˈprai‧a‧ Lu‧si‧ˈta‧na");
    }

    #[test]
    fn what_is_scanned_by_hand_stays() {
        // A separator typed (a dieresis: sa‧u‧da‧de) stays as the word goes on.
        let mut t = verse("");
        type_in(&mut t, "saudade");
        assert_eq!(t.text, "sau‧ˈda‧de");
        edit(&mut t, |t| {
            t.insert(At::new(2, 0), &SEPARATOR.to_string());
        });
        assert_eq!(t.text, "sa‧u‧ˈda‧de");
        type_in(&mut t, "s");
        assert_eq!(t.text, "sa‧u‧ˈda‧des");
        // A separator taken away (a syneresis: ain‧da) stays away.
        let mut t = verse("");
        type_in(&mut t, "Passaram ainda");
        assert_eq!(t.text, "Pas‧ˈsa‧ram‧ a‧ˈin‧da");
        let k = t.text.find("a‧ˈin").unwrap() + 1;
        edit(&mut t, |t| {
            t.delete(At::new(k, 0), k + SEPARATOR.len_utf8());
        });
        assert_eq!(t.text, "Pas‧ˈsa‧ram‧ˈ ain‧da");
        type_in(&mut t, " além");
        assert_eq!(t.text, "Pas‧ˈsa‧ram‧ˈ ain‧da‧ a‧ˈlém");
        // Words joined by hand (a synalepha) stay joined.
        let k = t.text.find("da‧ a").unwrap() + 2;
        edit(&mut t, |t| {
            t.delete(At::new(k, 0), k + SEPARATOR.len_utf8());
        });
        assert_eq!(t.text, "Pas‧ˈsa‧ram‧ˈ ain‧da a‧ˈlém");
        type_in(&mut t, " da");
        assert_eq!(t.text, "Pas‧ˈsa‧ram‧ˈ ain‧da a‧ˈlém‧ da");
        // A stress moved by hand stays where it was put.
        let mut t = verse("");
        type_in(&mut t, "Mais do que");
        assert_eq!(t.text, "ˈMais‧ do‧ que");
        edit(&mut t, |t| {
            toggle_stress(t, 0);
        });
        edit(&mut t, |t| {
            let k = t.text.find("que").unwrap();
            toggle_stress(t, k);
        });
        assert_eq!(t.text, "Mais‧ do‧ˈ que");
        type_in(&mut t, " prometia");
        assert_eq!(t.text, "Mais‧ do‧ˈ que‧ pro‧me‧ˈti‧a");
    }

    #[test]
    fn lines_without_scansion_are_scanned_whole_once_edited() {
        let mut t = verse("As armas\nfora");
        edit(&mut t, |t| {
            t.insert(At::new(8, 0), " e");
        });
        assert_eq!(t.text, "As‧ˈ ar‧mas‧ e\nfora");
        // Not a line next to one edited.
        let mut t = verse("x\nAs armas");
        edit(&mut t, |t| {
            t.insert(At::new(1, 0), "y");
        });
        assert_eq!(t.text, "ˈxy\nAs armas");
        // Only lines of verses: elsewhere, text is text.
        let mut t = RichText::plain("As armas");
        edit(&mut t, |t| {
            t.insert(At::new(8, 0), " e");
        });
        assert_eq!(t.text, "As armas e");
    }

    #[test]
    fn verses_are_scanned_anew_in_place_of_what_they_had() {
        let mut t = verse("sa‧u‧da‧de\nˈAs ar‧mas");
        let (from, to) = verse_at(&t, 0).unwrap();
        assert_eq!((from, to), (0, t.text.len()));
        scan_lines(&mut t, from, to);
        assert_eq!(t.text, "sau‧ˈda‧de\nAs‧ˈ ar‧mas");
        let end = t.text.len();
        assert_eq!(scan_lines(&mut t, 0, end), Shift::None);
    }

    #[test]
    fn plain_lines_have_no_scansion() {
        assert_eq!(plain(CAMOES), "As armas e os barões assinalados");
    }
}
