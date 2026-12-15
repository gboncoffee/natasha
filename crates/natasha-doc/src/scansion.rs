//! Automatic scansion of verses in Portuguese: where the poetic syllables of
//! a line break and which of them are stressed, from its spelling alone (no
//! dictionary).
//!
//! The syllables of a word are those of the spelling's division: a syllable
//! is a vowel, or two of a diphthong (`sau‧da‧de`, `mãe`), apart from the
//! vowel of a hiatus (`sa‧ú‧de`, `ra‧i‧nha`, `ju‧iz`, `po‧e‧ta`), with the
//! consonants before it: one alone, or two that start syllables together
//! (`bl`, `pr`, `tr`…; `ch`, `lh`, `nh`, `gu` and `qu` are one), those
//! before them ending the syllable before (`rit‧mo`, `trans‧por‧tar`).
//!
//! Its stress is where an acute or circumflex accent is written, else a
//! tilde on one of its last two syllables (`co‧ra‧ção`); else, on the one
//! before its last when it ends in `a`, `e` or `o` (with an `s`), `am`, `em`
//! or `ens`, on its last otherwise. A word of one syllable is stressed but
//! for [`UNSTRESSED`] (articles, prepositions, unstressed pronouns,
//! conjunctions).
//!
//! The words of a line are apart: a word ending in a vowel and the next
//! starting with one are not joined in one syllable (synalepha, `e os`),
//! that being the poet's choice, made by hand.
//!
//! Spelling does not say everything: a poet joins two vowels of a word
//! (`ain‧da`) or parts them, joins words or does not, and stresses a
//! syllable for the rhythm. This is where scansion starts; it is corrected
//! by hand (see `verse`).

use std::ops::Range;

/// What goes before a character of a line (or before its end): how many
/// syllable separators, and whether the syllable starting there is
/// stressed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Gap {
    pub separators: u8,
    pub stress: bool,
}

/// Words of one syllable that are not stressed: articles, prepositions and
/// their contractions, unstressed pronouns, conjunctions.
pub const UNSTRESSED: &[&str] = &[
    "a", "as", "o", "os", "um", "uns", "à", "às", "ao", "aos", "de", "da", "das", "do", "dos", "em", "na", "nas", "no", "nos", "num", "por",
    "pra", "pras", "pro", "pros", "com", "sem", "sob", "que", "se", "me", "te", "lhe", "lhes", "vos", "lo", "la", "los", "las", "e", "ou",
    "mas", "nem",
];

/// Words of more than one syllable that are not stressed either.
const UNSTRESSED_LONG: &[&str] = &["para", "pela", "pelas", "pelo", "pelos", "porque"];

pub(crate) fn is_vowel(c: char) -> bool {
    "aeiouáàâãéêíóôõúüy".contains(c)
}

/// An `i` or a `u` without an accent (a `y` is an `i`).
fn is_high(c: char) -> bool {
    matches!(c, 'i' | 'u' | 'ü' | 'y')
}

/// A vowel with an acute or circumflex accent: stressed.
fn is_marked(c: char) -> bool {
    "áéíóúâêô".contains(c)
}

pub(crate) fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// Whether the vowels at `i` and `i + 1` of a word (lowercase) are apart:
/// a hiatus, not a diphthong.
fn hiatus(w: &[char], nucleus: &[bool], i: usize) -> bool {
    let (a, b) = (w[i], w[i + 1]);
    if matches!(b, 'í' | 'ú') {
        return true;
    }
    // Nasal diphthongs: mãe, mão, põe.
    if matches!(a, 'ã' | 'õ') && matches!(b, 'e' | 'o') {
        return false;
    }
    if !is_high(b) {
        // Rising (ri‧a, su‧a) or of two full vowels (po‧e‧ta): apart.
        return true;
    }
    let rest = &w[i + 2..];
    // The i or u goes with a high vowel after it ending the word (sa‧iu).
    if rest.len() == 1 && nucleus[i + 2] && is_high(rest[0]) {
        return true;
    }
    // Before nh, or closing its syllable with l, m, n, r or z: apart
    // (ra‧i‧nha, ju‧iz, ru‧im, a‧in‧da, ca‧ir, Ra‧ul).
    if rest.starts_with(&['n', 'h']) {
        return true;
    }
    matches!(rest.first(), Some('l' | 'm' | 'n' | 'r' | 'z')) && rest.get(1).is_none_or(|&c| !is_vowel(c))
}

