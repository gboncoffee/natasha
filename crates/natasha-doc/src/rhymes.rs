//! Rhymes of a word, from a Hunspell dictionary of Portuguese: VERO, the
//! pt_BR dictionary of LibreOffice, in `~/nat` as `pt_BR.dic` and
//! `pt_BR.aff`. It does not come with Natasha: whoever wants rhymes
//! downloads it (see the README).
//!
//! Every form the affixes of the dictionary make of its words is read
//! (with its prefixes and its suffixes, and with both when both may be),
//! and those whose sounds from their stressed vowel to their end are those
//! of the word rhyme with it. The sounds are read from the spelling:
//! letters sounding alike count as one (`ç`, `ss`, and `c` before `e`;
//! an `s` between vowels and `z`; `ch` and `x`; `j`, and `g` before `e`;
//! an `l` ending a syllable and `u`); a final `e` is an `i` and a final `o`
//! an `u`; a vowel before an `m` or `n` ending its syllable is nasal (`ão`
//! as `am`, `em` as `ẽi`). An `e` or an `o` stressed without an accent
//! rhymes with the open ones (`é`, `ó`) and the closed ones (`ê`, `ô`),
//! its spelling not saying which it is. Forms an affix puts a hyphen in
//! (a pronoun after a verb, `amá-lo`) and names (capitalized) are left out;
//! the words of the dictionary come first, the forms of others (inflected
//! or derived: plurals, verbs, augmentatives…) after them.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::{docs, format, scansion};

/// The words of the dictionary, in the directory of the documents.
pub const DIC: &str = "pt_BR.dic";
/// Its affixes.
pub const AFF: &str = "pt_BR.aff";

/// How many forms of other words are shown at most (those of fewest
/// syllables): a word may have tens of thousands of them, too many for a
/// window to show at ease.
pub const FORMS_SHOWN: usize = 10_000;

/// Where the dictionary is looked for: its words, then its affixes.
pub fn dictionary() -> (PathBuf, PathBuf) {
    let dir = docs::docs_dir();
    (dir.join(DIC), dir.join(AFF))
}

/// A character of the condition of an affix.
#[derive(Debug)]
enum Unit {
    Any,
    Char(char),
    /// One of those (`[abc]`), or none of them (`[^abc]`).
    Set(bool, Vec<char>),
}

impl Unit {
    fn matches(&self, c: char) -> bool {
        match self {
            Unit::Any => true,
            Unit::Char(x) => *x == c,
            Unit::Set(not, set) => set.contains(&c) != *not,
        }
    }
}

fn condition(s: &str) -> Vec<Unit> {
    let mut out = vec![];
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '.' => out.push(Unit::Any),
            '[' => {
                let mut set = vec![];
                let mut not = false;
                for (k, c) in chars.by_ref().enumerate() {
                    match c {
                        ']' => break,
                        '^' if k == 0 => not = true,
                        c => set.push(c),
                    }
                }
                out.push(Unit::Set(not, set));
            }
            c => out.push(Unit::Char(c)),
        }
    }
    out
}

/// A prefix or a suffix: what it takes from the word, what it puts in its
/// place, what the word must start or end with to take it, and the flags
/// of what it makes.
#[derive(Debug)]
struct Rule {
    strip: Vec<char>,
    add: Vec<char>,
    condition: Vec<Unit>,
    flags: Vec<char>,
}

impl Rule {
    /// Writes the word with this affix to `out`, if it takes it (whether
    /// it does).
    fn apply(&self, w: &[char], prefix: bool, out: &mut Vec<char>) -> bool {
        let (n, c, s) = (w.len(), self.condition.len(), self.strip.len());
        if n <= s || n < c {
            return false;
        }
        out.clear();
        if prefix {
            if !w.starts_with(&self.strip) || !self.condition.iter().zip(w).all(|(u, &x)| u.matches(x)) {
                return false;
            }
            out.extend_from_slice(&self.add);
            out.extend_from_slice(&w[s..]);
        } else {
            if !w.ends_with(&self.strip) || !self.condition.iter().zip(&w[n - c..]).all(|(u, &x)| u.matches(x)) {
                return false;
            }
            out.extend_from_slice(&w[..n - s]);
            out.extend_from_slice(&self.add);
        }
        true
    }

