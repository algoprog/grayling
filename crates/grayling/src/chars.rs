//! The letters of every token, and how far the letters someone typed are from them: what finding a word typed wrong needs (fixes.rs).
//!
//! [`CharTable`] keeps, for the tokens that are letters only (with or without the space before them), their characters, and a 64-bit mask
//! of which letters they have, so the tokens that could be a typed word (or the beginning of one) with a slip or two are found in about a
//! millisecond, whatever the script and with no word list. [`TypedWord`] and [`advance`] are the edit distance (Damerau, with the slips'
//! costs) between what was typed and a token, carried on from token to token.
//!
//! The costs are minus the log of how likely a slip is given that a word was typed wrong, from 22,720 corrections people committed on
//! GitHub: letters left out or swapped are common, a key beside the right one less so, any other key rare.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use unicode_general_category::{GeneralCategory, get_general_category};
use unicode_normalization::UnicodeNormalization;

/// A token with more letters is not looked at.
pub const MAX_CHARS: usize = 16;
/// The apostrophes a word may have inside.
pub const APOSTROPHES: [char; 2] = ['\'', '’'];
/// A cost that stands for "cannot be reached".
pub const FAR: f64 = 1e9;

/// What each slip costs. A word typed wrong at all costs `SLIP` on top (fixes.rs).
pub struct Costs;

impl Costs {
    /// A letter left out.
    pub const MISSING: f64 = 3.3;
    /// One of a double letter left out.
    pub const MISSING_DOUBLE: f64 = 3.6;
    /// A letter too many.
    pub const EXTRA: f64 = 7.6;
    /// A letter too many, the same again.
    pub const EXTRA_DOUBLE: f64 = 5.0;
    /// A letter too many, a key beside its neighbour's.
    pub const EXTRA_NEAR: f64 = 7.0;
    /// Two letters the wrong way round.
    pub const SWAP: f64 = 4.0;
    /// Another letter.
    pub const OTHER: f64 = 7.7;
    /// Another letter, a key beside it.
    pub const NEAR: f64 = 6.4;
    /// A vowel for a vowel.
    pub const VOWEL: f64 = 5.7;
    /// The same letter in another case.
    pub const CASE: f64 = 2.0;
    /// The same letter without its accent.
    pub const ACCENT: f64 = 1.5;
    /// An apostrophe.
    pub const APOSTROPHE: f64 = 1.5;
    /// On top, for a slip in the first letter.
    pub const FIRST: f64 = 1.5;
    /// More than this (about two slips) is another word.
    pub const MOST: f64 = 17.0;
}

const VOWELS: &str = "aeiouyαεηιουωаеёиоуыэюяіїє";
/// Keys side by side, by layout: Latin letters as QWERTY and QWERTZ have them, Greek, Cyrillic.
const LAYOUTS: [[&str; 3]; 4] = [
    ["qwertyuiop", "asdfghjkl", "zxcvbnm"],
    ["qwertzuiop", "asdfghjkl", "yxcvbnm"],
    [";ςερτυθιοπ", "ασδφγηξκλ", "ζχψωβνμ"],
    ["йцукенгшщзхъ", "фывапролджэ", "ячсмитьбю"],
];
/// Letters with a key of their own, though written as another with a mark.
const OWN_LETTERS: [char; 3] = ['й', 'ї', 'ў'];

/// The first character of a character's lower case (Python's `c.lower()[:1]`: `İ` gives several, the first is kept).
pub(crate) fn lower_first(c: char) -> char {
    if c.is_ascii() { c.to_ascii_lowercase() } else { c.to_lowercase().next().unwrap_or(c) }
}

/// Python's `str.isspace()` of one character: the White_Space characters and the four separators U+001C..U+001F.
pub(crate) fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// Whether the two characters have the same lower case, as whole strings (`a.lower() == b.lower()`).
fn same_lower(a: char, b: char) -> bool {
    a.to_lowercase().eq(b.to_lowercase())
}

/// A letter in lower case without its accents.
pub fn base_char(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    let low: String = c.to_lowercase().collect();
    let mut one = low.chars();
    if let (Some(x), None) = (one.next(), one.next())
        && OWN_LETTERS.contains(&x)
    {
        return x;
    }
    low.nfd().find(|&x| get_general_category(x) != GeneralCategory::NonspacingMark).or_else(|| low.chars().next()).unwrap_or(c)
}

fn neighbours() -> &'static HashSet<(char, char)> {
    static NEAR: OnceLock<HashSet<(char, char)>> = OnceLock::new();
    NEAR.get_or_init(|| {
        let mut out = HashSet::new();
        for rows in LAYOUTS {
            let mut pos: Vec<(char, usize, f64)> = Vec::new();
            for (r, row) in rows.iter().enumerate() {
                for (i, c) in row.chars().enumerate() {
                    pos.push((c, r, i as f64 + [0.0, 0.25, 0.75][r]));
                }
            }
            for &(a, r1, x1) in &pos {
                for &(b, r2, x2) in &pos {
                    if a != b && r1.abs_diff(r2) <= 1 && (x1 - x2).abs() <= 1.1 {
                        out.insert((a, b));
                    }
                }
            }
        }
        out
    })
}

/// Whether two letters are side by side on a keyboard.
pub fn near_keys(a: char, b: char) -> bool {
    neighbours().contains(&(base_char(a), base_char(b)))
}

/// A letter or mark of any script, or an apostrophe.
pub fn is_word_char(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphabetic() || c == '\'';
    }
    c == '’' || matches!(get_general_category(c), cat if is_letter_cat(cat) || is_mark_cat(cat))
}

fn is_letter_cat(c: GeneralCategory) -> bool {
    use GeneralCategory::*;
    matches!(c, UppercaseLetter | LowercaseLetter | TitlecaseLetter | ModifierLetter | OtherLetter)
}

fn is_mark_cat(c: GeneralCategory) -> bool {
    use GeneralCategory::*;
    matches!(c, NonspacingMark | SpacingMark | EnclosingMark)
}

/// The bit of a base letter (64 of them, shared between letters of different scripts).
fn bit_of_base(b: char) -> u64 {
    1u64 << ((((b as u64) * 2654435761) & 0xFFFF_FFFF) >> 26)
}

/// The bit of a letter.
fn bit(c: char) -> u64 {
    bit_of_base(base_char(c))
}