/// Whether two consonants start a syllable together.
fn onset(a: char, b: char) -> bool {
    "bcdfgkptv".contains(a) && matches!(b, 'l' | 'r')
}

/// The syllables of a word: ranges of its characters, all of them. A word
/// without a vowel is one.
pub fn syllables(word: &[char]) -> Vec<Range<usize>> {
    let w: Vec<char> = word.iter().map(|&c| lower(c)).collect();
    let n = w.len();
    let mut nucleus: Vec<bool> = w.iter().map(|&c| is_vowel(c)).collect();
    // The u of gu and qu before a vowel is of the consonant (quan‧do,
    // guer‧ra, pin‧guim, á‧gua).
    for i in 1..n.saturating_sub(1) {
        if matches!(w[i], 'u' | 'ü') && matches!(w[i - 1], 'g' | 'q') && nucleus[i + 1] {
            nucleus[i] = false;
        }
    }
    let mut starts = vec![];
    // Between vowels.
    let mut i = 0;
    while i + 1 < n {
        if nucleus[i] && nucleus[i + 1] {
            if hiatus(&w, &nucleus, i) {
                starts.push(i + 1);
            } else {
                // A diphthong: a vowel after it starts a syllable (prai‧a).
                if i + 2 < n && nucleus[i + 2] {
                    starts.push(i + 2);
                }
                i += 1;
            }
        }
        i += 1;
    }
    // Between the consonants of two vowels.
    let vowels: Vec<usize> = (0..n).filter(|&i| nucleus[i]).collect();
    for pair in vowels.windows(2) {
        let (j, k) = (pair[0], pair[1]);
        if k == j + 1 {
            continue;
        }
        // The consonants between them, a digraph as one.
        let mut units: Vec<Range<usize>> = vec![];
        let mut x = j + 1;
        while x < k {
            let two = x + 1 < k && (matches!((w[x], w[x + 1]), ('c' | 'l' | 'n', 'h')) || (matches!(w[x], 'g' | 'q') && matches!(w[x + 1], 'u' | 'ü')));
            let len = if two { 2 } else { 1 };
            units.push(x..x + len);
            x += len;
        }
        let last = units[units.len() - 1].clone();
        let start = match units.len() {
            1 => last.start,
            m => {
                let prev = units[m - 2].clone();
                if prev.len() == 1 && last.len() == 1 && onset(w[prev.start], w[last.start]) { prev.start } else { last.start }
            }
        };
        starts.push(start);
    }
    starts.sort_unstable();
    starts.dedup();
    starts.retain(|&s| 0 < s && s < n);
    let mut out = vec![];
    let mut from = 0;
    for s in starts {
        out.push(from..s);
        from = s;
    }
    out.push(from..n);
    out
}

/// Which syllable of a word is stressed (see the module's documentation):
/// `None` for an unstressed word, or one without a vowel.
pub fn stress(word: &[char], syllables: &[Range<usize>]) -> Option<usize> {
    let w: String = word.iter().map(|&c| lower(c)).collect();
    if !w.chars().any(is_vowel) {
        return None;
    }
    let n = syllables.len();
    if n == 1 {
        return (!UNSTRESSED.contains(&w.as_str())).then_some(0);
    }
    if UNSTRESSED_LONG.contains(&w.as_str()) {
        return None;
    }
    let has = |r: &Range<usize>, f: fn(char) -> bool| word[r.clone()].iter().any(|&c| f(lower(c)));
    if let Some(k) = syllables.iter().position(|r| has(r, is_marked)) {
        return Some(k);
    }
    if let Some(k) = (n.saturating_sub(2)..n).rev().find(|&k| has(&syllables[k], |c| matches!(c, 'ã' | 'õ'))) {
        return Some(k);
    }
    let stem = w.strip_suffix('s').unwrap_or(&w);
    let penultimate = stem.ends_with(['a', 'e', 'o']) || w.ends_with("am") || w.ends_with("em") || w.ends_with("ens");
    Some(if penultimate { n - 2 } else { n - 1 })
}