    /// The last sound of the forms this suffix makes, when its letters
    /// tell (see `last_sound`).
    fn ends(&self) -> Option<char> {
        match self.add.as_slice() {
            [] | ['m' | 'n'] => None,
            add => last_sound(add),
        }
    }
}

/// The affixes of a flag.
#[derive(Debug)]
struct Class {
    prefix: bool,
    /// Whether it goes with the affixes of the other side.
    cross: bool,
    rules: Vec<Rule>,
}

/// The affixes of a dictionary (its `.aff`): those of each flag, a
/// character each (`FLAG UTF-8`).
#[derive(Debug)]
pub struct Affixes {
    classes: HashMap<char, Class>,
    /// The flag of the words not to be written.
    forbidden: Option<char>,
}

impl Affixes {
    pub fn parse(src: &str) -> Result<Affixes, String> {
        let mut classes: HashMap<char, Class> = HashMap::new();
        let mut forbidden = None;
        for line in src.trim_start_matches('\u{feff}').lines() {
            let t: Vec<&str> = line.split_whitespace().collect();
            match t.as_slice() {
                ["FLAG", f] if *f != "UTF-8" => return Err(format!("its flags are {f}: only flags of a character (UTF-8) are read")),
                ["FORBIDDENWORD", f] => forbidden = f.chars().next(),
                [kind @ ("PFX" | "SFX"), flag, rest @ ..] => {
                    let mut chars = flag.chars();
                    let (Some(flag), None) = (chars.next(), chars.next()) else { continue };
                    match rest {
                        [cross @ ("Y" | "N"), n] if n.parse::<usize>().is_ok() && !classes.contains_key(&flag) => {
                            classes.insert(flag, Class { prefix: *kind == "PFX", cross: *cross == "Y", rules: vec![] });
                        }
                        [strip, add, cond @ ..] => {
                            let Some(class) = classes.get_mut(&flag) else { continue };
                            let (add, flags) = add.split_once('/').unwrap_or((add, ""));
                            let chars = |s: &str| if s == "0" { vec![] } else { s.chars().collect() };
                            class.rules.push(Rule {
                                strip: chars(strip),
                                add: chars(add),
                                condition: condition(cond.first().copied().unwrap_or(".")),
                                flags: flags.chars().collect(),
                            });
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        Ok(Affixes { classes, forbidden })
    }

    fn forbids(&self, flags: &[char]) -> bool {
        self.forbidden.is_some_and(|f| flags.contains(&f))
    }
}

/// How a form of a word came to be (see [`forms`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Made {
    /// The word as the dictionary has it.
    Word,
    /// With an affix (inflected or derived).
    Affixed,
    /// With an affix putting a hyphen in it (a pronoun after a verb).
    Hyphenated,
}

/// Every form of the words of a dictionary (its `.dic`, a count, then a
/// word a line, with its flags after a slash), with its affixes: each
/// word alone and with them, and how it was made. Words of more than one
/// (with spaces) and those forbidden are left out.
pub fn forms(dic: &str, affixes: &Affixes, each: impl FnMut(&[char], Made)) {
    forms_ending(dic, affixes, None, each);
}

/// The forms of [`forms`] that may end in a sound (see `last_sound`;
/// `None`: all of them): the others are not made, nor the suffixes making
/// only them tried, most of them for a word.
pub fn forms_ending(dic: &str, affixes: &Affixes, end: Option<char>, mut each: impl FnMut(&[char], Made)) {
    let made = |hyphen: bool| if hyphen { Made::Hyphenated } else { Made::Affixed };
    // Whether a form whose last sound is that (`None`: not told) may end so.
    let may = |sound: Option<char>| end.is_none() || sound.is_none() || sound == end;
    // The suffixes of each flag that may make such forms (with whether
    // they take prefixes), chosen once.
    let suffixes: HashMap<char, (bool, Vec<&Rule>)> = affixes
        .classes
        .iter()
        .filter(|(_, c)| !c.prefix)
        .map(|(&f, c)| (f, (c.cross, c.rules.iter().filter(|r| !affixes.forbids(&r.flags) && may(r.ends())).collect())))
        .collect();
    // Buffers kept from word to word: the word, a form of it, and its
    // forms with a suffix taking a prefix too (where they are in
    // `crossing`, and whether a hyphen is in them).
    let (mut w, mut form, mut crossing) = (vec![], vec![], vec![]);
    let mut crossed: Vec<(usize, usize, bool)> = vec![];
    for line in dic.trim_start_matches('\u{feff}').lines().skip(1) {
        let line = line.split('\t').next().unwrap_or("").trim_end();
        if line.is_empty() || line.contains(' ') {
            continue;
        }
        let (word, flags) = line.split_once('/').unwrap_or((line, ""));
        let flags: Vec<char> = flags.chars().collect();
        if word.is_empty() || affixes.forbids(&flags) {
            continue;
        }
        w.clear();
        w.extend(word.chars());
        // A prefix keeps the end of the word.
        let root = may(last_sound(&w));
        if root {
            each(&w, Made::Word);
        }
        crossing.clear();
        crossed.clear();
        for (cross, rules) in flags.iter().filter_map(|f| suffixes.get(f)) {
            for r in rules {
                if r.apply(&w, false, &mut form) && may(last_sound(&form)) {
                    let hyphen = r.add.contains(&'-');
                    each(&form, made(hyphen));
                    if *cross {
                        crossed.push((crossing.len(), crossing.len() + form.len(), hyphen));
                        crossing.extend_from_slice(&form);
                    }
                }
            }
        }
        for class in flags.iter().filter_map(|f| affixes.classes.get(f)).filter(|c| c.prefix) {
            for r in class.rules.iter().filter(|r| !affixes.forbids(&r.flags)) {
                let hyphen = r.add.contains(&'-');
                if root && r.apply(&w, true, &mut form) {
                    each(&form, made(hyphen));
                }
                if class.cross {
                    for &(a, b, h) in &crossed {
                        if r.apply(&crossing[a..b], true, &mut form) {
                            each(&form, made(hyphen || h));
                        }
                    }
                }
            }
        }
    }
}

/// The sounds of a word from its stressed vowel to its end (see the
/// module's documentation): what rhymes with it has the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    /// The stressed vowel, without its accent, nasal (`ã`, `ẽ`…) or not.
    vowel: char,
    /// Whether it is open (`é`, `ó`) or closed (`ê`, `ô`), when its
    /// spelling says.
    open: Option<bool>,
    /// The sounds after it.
    rest: Vec<char>,
}

impl Key {
    /// The key of a word (its last part, after a hyphen), and how it is
    /// spelled from its stressed vowel: `None` without a vowel.
    pub fn of(word: &[char]) -> Option<(Key, String)> {
        let w: Vec<char> = word.iter().map(|&c| scansion::lower(c)).collect();
        let last = w.rsplit(|&c| c == '-').next().unwrap_or(&w);
        let at = stressed(last)?;
        let t = &last[at..];
        Some((sounds(t), t.iter().collect()))
    }

    /// Whether a word of this key rhymes with one of the other.
    pub fn rhymes(&self, other: &Key) -> bool {
        self.vowel == other.vowel && self.rest == other.rest && (self.open.is_none() || other.open.is_none() || self.open == other.open)
    }
}

/// Where the stressed vowel of a word (lowercase, without a hyphen) is.
fn stressed(w: &[char]) -> Option<usize> {
    if !w.iter().any(|&c| scansion::is_vowel(c)) {
        return None;
    }
    let syllables = scansion::syllables(w);
    let n = syllables.len();
    // A word unstressed in a line still rhymes on its own syllable.
    let k = scansion::stress(w, &syllables).unwrap_or(if n == 1 { 0 } else { n - 2 });
    let glide = |i: usize| matches!(w[i], 'u' | 'ü') && i > 0 && matches!(w[i - 1], 'g' | 'q') && w.get(i + 1).is_some_and(|&c| scansion::is_vowel(c));
    syllables[k].clone().find(|&i| scansion::is_vowel(w[i]) && !glide(i))
}

fn nasal(v: char) -> char {
    match v {
        'a' => 'ã',
        'e' => 'ẽ',
        'i' => 'ĩ',
        'o' => 'õ',
        'u' => 'ũ',
        v => v,
    }
}

/// The key of what is spelled from a stressed vowel (lowercase) to the
/// end of its word.
fn sounds(t: &[char]) -> Key {
    let n = t.len();
    let vowel = |i: usize| i < n && scansion::is_vowel(t[i]);
    let front = |i: usize| i < n && matches!(t[i], 'e' | 'i' | 'é' | 'ê' | 'í' | 'y');
    // Ending the word, or before its final s.
    let ends = |i: usize| i >= n || (i + 1 == n && t[i] == 's');
    let mut first = ('a', None);
    let mut rest = vec![];
    let mut i = 0;
    while i < n {
        let c = t[i];
        if scansion::is_vowel(c) {
            let (mut v, open) = match c {
                'a' | 'á' | 'à' | 'â' => ('a', None),
                'é' => ('e', Some(true)),
                'ê' => ('e', Some(false)),
                'ó' => ('o', Some(true)),
                'ô' => ('o', Some(false)),
                'i' | 'í' | 'y' => ('i', None),
                'u' | 'ú' | 'ü' => ('u', None),
                c => (c, None),
            };
            // Before an m or n ending its syllable: nasal, the m or n not
            // sounded; ending the word, a glide after it (am as ão, em
            // as ẽi).
            let closed = i + 1 < n && matches!(t[i + 1], 'm' | 'n') && !vowel(i + 2) && t.get(i + 2) != Some(&'h');
            let m = t.get(i + 1) == Some(&'m');
            if closed {
                v = nasal(v);
            } else if i > 0 && ends(i + 1) {
                // A final e or o, not stressed: an i or an u.
                v = match v {
                    'e' => 'i',
                    'o' => 'u',
                    v => v,
                };
            }
            if i == 0 {
                first = (v, open);
            } else {
                rest.push(v);
            }
            if closed {
                i += 1;
                if ends(i + 1) {
                    match v {
                        'ã' if m => rest.push('u'),
                        'ẽ' => rest.push('i'),
                        _ => {}
                    }
                }
            }
            i += 1;
            continue;
        }
        let next = t.get(i + 1).copied();
        let (sound, len) = match (c, next) {
            ('h', _) => {
                i += 1;
                continue;
            }
            ('c', Some('h')) => ('ʃ', 2),
            ('c', _) if front(i + 1) => ('s', 1),
            ('c', _) | ('k', _) => ('k', 1),
            ('ç', _) => ('s', 1),
            ('q', Some('u' | 'ü')) if front(i + 2) => ('k', 2),
            ('q', _) => ('k', 1),
            ('g', Some('u' | 'ü')) if front(i + 2) => ('g', 2),
            ('g', _) if front(i + 1) => ('ʒ', 1),
            ('j', _) => ('ʒ', 1),
            ('s', Some('s')) => ('s', 2),
            ('s', Some('c' | 'ç')) if front(i + 2) || next == Some('ç') => ('s', 2),
            ('s', _) if i > 0 && vowel(i - 1) && vowel(i + 1) => ('z', 1),
            ('x', Some('c')) if front(i + 2) => ('s', 2),
            ('x', _) => ('ʃ', 1),
            ('z', _) if !vowel(i + 1) => ('s', 1),
            ('l', Some('h')) => ('ʎ', 2),
            ('l', _) if !vowel(i + 1) => ('u', 1),
            ('n', Some('h')) => ('ɲ', 2),
            ('r', Some('r')) => ('R', 2),
            ('w', _) => ('u', 1),
            (c, _) => (c, 1),
        };
        rest.push(sound);
        i += len;
    }
    Key { vowel: first.0, open: first.1, rest }
}

/// What the last sound of a word is like, from its last letters alone:
/// words whose keys are the same end alike (`None` when the letters do
/// not tell). Most words are told apart by it without their keys.
fn last_sound(w: &[char]) -> Option<char> {
    let c = scansion::lower(*w.last()?);
    let before = w.len().checked_sub(2).map(|i| scansion::lower(w[i]));
    Some(match c {
        's' | 'z' | 'ç' => 's',
        'l' | 'u' | 'ú' | 'ü' | 'o' | 'ó' | 'ô' | 'w' => 'u',
        'e' | 'é' | 'ê' | 'i' | 'í' | 'y' => 'i',
        'a' | 'á' | 'à' | 'â' => 'a',
        'c' | 'k' | 'q' => 'k',
        'm' | 'n' => match before {
            Some('a' | 'á' | 'â' | 'ã') if c == 'm' => 'u',
            Some('a' | 'á' | 'â' | 'ã') => 'ã',
            Some('e' | 'é' | 'ê') => 'i',
            Some('i' | 'í') => 'ĩ',
            Some('o' | 'ó' | 'ô' | 'õ') => 'õ',
            Some('u' | 'ú') => 'ũ',
            _ => c,
        },
        'h' | '-' => return None,
        c => c,
    })
}

/// How many syllables a word has (all its parts).
fn syllables(w: &[char]) -> usize {
    let lower: Vec<char> = w.iter().map(|&c| scansion::lower(c)).collect();
    lower.split(|&c| c == '-').filter(|p| p.iter().any(|&c| scansion::is_vowel(c))).map(|p| scansion::syllables(p).len()).sum()
}

/// A word as it is sorted: without its accents, then as it is.
fn sort_key(w: &str) -> (String, String) {
    let plain = w
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' => 'a',
            'é' | 'ê' => 'e',
            'í' => 'i',
            'ó' | 'ô' | 'õ' => 'o',
            'ú' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect();
    (plain, w.to_string())
}

/// The rhymes of a word in a dictionary (its `.dic` and its `.aff`), as
/// the markup of a document: a title, how many there are, then the words
/// of the dictionary and the forms of others, each of them by their
/// number of syllables, in the order of the alphabet, a word a line.
pub fn rhymes_in(word: &str, dic: &str, aff: &str) -> Result<String, String> {
    let affixes = Affixes::parse(aff)?;
    let w: Vec<char> = word.chars().map(scansion::lower).collect();
    let Some((key, ending)) = Key::of(&w) else { return Err(format!("“{word}” has no vowel to rhyme on")) };
    let mut words: HashSet<String> = HashSet::new();
    let mut others: HashSet<String> = HashSet::new();
    let end = last_sound(&w);
    forms_ending(dic, &affixes, end, |form, made| {
        if made == Made::Hyphenated || form == w || form.first().is_none_or(|c| !c.is_lowercase()) || !form.iter().all(|&c| c.is_alphabetic() || c == '-') {
            return;
        }
        if end.is_some() && last_sound(form).is_some_and(|e| Some(e) != end) {
            return;
        }
        let Some((k, _)) = Key::of(form) else { return };
        if k.rhymes(&key) {
            let s: String = form.iter().collect();
            if made == Made::Word { words.insert(s) } else { others.insert(s) };
        }
    });
    others.retain(|f| !words.contains(f));
    let count = |n: usize, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
    let mut src = format!("<h1>Rhymes of “{}”</h1>\n", format::escape(word));
    src.push_str(&format!(
        "-{}: {} of the dictionary, {} of others",
        format::escape(&ending),
        count(words.len(), "word", "words"),
        count(others.len(), "form", "forms")
    ));
    if others.len() > FORMS_SHOWN {
        src.push_str(&format!(" (the {FORMS_SHOWN} of fewest syllables shown)"));
    }
    // Of fewest syllables first, in the order of the alphabet.
    let sorted = |found: HashSet<String>| {
        let mut all: Vec<(usize, (String, String))> = found.into_iter().map(|f| (syllables(&f.chars().collect::<Vec<_>>()), sort_key(&f))).collect();
        all.sort();
        all
    };
    let mut others = sorted(others);
    others.truncate(FORMS_SHOWN);
    for (title, found) in [("Words", sorted(words)), ("Forms of other words", others)] {
        if found.is_empty() {
            continue;
        }
        src.push_str(&format!("\n<h2>{title}</h2>"));
        for group in found.chunk_by(|a, b| a.0 == b.0) {
            src.push_str(&format!("\n<h3>{}</h3>", count(group[0].0, "syllable", "syllables")));
            for (_, (_, w)) in group {
                src.push('\n');
                src.push_str(&format::escape(w));
            }
        }
    }
    Ok(src)
}

/// The rhymes of a word in the dictionary of `~/nat` (see
/// [`rhymes_in`]), or why there are none to show.
pub fn rhymes(word: &str) -> Result<String, String> {
    let (dic, aff) = dictionary();
    let read = |p: &PathBuf| std::fs::read_to_string(p).map_err(|e| format!("no dictionary to rhyme from: {} ({e}); rhymes need VERO's pt_BR.dic and pt_BR.aff there (see the README)", p.display()));
    let (dic, aff) = (read(&dic)?, read(&aff)?);
    rhymes_in(word, &dic, &aff)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AFF: &str = "\u{feff}SET UTF-8
FLAG UTF-8
FORBIDDENWORD !

SFX S Y 2
SFX S   0     es     r
SFX S   0     s      [aeiou]

SFX D Y 1
SFX D   ar    ador   ar

SFX L N 1
SFX L   ar    á-lo   ar

PFX R Y 1
PFX R   0     re     .
";

    const DIC: &str = "\u{feff}10
amor/S
flor/S
cantar/DRL
dor
calor/S
amar
Brasil
favor/!
cor
água de coco
";

    fn all() -> Vec<(String, Made)> {
        let a = Affixes::parse(AFF).unwrap();
        let mut out = vec![];
        forms(DIC, &a, |w, m| out.push((w.iter().collect(), m)));
        out
    }

    #[test]
    fn words_take_their_affixes() {
        let forms = all();
        let has = |w: &str| forms.iter().any(|(f, _)| f == w);
        for w in ["amor", "amores", "flores", "cantar", "cantador", "recantar", "recantador", "cantá-lo", "calores", "Brasil"] {
            assert!(has(w), "{w} in {forms:?}");
        }
        // Not those forbidden, not those of more than a word, not a suffix
        // on a word without its condition.
        for w in ["favor", "favores", "água de coco", "dors", "amars"] {
            assert!(!has(w), "{w} in {forms:?}");
        }
        assert!(forms.iter().any(|(f, m)| f == "cantá-lo" && *m == Made::Hyphenated));
        assert!(forms.iter().any(|(f, m)| f == "recantador" && *m == Made::Affixed));
        assert!(forms.iter().any(|(f, m)| f == "calor" && *m == Made::Word));
    }

    fn rhyme(a: &str, b: &str) -> bool {
        let key = |w: &str| Key::of(&w.chars().collect::<Vec<_>>()).unwrap().0;
        key(a).rhymes(&key(b))
    }

    #[test]
    fn words_rhyme_by_their_sounds_from_their_stressed_vowel() {
        for (a, b) in [
            ("amor", "flor"),
            ("coração", "canção"),
            ("bem", "também"),
            ("vêm", "trem"),
            ("caça", "massa"),
            ("casa", "asa"),
            ("gente", "quente"),
            ("mar", "amar"),
            ("vida", "lida"),
            ("mal", "mau"),
            ("céu", "mel"),
            ("pé", "fé"),
            ("paz", "Satanás"),
            ("mães", "pães"),
            ("falam", "embalam"),
            ("então", "tão"),
            ("guarda-chuva", "luva"),
            ("hoje", "foge"),
        ] {
            assert!(rhyme(a, b), "{a} and {b}");
        }
        for (a, b) in [("pé", "vê"), ("avó", "avô"), ("casa", "massa"), ("vida", "vinda"), ("caro", "carro"), ("amor", "amores"), ("sábado", "dado")] {
            assert!(!rhyme(a, b), "{a} and {b}");
        }
    }

    #[test]
    fn rhymes_are_listed_by_their_syllables() {
        let src = rhymes_in("Amor", DIC, AFF).unwrap();
        assert_eq!(
            src,
            "<h1>Rhymes of “Amor”</h1>\n-or: 4 words of the dictionary, 2 forms of others\n\
             <h2>Words</h2>\n<h3>1 syllable</h3>\ncor\ndor\nflor\n<h3>2 syllables</h3>\ncalor\n\
             <h2>Forms of other words</h2>\n<h3>3 syllables</h3>\ncantador\n<h3>4 syllables</h3>\nrecantador"
        );
        assert!(crate::Document::parse(&src).is_ok());
        assert_eq!(rhymes_in("xyz", DIC, AFF).unwrap(), "<h1>Rhymes of “xyz”</h1>\n-yz: 0 words of the dictionary, 0 forms of others");
        assert!(rhymes_in("pfft", DIC, AFF).is_err());
    }
}