/// Which letters a text has (64 bits, shared between letters of different scripts), as bits.
pub fn letters_mask(s: &[char]) -> u64 {
    s.iter().fold(0, |m, &c| m | bit(c))
}

/// A token's kind: it begins a word (one space, then letters) or goes on (letters only).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Begin {
    /// `STARTS`
    Word,
    /// `GOES_ON`
    GoesOn,
}

/// What is kept of the tokens of one kind, in the order of their ids.
#[derive(Default)]
struct Kept {
    ids: Vec<u32>,
    mask: Vec<u64>,
    length: Vec<u8>,
    /// The base letters of the first and the second character (0 where there is none).
    first: Vec<u32>,
    second: Vec<u32>,
}

/// The tokens that are letters only: their characters, how many, whether a space comes first, and which letters they have.
pub struct CharTable {
    arena: Vec<char>,
    /// Where each token's characters begin in the arena.
    start: Vec<u32>,
    /// How many characters each token has (0: the token is not kept).
    length: Vec<u8>,
    kind: Vec<u8>,
    of: [Kept; 2],
}

/// What is known of a character: whether a word has it, its base letter and its bit.
#[derive(Clone, Copy)]
struct Info {
    word: bool,
    base: char,
    bit: u64,
}

fn info(c: char) -> Info {
    let base = base_char(c);
    Info { word: is_word_char(c), base, bit: bit_of_base(base) }
}

impl CharTable {
    /// The table of a vocabulary's tokens: `get(id)` gives a token's bytes, `None` for ids that are no text (control tokens, padding).
    pub fn from_tokens<'a>(n: usize, mut get: impl FnMut(u32) -> Option<&'a [u8]>) -> Self {
        let mut t = CharTable {
            arena: Vec::new(),
            start: vec![0; n],
            length: vec![0; n],
            kind: vec![0; n],
            of: [Kept::default(), Kept::default()],
        };
        let ascii: Vec<Info> = (0u8..128).map(|b| info(b as char)).collect();
        let mut other: HashMap<char, Info> = HashMap::new();
        for id in 0..n {
            let Some(b) = get(id as u32) else { continue };
            if b.is_empty() || b.len() > 4 * MAX_CHARS + 1 {
                continue;
            }
            let space = b[0] == 0x20;
            let Ok(w) = std::str::from_utf8(if space { &b[1..] } else { b }) else { continue };
            if w.is_empty() {
                continue;
            }
            let (mut count, mut word, mut mask) = (0usize, true, 0u64);
            let (mut first, mut second) = (0u32, 0u32);
            for c in w.chars() {
                count += 1;
                if count > MAX_CHARS {
                    word = false;
                    break;
                }
                let i = if c.is_ascii() { ascii[c as usize] } else { *other.entry(c).or_insert_with(|| info(c)) };
                if !i.word {
                    word = false;
                    break;
                }
                mask |= i.bit;
                match count {
                    1 => first = i.base as u32,
                    2 => second = i.base as u32,
                    _ => {}
                }
            }
            if !word || !(w.is_ascii() || unicode_normalization::is_nfc(w)) {
                continue;
            }
            t.start[id] = t.arena.len() as u32;
            t.arena.extend(w.chars());
            t.length[id] = count as u8;
            let (k, slot) = if space { (1, 0) } else { (2, 1) };
            t.kind[id] = k;
            let kept = &mut t.of[slot];
            kept.ids.push(id as u32);
            kept.mask.push(mask);
            kept.length.push(count as u8);
            kept.first.push(first);
            kept.second.push(second);
        }
        t
    }

    // SWITCH when the branches are merged: this wrapper needs `tokbytes::TokenBytes` (the stub of tokbytes.rs has none yet), so it is
    // left here as text; add it and the `use crate::tokbytes::TokenBytes;` above.
    //
    //     pub fn new(tb: &TokenBytes) -> Self {
    //         Self::from_tokens(tb.len(), |id| tb.get(id))
    //     }

    fn kept(&self, k: Begin) -> &Kept {
        &self.of[(k == Begin::GoesOn) as usize]
    }

    /// The number of tokens (kept or not).
    pub fn len(&self) -> usize {
        self.length.len()
    }

    pub fn is_empty(&self) -> bool {
        self.length.is_empty()
    }

    /// A token's characters (nothing for a token that is not kept).
    pub fn chars(&self, id: u32) -> &[char] {
        match self.length.get(id as usize) {
            Some(&n) if n > 0 => {
                let s = self.start[id as usize] as usize;
                &self.arena[s..s + n as usize]
            }
            _ => &[],
        }
    }

    /// How many characters a token has (0: it is not kept).
    pub fn length(&self, id: u32) -> usize {
        self.length.get(id as usize).map_or(0, |&n| n as usize)
    }

    /// Whether a token is kept, and as which kind.
    pub fn kind_of(&self, id: u32) -> Option<Begin> {
        match self.kind.get(id as usize) {
            Some(1) => Some(Begin::Word),
            Some(2) => Some(Begin::GoesOn),
            _ => None,
        }
    }

    /// The ids of the tokens kept as one kind, ascending.
    pub fn ids(&self, k: Begin) -> &[u32] {
        &self.kept(k).ids
    }

    /// The tokens that could be all of `typed`, a slip or two aside (ascending ids).
    pub fn words(&self, k: Begin, typed: &[char]) -> Vec<u32> {
        let t = self.kept(k);
        let n = typed.len() as i32;
        let m = letters_mask(typed);
        let most = if n <= 3 { 2 } else { 4 };
        let mut out = Vec::new();
        for i in 0..t.ids.len() {
            if (t.length[i] as i32 - n).abs() <= 2 && (t.mask[i] ^ m).count_ones() <= most {
                out.push(t.ids[i]);
            }
        }
        out
    }

    /// The base letters of a typed word's first two characters (at most two).
    fn first_two(typed: &[char]) -> (Option<u32>, Option<u32>) {
        (typed.first().map(|&c| base_char(c) as u32), typed.get(1).map(|&c| base_char(c) as u32))
    }

    /// The tokens that could be the beginning of `typed` (a word of several tokens), a slip aside (ascending ids).
    pub fn beginnings(&self, k: Begin, typed: &[char]) -> Vec<u32> {
        let (Some(t0), t1) = Self::first_two(typed) else { return Vec::new() };
        let t = self.kept(k);
        let n = typed.len();
        let not_typed = !letters_mask(typed);
        let mut out = Vec::new();
        for i in 0..t.ids.len() {
            let near = t.first[i] == t0 || t.second[i] == t0 || t1.is_some_and(|x| t.first[i] == x);
            if near && (t.length[i] as usize) <= n && (t.mask[i] & not_typed).count_ones() <= 1 {
                out.push(t.ids[i]);
            }
        }
        out
    }

    /// The tokens that could begin with `typed` (a word still being typed), a slip aside (ascending ids).
    pub fn longer(&self, k: Begin, typed: &[char]) -> Vec<u32> {
        let (Some(t0), t1) = Self::first_two(typed) else { return Vec::new() };
        let t = self.kept(k);
        let n = typed.len() as i32;
        let m = letters_mask(typed);
        let mut out = Vec::new();
        for i in 0..t.ids.len() {
            let near = t.first[i] == t0 || t.second[i] == t0 || t1.is_some_and(|x| t.first[i] == x);
            if near && t.length[i] as i32 >= n - 1 && (m & !t.mask[i]).count_ones() <= 1 {
                out.push(t.ids[i]);
            }
        }
        out
    }
}