/// The scansion of a line (its text as read, without scansion): what goes
/// before each of its characters and before its end (one more than its
/// characters). A separator goes before the first space after a word
/// (after its punctuation), else right before the word (after a hyphen).
pub fn scan(line: &str) -> Vec<Gap> {
    let chars: Vec<char> = line.chars().collect();
    let n = chars.len();
    let mut gaps = vec![Gap::default(); n + 1];
    // The words, with a vowel: those without one (d') go with the next.
    let mut words: Vec<Range<usize>> = vec![];
    let mut i = 0;
    while i < n {
        if chars[i].is_alphabetic() {
            let start = i;
            while i < n && chars[i].is_alphabetic() {
                i += 1;
            }
            words.push(start..i);
        } else {
            i += 1;
        }
    }
    words.retain(|r| chars[r.clone()].iter().any(|&c| is_vowel(lower(c))));
    // The syllables of the line: where each starts (its gap) and whether
    // it is stressed.
    let mut units: Vec<(usize, bool)> = vec![];
    // Where the word before ends.
    let mut before: Option<usize> = None;
    for word in &words {
        let syls = syllables(&chars[word.clone()]);
        let stressed = stress(&chars[word.clone()], &syls);
        for (k, s) in syls.iter().enumerate() {
            let here = stressed == Some(k);
            let at = match before {
                _ if k > 0 => word.start + s.start,
                None => 0,
                // Between two words: at the first space after the one
                // before, else right before this one.
                Some(end) => chars[end..word.start].iter().position(|c| c.is_whitespace()).map_or(word.start, |k| end + k),
            };
            units.push((at, here));
        }
        before = Some(word.end);
    }
    for (k, &(at, stressed)) in units.iter().enumerate() {
        if k > 0 {
            gaps[at].separators = 1;
        }
        gaps[at].stress = stressed;
    }
    gaps
}

/// A line with its scansion written in it (see `verse`).
pub fn render(line: &str) -> String {
    let gaps = scan(line);
    let mut out = String::new();
    let mut chars = line.chars();
    for g in gaps {
        for _ in 0..g.separators {
            out.push(crate::verse::SEPARATOR);
        }
        if g.stress {
            out.push(crate::verse::STRESS);
        }
        if let Some(c) = chars.next() {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(word: &str) -> String {
        let chars: Vec<char> = word.chars().collect();
        let syls = syllables(&chars);
        let stressed = stress(&chars, &syls);
        syls.iter()
            .enumerate()
            .map(|(k, r)| {
                let s: String = chars[r.clone()].iter().collect();
                if stressed == Some(k) { format!("'{s}") } else { s }
            })
            .collect::<Vec<_>>()
            .join("-")
    }

    #[test]
    fn words_split_as_spelling_divides_them() {
        let cases = [
            ("saudade", "sau-'da-de"),
            ("saúde", "sa-'ú-de"),
            ("rainha", "ra-'i-nha"),
            ("juiz", "ju-'iz"),
            ("ruim", "ru-'im"),
            ("país", "pa-'ís"),
            ("pais", "'pais"),
            ("coração", "co-ra-'ção"),
            ("paixão", "pai-'xão"),
            ("guerra", "'guer-ra"),
            ("Paraguai", "Pa-ra-'guai"),
            ("quando", "'quan-do"),
            ("aguentar", "a-guen-'tar"),
            ("caatinga", "ca-a-'tin-ga"),
            ("poeta", "po-'e-ta"),
            ("história", "his-'tó-ri-a"),
            ("ideia", "i-'dei-a"),
            ("europeia", "eu-ro-'pei-a"),
            ("transportar", "trans-por-'tar"),
            ("perspicaz", "pers-pi-'caz"),
            ("abrupto", "a-'brup-to"),
            ("pneu", "'pneu"),
            ("ritmo", "'rit-mo"),
            ("ninguém", "nin-'guém"),
            ("órfão", "'ór-fão"),
            ("água", "'á-gua"),
            ("pinguim", "pin-'guim"),
            ("saiu", "sa-'iu"),
            ("feiura", "fei-'u-ra"),
            ("ainda", "a-'in-da"),
            ("praia", "'prai-a"),
            ("mãe", "'mãe"),
            ("jovens", "'jo-vens"),
            ("falam", "'fa-lam"),
            ("amor", "a-'mor"),
            ("urubu", "u-ru-'bu"),
            ("irmãozinho", "ir-mão-'zi-nho"),
            ("de", "de"),
            ("para", "pa-ra"),
        ];
        for (word, want) in cases {
            assert_eq!(split(word), want, "{word}");
        }
    }

    #[test]
    fn lines_keep_their_words_apart() {
        use crate::verse::count;
        // The first stanza of Os Lusíadas: ten syllables each once the poet
        // joins the vowels of words (e os, da o‧ci‧den‧tal) by hand, not
        // before.
        let stanza = [
            ("As armas e os barões assinalados", "As‧ˈ ar‧mas‧ e‧ os‧ ba‧ˈrões‧ as‧si‧na‧ˈla‧dos", 11),
            ("Que da ocidental praia Lusitana", "Que‧ da‧ o‧ci‧den‧ˈtal‧ˈ prai‧a‧ Lu‧si‧ˈta‧na", 11),
            ("Por mares nunca de antes navegados", "Por‧ˈ ma‧res‧ˈ nun‧ca‧ de‧ˈ an‧tes‧ na‧ve‧ˈga‧dos", 11),
            ("Passaram ainda além da Taprobana,", "Pas‧ˈsa‧ram‧ a‧ˈin‧da‧ a‧ˈlém‧ da‧ Ta‧pro‧ˈba‧na,", 12),
            ("Em perigos e guerras esforçados", "Em‧ pe‧ˈri‧gos‧ e‧ˈ guer‧ras‧ es‧for‧ˈça‧dos", 10),
            ("Mais do que prometia a força humana,", "ˈMais‧ do‧ que‧ pro‧me‧ˈti‧a‧ a‧ˈ for‧ça‧ hu‧ˈma‧na,", 12),
            ("E entre gente remota edificaram", "E‧ˈ en‧tre‧ˈ gen‧te‧ re‧ˈmo‧ta‧ e‧di‧fi‧ˈca‧ram", 12),
            ("Novo Reino, que tanto sublimaram;", "ˈNo‧vo‧ˈ Rei‧no,‧ que‧ˈ tan‧to‧ su‧bli‧ˈma‧ram;", 10),
        ];
        for (line, want, n) in stanza {
            let got = render(line);
            assert_eq!(got, want, "{line}");
            assert_eq!(count(&got), Some(n), "{line}");
        }
        // Across punctuation and parentheses.
        assert_eq!(render("Ora (direis) ouvir estrelas! Certo"), "ˈO‧ra‧ (di‧ˈreis)‧ ou‧ˈvir‧ es‧ˈtre‧las!‧ˈ Cer‧to");
        assert_eq!(count(&render("Perdeste o senso! E eu vos direi, no entanto,")), Some(14));
        // A hyphen keeps with the word before; a word without a vowel goes
        // with the next one. A stress goes at the start of its syllable,
        // before the space.
        assert_eq!(render("guarda-chuva"), "ˈguar‧da-‧ˈchu‧va");
        assert_eq!(render("copo d'água"), "ˈco‧po‧ˈ d'á‧gua");
        assert_eq!(render(""), "");
        assert_eq!(render("  "), "  ");
    }
}