/// What a typed character costs against one character of a token, for every typed character.
struct Against {
    cost: Box<[f64]>,
    /// The first character of the token character's lower case.
    low: i64,
}

/// What was typed, ready to be compared: for each character a token may have, what it costs against each typed one.
pub struct TypedWord {
    pub typed: Vec<char>,
    pub n: usize,
    /// The first character of each typed character's lower case.
    lower: Vec<i64>,
    /// What each typed character costs as one too many.
    extra: Vec<f64>,
    ascii: Vec<Option<Against>>,
    other: HashMap<char, Against>,
    scratch: Vec<f64>,
}

impl TypedWord {
    pub fn new(typed: &[char]) -> Self {
        let n = typed.len();
        let mut extra = Vec::with_capacity(n);
        for (j, &c) in typed.iter().enumerate() {
            let before = if j > 0 { Some(typed[j - 1]) } else { None };
            let after = typed.get(j + 1).copied();
            let k = if APOSTROPHES.contains(&c) {
                Costs::APOSTROPHE
            } else if before.is_some_and(|b| same_lower(c, b)) {
                Costs::EXTRA_DOUBLE
            } else if before.is_some_and(|b| near_keys(c, b)) || after.is_some_and(|a| near_keys(c, a)) {
                Costs::EXTRA_NEAR
            } else {
                Costs::EXTRA
            };
            extra.push(k + if j == 0 { Costs::FIRST } else { 0.0 });
        }
        TypedWord {
            typed: typed.to_vec(),
            n,
            lower: typed.iter().map(|&c| lower_first(c) as i64).collect(),
            extra,
            ascii: (0..128).map(|_| None).collect(),
            other: HashMap::new(),
            scratch: vec![0.0; n + 1],
        }
    }

    /// What each typed character costs as one too many.
    pub fn extra(&self) -> &[f64] {
        &self.extra
    }

    fn make(&self, c: char) -> Against {
        let cost = self
            .typed
            .iter()
            .enumerate()
            .map(|(j, &x)| {
                if x == c {
                    0.0
                } else if same_lower(x, c) {
                    Costs::CASE
                } else if base_char(x) == base_char(c) {
                    Costs::ACCENT
                } else {
                    let k = if near_keys(x, c) {
                        Costs::NEAR
                    } else if VOWELS.contains(base_char(x)) && VOWELS.contains(base_char(c)) {
                        Costs::VOWEL
                    } else {
                        Costs::OTHER
                    };
                    k + if j == 0 { Costs::FIRST } else { 0.0 }
                }
            })
            .collect();
        Against { cost, low: lower_first(c) as i64 }
    }

    fn ensure(&mut self, c: char) {
        if c.is_ascii() {
            if self.ascii[c as usize].is_none() {
                self.ascii[c as usize] = Some(self.make(c));
            }
        } else if !self.other.contains_key(&c) {
            let a = self.make(c);
            self.other.insert(c, a);
        }
    }

    /// The start: nothing of the word yet, every typed character as one too many.
    pub fn start(&self) -> Aligned {
        let mut row = vec![0.0; self.n + 1];
        for j in 0..self.n {
            row[j + 1] = row[j] + self.extra[j];
        }
        Aligned { row, before: None, last: -1 }
    }
}

/// How a word so far lies against what was typed: `row[j]` is the least cost of it against the first `j` typed characters; the row one
/// character earlier and its last character (for two letters swapped; -1 before the first).
#[derive(Clone, Debug)]
pub struct Aligned {
    pub row: Vec<f64>,
    pub before: Option<Vec<f64>>,
    pub last: i64,
}

/// A token's letters put after the word so far.
#[derive(Clone, Debug)]
pub struct Advanced {
    pub row: Vec<f64>,
    /// The row one character earlier.
    pub before: Vec<f64>,
    pub last: i64,
    /// With `reach`: the least cost at which the token had used up everything typed, at any of its letters (else not computed).
    pub reached: f64,
}

/// [`advance`] without allocating: the rows are written into `row` and `before` (each `w.n + 1` long); gives the last character and
/// what was reached (the least cost of using up everything typed, at any letter; only worked out with `reach`).
#[allow(clippy::too_many_arguments)]
pub fn advance_into(
    w: &mut TypedWord,
    at_row: &[f64],
    at_before: Option<&[f64]>,
    at_last: i64,
    chars: &[char],
    reach: bool,
    row: &mut [f64],
    before: &mut [f64],
) -> (i64, f64) {
    let n = w.n;
    for &c in chars {
        w.ensure(c);
    }
    let TypedWord { extra, lower, ascii, other, scratch, .. } = w;
    row[..=n].copy_from_slice(&at_row[..=n]);
    match at_before {
        Some(b) => before[..=n].copy_from_slice(&b[..=n]),
        None => before[..=n].fill(FAR),
    }
    let mut last = at_last;
    let mut was_low = if at_last > 0 { char::from_u32(at_last as u32).map_or(-1, |c| lower_first(c) as i64) } else { -1 };
    let mut reached = if at_last >= 0 { at_row[n] } else { FAR };
    for (p, &x) in chars.iter().enumerate() {
        let a = if x.is_ascii() { ascii[x as usize].as_ref() } else { other.get(&x) };
        let Some(a) = a else { continue };
        let (against, low) = (&a.cost, a.low);
        let missing = if APOSTROPHES.contains(&x) {
            Costs::APOSTROPHE
        } else if low == was_low {
            Costs::MISSING_DOUBLE
        } else {
            Costs::MISSING + if at_last < 0 && p == 0 { Costs::FIRST } else { 0.0 }
        };
        let new = &mut scratch[..=n];
        new[0] = row[0] + missing;
        for j in 1..=n {
            let mut best = (row[j - 1] + against[j - 1]).min(row[j] + missing);
            best = best.min(new[j - 1] + extra[j - 1]);
            if j >= 2 && low == lower[j - 2] && was_low == lower[j - 1] && low != was_low {
                best = best.min(before[j - 2] + Costs::SWAP);
            }
            new[j] = best;
        }
        before[..=n].copy_from_slice(&row[..=n]);
        row[..=n].copy_from_slice(new);
        last = x as i64;
        was_low = low;
        if reach {
            reached = reached.min(row[n]);
        }
    }
    (last, reached)
}

/// A token's letters put after the word so far (`chars`, at most [`MAX_CHARS`]): its rows, the row one character earlier, its last
/// character, and with `reach` the least cost at which it had used up everything typed, at any of its letters.
pub fn advance(w: &mut TypedWord, at: &Aligned, chars: &[char], reach: bool) -> Advanced {
    let n = w.n;
    let mut row = vec![0.0; n + 1];
    let mut before = vec![0.0; n + 1];
    let (last, reached) = advance_into(w, &at.row, at.before.as_deref(), at.last, chars, reach, &mut row, &mut before);
    Advanced { row, before, last, reached }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn cs(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    fn golden(name: &str) -> serde_json::Value {
        let p = format!("{}/tests/golden/{name}", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0)
    }

    #[test]
    fn base_char_is_lower_case_without_accents() {
        for (c, want) in [
            ('a', 'a'),
            ('A', 'a'),
            ('é', 'e'),
            ('É', 'e'),
            ('ñ', 'n'),
            ('ü', 'u'),
            ('ά', 'α'),
            ('Ά', 'α'),
            ('ί', 'ι'),
            ('ϊ', 'ι'),
            ('Σ', 'σ'),
            ('Ж', 'ж'),
            ('й', 'й'),
            ('ё', 'е'),
        ] {
            assert_eq!(base_char(c), want, "{c}");
        }
        assert_eq!(base_char('ǆ'), 'ǆ');
        assert_eq!(base_char('\u{301}'), '\u{301}', "a lone mark has nothing left of it to take: it stays as it is");
        assert_eq!(base_char('İ'), 'i', "lower case of İ is two characters: the first is taken");
    }

    #[test]
    fn near_keys_on_the_layouts() {
        let near_pairs = [
            ('a', 's'),
            ('s', 'a'),
            ('q', 'w'),
            ('a', 'q'),
            ('a', 'w'),
            ('s', 'w'),
            ('z', 'a'),
            ('z', 's'),
            ('n', 'm'),
            ('i', 'o'),
            ('g', 'h'),
            ('y', 't'),
            ('z', 't'),
            ('t', 'z'),
            ('z', 'u'),
            ('y', 'x'),
            ('ε', 'ρ'),
            ('α', 'σ'),
            ('ν', 'μ'),
            ('ο', 'π'),
            ('ф', 'ы'),
            ('ц', 'у'),
            ('о', 'л'),
            ('я', 'ч'),
            ('й', 'ц'),
            ('ц', 'й'),
            ('A', 'S'),
            ('é', 'r'),
            ('e', 'ŕ'),
            ('ά', 'σ'),
        ];
        for (a, b) in near_pairs {
            assert!(near_keys(a, b), "{a} {b}");
        }
        let far = [
            ('a', 'p'),
            ('q', 'p'),
            ('a', 'l'),
            ('q', 'z'),
            ('e', 'm'),
            ('a', 'e'),
            ('z', 'p'),
            ('t', 'b'),
            ('a', 'a'),
            ('α', 'ω'),
            ('ф', 'ю'),
            ('a', 'α'),
            ('a', 'ф'),
            ('ε', 'e'),
            ('É', 'm'),
        ];
        for (a, b) in far {
            assert!(!near_keys(a, b), "{a} {b}");
        }
    }

    #[test]
    fn is_word_char_of_any_script() {
        for c in "aZéñάЖ中ひ\u{301}'’".chars() {
            assert!(is_word_char(c), "{c}");
        }
        for c in " \n1_-./@#`,;:!?\"()[]€😀".chars() {
            assert!(!is_word_char(c), "{c:?}");
        }
    }

    #[test]
    fn letters_mask_depends_on_which_letters_not_their_order_or_count() {
        let m = |s: &str| letters_mask(&cs(s));
        assert_eq!(m("receive"), m("eceivr"));
        assert_eq!(m("abc"), m("cba"));
        assert_eq!(m("aab"), m("ab"));
        assert_eq!(m("A"), m("a"));
        assert_eq!(m("é"), m("e"));
        assert_eq!(m("ά"), m("α"));
        assert_ne!(m("ab"), m("ac"));
        assert_ne!(m("the"), m("she"));
        assert_eq!(m(""), 0);
        assert_eq!(m("a").count_ones(), 1, "one letter is one bit");
    }

    /// The tokens the Python tests use, by name.
    fn named() -> Vec<(&'static str, Option<Vec<u8>>)> {
        let long = [b" ".as_slice(), &[b'a'; 17]].concat();
        let longest = [b" ".as_slice(), &[b'a'; MAX_CHARS]].concat();
        vec![
            ("the", Some(b"the".to_vec())),
            (" the", Some(b" the".to_vec())),
            (" then", Some(b" then".to_vec())),
            (" receive", Some(b" receive".to_vec())),
            ("receive", Some(b"receive".to_vec())),
            (" recieve", Some(b" recieve".to_vec())),
            (" rec", Some(b" rec".to_vec())),
            ("ive", Some(b"ive".to_vec())),
            (" environment", Some(b" environment".to_vec())),
            (" environ", Some(b" environ".to_vec())),
            ("ment", Some(b"ment".to_vec())),
            (" zebra", Some(b" zebra".to_vec())),
            (" είναι", Some(" είναι".as_bytes().to_vec())),
            (" café", Some(" café".as_bytes().to_vec())),
            (" don't", Some(b" don't".to_vec())),
            (" don’t", Some(" don’t".as_bytes().to_vec())),
            // not kept
            (" 12", Some(b" 12".to_vec())),
            ("12", Some(b"12".to_vec())),
            (".", Some(b".".to_vec())),
            (" the.", Some(b" the.".to_vec())),
            (" a b", Some(b" a b".to_vec())),
            ("  the", Some(b"  the".to_vec())),
            (" ", Some(b" ".to_vec())),
            ("\n", Some(b"\n".to_vec())),
            ("bad", Some(vec![0xff, 0xfe])),
            ("cut", Some(b" ab\xce".to_vec())),
            ("none", None),
            ("empty", Some(vec![])),
            ("long", Some(long)),
            ("under", Some(b" snake_case".to_vec())),
            ("code", Some(b" x2".to_vec())),
            ("decomposed", Some(" cafe\u{301}".as_bytes().to_vec())),
            ("greek decomposed", Some(" ει\u{301}ναι".as_bytes().to_vec())),
            // kept at the longest
            ("longest", Some(longest)),
            ("longest plain", Some(vec![b'b'; MAX_CHARS])),
        ]
    }

    fn small_table() -> (CharTable, Vec<&'static str>) {
        let tokens = named();
        let names = tokens.iter().map(|t| t.0).collect();
        (CharTable::from_tokens(tokens.len(), |i| tokens[i as usize].1.as_deref()), names)
    }

    fn found(names: &[&'static str], v: Vec<u32>) -> Vec<&'static str> {
        assert!(v.windows(2).all(|w| w[0] < w[1]), "ascending ids");
        v.into_iter().map(|i| names[i as usize]).collect()
    }

    #[test]
    fn which_tokens_are_kept_and_as_what() {
        let (t, names) = small_table();
        let id = |n: &str| names.iter().position(|x| *x == n).unwrap() as u32;
        let starts = [
            " the",
            " then",
            " receive",
            " recieve",
            " rec",
            " environment",
            " environ",
            " zebra",
            " είναι",
            " café",
            " don't",
            " don’t",
            "longest",
        ];
        let goes_on = ["the", "receive", "ive", "ment", "longest plain"];
        for n in starts {
            assert_eq!(t.kind_of(id(n)), Some(Begin::Word), "{n}");
        }
        for n in goes_on {
            assert_eq!(t.kind_of(id(n)), Some(Begin::GoesOn), "{n}");
        }
        for n in [
            " 12",
            "12",
            ".",
            " the.",
            " a b",
            "  the",
            " ",
            "\n",
            "bad",
            "cut",
            "none",
            "empty",
            "long",
            "under",
            "code",
            "decomposed",
            "greek decomposed",
        ] {
            assert_eq!(t.kind_of(id(n)), None, "{n}");
            assert_eq!(t.length(id(n)), 0, "{n}");
        }
        assert_eq!(t.length(id(" receive")), 7);
        assert_eq!(t.length(id("the")), 3);
        assert_eq!(t.length(id("longest")), MAX_CHARS);
        assert_eq!(t.chars(id(" είναι")).iter().collect::<String>(), "είναι");
        assert_eq!(t.chars(id(" don’t")).iter().collect::<String>(), "don’t");
        let (a, b) = (t.ids(Begin::Word), t.ids(Begin::GoesOn));
        assert!(a.iter().all(|i| !b.contains(i)), "a token is kept as one kind only");
        assert_eq!(a.len() + b.len(), (0..t.len() as u32).filter(|&i| t.length(i) > 0).count());
        assert!(t.chars(9999).is_empty());
    }

    #[test]
    fn words_finds_the_tokens_a_typed_word_could_be() {
        let (t, names) = small_table();
        let w = |k, s: &str| found(&names, t.words(k, &cs(s)));
        assert!(w(Begin::Word, "recieve").contains(&" receive"));
        assert!(w(Begin::Word, "receive").contains(&" recieve"));
        assert!(!w(Begin::Word, "recieve").contains(&" the"));
        assert!(!w(Begin::Word, "recieve").contains(&" zebra"));
        assert!(w(Begin::Word, "teh").contains(&" the"));
        assert!(!w(Begin::Word, "teh").contains(&" zebra"));
        assert!(w(Begin::Word, "enviroment").contains(&" environment"));
        assert!(w(Begin::Word, "ειναι").contains(&" είναι"));
        assert!(w(Begin::Word, "είναι").contains(&" είναι"));
        assert!(w(Begin::Word, "cafe").contains(&" café"));
        assert!(w(Begin::Word, "dont").contains(&" don't"));
        assert!(w(Begin::GoesOn, "teh").contains(&"the"));
        assert!(!w(Begin::GoesOn, "teh").contains(&" the"), "the kind decides whether a space came first");
        assert!(!w(Begin::Word, "teh").contains(&"the"));
        assert!(!w(Begin::GoesOn, "the").contains(&"ment"));
        for typed in ["recieve", "teh", "enviroment"] {
            for i in t.words(Begin::Word, &cs(typed)) {
                assert!((t.length(i) as i64 - typed.chars().count() as i64).abs() <= 2, "{typed}");
            }
        }
        // case blind and accent blind
        assert!(w(Begin::Word, "The").contains(&" the"));
        assert!(w(Begin::Word, "CAFÉ").contains(&" café"));
        assert!(w(Begin::Word, "ΕΊΝΑΙ").contains(&" είναι"));
    }

    #[test]
    fn beginnings_and_longer() {
        let (t, names) = small_table();
        let b = |k, s: &str| found(&names, t.beginnings(k, &cs(s)));
        assert!(b(Begin::Word, "enviroment").contains(&" environ"));
        assert!(b(Begin::Word, "recieve").contains(&" rec"));
        assert!(!b(Begin::Word, "enviroment").contains(&" zebra"));
        assert!(!b(Begin::Word, "recieve").contains(&" environment"));
        assert!(!b(Begin::Word, "enviro").contains(&" environment"), "a token longer than what was typed is no beginning of it");
        assert!(!b(Begin::GoesOn, "enviroment").contains(&"ive"), "its first letters are not the typed word's");
        assert!(b(Begin::GoesOn, "mentor").contains(&"ment"));
        let l = |k, s: &str| found(&names, t.longer(k, &cs(s)));
        assert!(l(Begin::Word, "recie").contains(&" receive"));
        assert!(l(Begin::Word, "rece").contains(&" receive"));
        assert!(l(Begin::Word, "enviro").contains(&" environment"));
        assert!(!l(Begin::Word, "recie").contains(&" the"));
        assert!(!l(Begin::Word, "recie").contains(&" zebra"));
        assert!(!l(Begin::Word, "recieve").contains(&" rec"), "shorter than what was typed by more than one");
        assert!(l(Begin::Word, "ειν").contains(&" είναι"));
        assert!(t.beginnings(Begin::Word, &[]).is_empty() && t.longer(Begin::Word, &[]).is_empty());
    }

    // ---- the weighted Damerau distance, written plainly ----
    fn lower1(c: char) -> char {
        lower_first(c)
    }

    fn typed_extra(typed: &[char]) -> Vec<f64> {
        TypedWord::new(typed).extra().to_vec()
    }

    fn sub_cost(t: char, c: char, j: usize) -> f64 {
        if t == c {
            return 0.0;
        }
        if same_lower(t, c) {
            return Costs::CASE;
        }
        if base_char(t) == base_char(c) {
            return Costs::ACCENT;
        }
        let k = if near_keys(t, c) {
            Costs::NEAR
        } else if VOWELS.contains(base_char(t)) && VOWELS.contains(base_char(c)) {
            Costs::VOWEL
        } else {
            Costs::OTHER
        };
        k + if j == 0 { Costs::FIRST } else { 0.0 }
    }

    fn missing_cost(word: &[char], i: usize) -> f64 {
        let c = word[i];
        if APOSTROPHES.contains(&c) {
            Costs::APOSTROPHE
        } else if i > 0 && lower1(c) == lower1(word[i - 1]) {
            Costs::MISSING_DOUBLE
        } else {
            Costs::MISSING + if i == 0 { Costs::FIRST } else { 0.0 }
        }
    }

    /// D[i][j]: the least cost of the first i letters of the word against the first j typed letters.
    fn osa(word: &[char], typed: &[char]) -> Vec<Vec<f64>> {
        let (n, m) = (typed.len(), word.len());
        let extra = typed_extra(typed);
        let mut d = vec![vec![0.0; n + 1]; m + 1];
        for j in 1..=n {
            d[0][j] = d[0][j - 1] + extra[j - 1];
        }
        for i in 1..=m {
            d[i][0] = d[i - 1][0] + missing_cost(word, i - 1);
            for j in 1..=n {
                let mut best = (d[i - 1][j - 1] + sub_cost(typed[j - 1], word[i - 1], j - 1))
                    .min(d[i - 1][j] + missing_cost(word, i - 1))
                    .min(d[i][j - 1] + extra[j - 1]);
                if i >= 2
                    && j >= 2
                    && lower1(word[i - 1]) == lower1(typed[j - 2])
                    && lower1(word[i - 2]) == lower1(typed[j - 1])
                    && lower1(word[i - 1]) != lower1(word[i - 2])
                {
                    best = best.min(d[i - 2][j - 2] + Costs::SWAP);
                }
                d[i][j] = best;
            }
        }
        d
    }

    /// A small deterministic random generator (xorshift): the tests need no crate for it.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
        fn pick(&mut self, s: &[char]) -> char {
            s[self.below(s.len())]
        }
    }

    const ALPHABET: [char; 13] = ['a', 'b', 'e', 'e', 'é', 'A', '\'', 's', 'd', 'a', 'o', 'ε', 'ι'];

    fn pairs(n: usize, seed: u64) -> Vec<(Vec<char>, Vec<char>)> {
        let mut rng = Rng(seed);
        let mut out = Vec::new();
        for _ in 0..n {
            let len = 1 + rng.below(7);
            let word: Vec<char> = (0..len).map(|_| rng.pick(&ALPHABET)).collect();
            let mut typed: Vec<char> = (0..1 + rng.below(7)).map(|_| rng.pick(&ALPHABET)).collect();
            if rng.below(10) < 4 {
                typed = word.clone();
                for _ in 0..rng.below(3) {
                    match rng.below(4) {
                        0 if typed.len() > 1 => {
                            let i = rng.below(typed.len());
                            typed.remove(i);
                        }
                        1 if typed.len() > 1 => {
                            let i = rng.below(typed.len() - 1);
                            typed.swap(i, i + 1);
                        }
                        2 => {
                            let i = rng.below(typed.len());
                            typed.insert(i, typed[i]);
                        }
                        _ => {
                            let i = rng.below(typed.len());
                            typed[i] = rng.pick(&ALPHABET);
                        }
                    }
                }
            }
            out.push((word, typed));
        }
        out
    }

    fn whole(word: &str, typed: &str) -> f64 {
        let mut w = TypedWord::new(&cs(typed));
        let s = w.start();
        advance(&mut w, &s, &cs(word), false).row[typed.chars().count()]
    }

    #[test]
    fn one_token_equals_the_plain_weighted_distance() {
        for (word, typed) in pairs(400, 11) {
            let mut w = TypedWord::new(&typed);
            let s = w.start();
            let a = advance(&mut w, &s, &word, false);
            let want = osa(&word, &typed);
            for (x, y) in a.row.iter().zip(&want[word.len()]) {
                assert!(near(*x, *y), "{word:?} against {typed:?}");
            }
            assert_eq!(a.last, *word.last().unwrap() as i64);
        }
    }

    #[test]
    fn the_known_slips_cost_what_the_table_says() {
        assert!(near(whole("word", "word"), 0.0));
        assert!(near(whole("word", "wrd"), Costs::MISSING));
        assert!(near(whole("word", "Word"), Costs::CASE));
        assert!(near(whole("café", "cafe"), Costs::ACCENT));
        assert!(near(whole("the", "teh"), Costs::SWAP));
        assert!(whole("hello", "helo") < whole("hello", "hezo"));
        assert!(whole("hello", "hrllo") < whole("hello", "hxllo"));
        assert!(whole("hello", "helllo") < whole("hello", "helxlo"));
        let mut w = TypedWord::new(&cs("abc"));
        let s = w.start();
        assert!(near(advance(&mut w, &s, &cs("x"), false).row[0], Costs::MISSING + Costs::FIRST));
        const { assert!(FAR > 1e6 && Costs::MOST > 2.0 * Costs::SWAP) };
    }

    #[test]
    fn a_word_fed_as_two_or_three_tokens_gives_the_same_row() {
        let mut rng = Rng(5);
        for (word, typed) in pairs(300, 21) {
            if word.len() < 2 {
                continue;
            }
            let mut cuts: Vec<usize> = (1..word.len()).collect();
            let take = (1 + rng.below(2)).min(cuts.len());
            let mut chosen = Vec::new();
            for _ in 0..take {
                chosen.push(cuts.remove(rng.below(cuts.len())));
            }
            chosen.sort();
            let mut bounds = vec![0];
            bounds.extend(chosen);
            bounds.push(word.len());
            let mut w = TypedWord::new(&typed);
            let mut at = w.start();
            for p in bounds.windows(2) {
                let a = advance(&mut w, &at, &word[p[0]..p[1]], false);
                at = Aligned { row: a.row, before: Some(a.before), last: a.last };
            }
            let want = osa(&word, &typed);
            for (x, y) in at.row.iter().zip(&want[word.len()]) {
                assert!(near(*x, *y), "{word:?} against {typed:?}");
            }
        }
    }

    #[test]
    fn reach_is_the_least_cost_over_the_prefixes_of_the_token() {
        for (word, typed) in pairs(300, 31) {
            let mut w = TypedWord::new(&typed);
            let s = w.start();
            let a = advance(&mut w, &s, &word, true);
            let d = osa(&word, &typed);
            let want = (1..=word.len()).map(|i| d[i][typed.len()]).fold(f64::INFINITY, f64::min);
            assert!(near(a.reached, want), "{word:?} {typed:?}");
        }
        let mut w = TypedWord::new(&cs("rece"));
        let s = w.start();
        assert!(near(advance(&mut w, &s, &cs("receive"), true).reached, 0.0));
        assert!(advance(&mut w, &s, &cs("receive"), false).row[4] > 0.0, "the whole token is more than what was typed");
    }

    #[test]
    fn reach_goes_on_over_the_tokens_of_a_word() {
        let (word, typed) = (cs("receive"), cs("recie"));
        let mut w = TypedWord::new(&typed);
        let mut at = w.start();
        let d = osa(&word, &typed);
        let mut least: Option<f64> = None;
        for (piece, upto) in [("rec", 3usize), ("ei", 5), ("ve", 7)] {
            let a = advance(&mut w, &at, &cs(piece), true);
            let mut lows: Vec<f64> = (upto - piece.len() + 1..=upto).map(|i| d[i][typed.len()]).collect();
            lows.extend(least);
            let m = lows.into_iter().fold(f64::INFINITY, f64::min);
            least = Some(m);
            assert!(near(a.reached, m));
            at = Aligned { row: a.row, before: Some(a.before), last: a.last };
        }
    }

    #[test]
    fn no_letters_is_nothing_and_the_rows_stay_put() {
        let mut w = TypedWord::new(&cs("abc"));
        let s = w.start();
        let a = advance(&mut w, &s, &[], true);
        assert_eq!((a.row.clone(), a.last), (s.row.clone(), -1));
        assert_eq!(a.reached, FAR);
    }

    // ---- the reference numbers ----
    fn golden_table() -> (CharTable, Vec<Option<Vec<u8>>>) {
        let g = golden("tokbytes.json");
        let tb: Vec<Option<Vec<u8>>> = g["bytes"].as_array().unwrap().iter().map(|v| v.as_str().map(hex)).collect();
        (CharTable::from_tokens(tb.len(), |i| tb[i as usize].as_deref()), tb)
    }

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
    }

    fn ids(v: &serde_json::Value) -> Vec<u32> {
        v.as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as u32).collect()
    }

    fn begin(k: u64) -> Begin {
        if k == 1 { Begin::Word } else { Begin::GoesOn }
    }

    #[test]
    fn golden_letters() {
        let g = golden("chars.json");
        for p in g["base"].as_array().unwrap() {
            let c = p[0].as_str().unwrap().chars().next().unwrap();
            assert_eq!(base_char(c).to_string(), p[1].as_str().unwrap(), "base_char({c})");
        }
        for p in g["word_char"].as_array().unwrap() {
            let c = p[0].as_str().unwrap().chars().next().unwrap();
            assert_eq!(is_word_char(c), p[1].as_bool().unwrap(), "is_word_char({c})");
        }
        for p in g["near"].as_array().unwrap() {
            let (a, b) = (p[0].as_str().unwrap().chars().next().unwrap(), p[1].as_str().unwrap().chars().next().unwrap());
            assert_eq!(near_keys(a, b), p[2].as_bool().unwrap(), "near_keys({a}, {b})");
        }
        for p in g["mask"].as_array().unwrap() {
            let want: u64 = p[1].as_str().unwrap().parse().unwrap();
            assert_eq!(letters_mask(&cs(p[0].as_str().unwrap())), want, "{}", p[0]);
        }
    }

    #[test]
    fn golden_table_and_scans() {
        let g = golden("chars.json");
        let (t, _) = golden_table();
        let lengths: Vec<usize> = g["length"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as usize).collect();
        assert_eq!(lengths.len(), t.len());
        for (i, &n) in lengths.iter().enumerate() {
            assert_eq!(t.length(i as u32), n, "length of {i}");
        }
        for k in [1u64, 2] {
            assert_eq!(t.ids(begin(k)), ids(&g["kind"][k.to_string()]).as_slice(), "kind {k}");
        }
        for (key, f) in [("words", 0), ("beginnings", 1), ("longer", 2)] {
            for c in g[key].as_array().unwrap() {
                let (k, typed) = (begin(c[0].as_u64().unwrap()), cs(c[1].as_str().unwrap()));
                let got = match f {
                    0 => t.words(k, &typed),
                    1 => t.beginnings(k, &typed),
                    _ => t.longer(k, &typed),
                };
                assert_eq!(got, ids(&c[2]), "{key} {k:?} {:?}", c[1]);
            }
        }
    }

    #[test]
    fn golden_advance() {
        let g = golden("chars.json");
        for item in g["advance"].as_array().unwrap() {
            let (typed, word) = (cs(item["typed"].as_str().unwrap()), cs(item["word"].as_str().unwrap()));
            let f = |v: &serde_json::Value| -> Vec<f64> { v.as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect() };
            let mut w = TypedWord::new(&typed);
            for (a, b) in w.extra().iter().zip(f(&item["extra"])) {
                assert!(near(*a, b), "extra of {typed:?}");
            }
            let s = w.start();
            let a = advance(&mut w, &s, &word, true);
            for (x, y) in a.row.iter().zip(f(&item["row"])) {
                assert!(near(*x, y), "{typed:?} {word:?}: {:?} {:?}", a.row, item["row"]);
            }
            assert!(near(a.reached, item["reached"].as_f64().unwrap()), "{typed:?} {word:?}");
            if let Some(h) = item.get("halves") {
                let at = h["at"].as_u64().unwrap() as usize;
                let first = advance(&mut w, &s, &word[..at], false);
                for (x, y) in first.row.iter().zip(f(&h["first"])) {
                    assert!(near(*x, y), "{typed:?} {word:?} first half");
                }
                let aligned = Aligned { row: first.row, before: Some(first.before), last: first.last };
                let second = advance(&mut w, &aligned, &word[at..], true);
                for (x, y) in second.row.iter().zip(f(&h["row"])) {
                    assert!(near(*x, y), "{typed:?} {word:?} second half");
                }
                assert!(near(second.reached, h["reached"].as_f64().unwrap()), "{typed:?} {word:?} second half");
            }
        }
    }

    /// The real vocabulary: how long the table takes to build and one scan, and the same tokens as the Python table found
    /// (skipped unless GRAYLING_MODEL is the model folder and GRAYLING_REAL the folder of the real reference numbers).
    #[test]
    fn real_vocabulary_timing_and_numbers() {
        let (Ok(model), real) = (std::env::var("GRAYLING_MODEL"), std::env::var("GRAYLING_REAL")) else { return };
        let tok = tokenizers::Tokenizer::from_file(format!("{model}/tokenizer.json")).unwrap();
        let n = 248_320;
        let bytes = real_bytes(&tok, n);
        let t0 = Instant::now();
        let t = CharTable::from_tokens(n, |i| bytes[i as usize].as_deref());
        println!(
            "CharTable::from_tokens over {n} tokens: {:?} ({} kept as words, {} going on)",
            t0.elapsed(),
            t.ids(Begin::Word).len(),
            t.ids(Begin::GoesOn).len()
        );
        let typed = cs("recieve");
        let t1 = Instant::now();
        let mut total = 0;
        for _ in 0..20 {
            total += t.words(Begin::Word, &typed).len();
        }
        println!("words('recieve') scan: {:?} each ({} found)", t1.elapsed() / 20, total / 20);
        let found = t.words(Begin::Word, &typed);
        let mut w = TypedWord::new(&typed);
        let start = w.start();
        let (mut row, mut before) = (vec![0.0; typed.len() + 1], vec![0.0; typed.len() + 1]);
        let t3 = Instant::now();
        let mut best = f64::INFINITY;
        for &id in &found {
            advance_into(&mut w, &start.row, None, start.last, t.chars(id), false, &mut row, &mut before);
            best = best.min(row[typed.len()]);
        }
        println!("advance over those {} tokens: {:?} (the cheapest whole word costs {best})", found.len(), t3.elapsed());
        let t2 = Instant::now();
        let b = t.beginnings(Begin::Word, &typed);
        println!("beginnings('recieve'): {:?} ({} found)", t2.elapsed(), b.len());
        if let Ok(real) = real {
            let text = std::fs::read_to_string(format!("{real}/tokens.json")).unwrap();
            let j: serde_json::Value = serde_json::from_str(&text).unwrap();
            let none = bytes.iter().filter(|b| b.is_none()).count();
            assert_eq!(Some(none as u64), j["none"].as_u64(), "ids without bytes");
            check_real(&t, &j);
        }
    }

    /// The bytes of every token as the Python `token_bytes` has them (GPT-2's byte map inverted; control tokens and ids past the vocabulary: none).
    fn real_bytes(tok: &tokenizers::Tokenizer, n: usize) -> Vec<Option<Vec<u8>>> {
        let mut map = HashMap::new();
        let mut bs: Vec<u32> = (b'!' as u32..=b'~' as u32).chain(0xA1..=0xAC).chain(0xAE..=0xFF).collect();
        let mut cs_: Vec<u32> = bs.clone();
        let mut k = 0;
        for b in 0..256u32 {
            if !bs.contains(&b) {
                bs.push(b);
                cs_.push(256 + k);
                k += 1;
            }
        }
        for (b, c) in bs.iter().zip(&cs_) {
            map.insert(char::from_u32(*c).unwrap(), *b as u8);
        }
        let vocab = tok.get_vocab(true);
        let added = tok.get_added_tokens_decoder();
        let mut out: Vec<Option<Vec<u8>>> = vec![None; n];
        for (s, &i) in &vocab {
            let i = i as usize;
            if i >= n {
                continue;
            }
            if let Some(a) = added.get(&(i as u32)) {
                let c = &a.content;
                if a.special || (c.starts_with("<|") && c.ends_with("|>")) {
                    continue;
                }
                out[i] = Some(c.as_bytes().to_vec());
                continue;
            }
            out[i] = Some(s.chars().map(|c| map.get(&c).copied()).collect::<Option<Vec<u8>>>().unwrap_or_else(|| s.as_bytes().to_vec()));
        }
        out
    }

    fn check_real(t: &CharTable, j: &serde_json::Value) {
        // tokens.json: what the Python table found for the words it was asked about (see tools/golden/real.py)
        let Some(obj) = j.as_object() else { return };
        let mut checked = 0;
        for (key, v) in obj {
            if let Some(list) = v.as_array() {
                for c in list {
                    let (Some(k), Some(typed), Some(want)) =
                        (c.get(0).and_then(|x| x.as_u64()), c.get(1).and_then(|x| x.as_str()), c.get(2))
                    else {
                        continue;
                    };
                    let typed = cs(typed);
                    let got = match key.as_str() {
                        "words" => t.words(begin(k), &typed),
                        "beginnings" => t.beginnings(begin(k), &typed),
                        "longer" => t.longer(begin(k), &typed),
                        _ => continue,
                    };
                    assert_eq!(got, ids(want), "{key} {k} {typed:?}");
                    checked += 1;
                }
            }
        }
        println!("real tokens.json: {checked} scans equal");
    }
}
