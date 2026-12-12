//! Words typed wrong: which word to look at, what it was meant to be, and how sure that is.
//!
//! A noisy channel over the suggestion models: the right word is one the models find likely at that place and that a slip of the fingers
//! turns into what was typed. There is no word list and no rule of any language: the models' tokens are the words (chars.rs finds the
//! ones near what was typed, by their letters). The score of a candidate against the typed word,
//!
//! ```text
//! odds = log P(candidate, and what follows | before) - cost of the slips - SLIP - log P(typed, and what follows | before),
//! ```
//!
//! goes with a few plain facts (how many tokens each is, how long the word is…) into a logistic regression fitted on corrections people
//! committed on GitHub against words they left alone (typo.json), which gives the chance that the word is wrong and the candidate right.
//! The small model does the looking; the large one is asked only about the few words that look wrong to it (about 2 in 100 right ones).

use crate::tokbytes::PrefixIndex;
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use std::ops::Range;

use unicode_general_category::{GeneralCategory, get_general_category};

use crate::chars::{APOSTROPHES, Aligned, Begin, CharTable, Costs, TypedWord, advance_into, base_char, is_space, is_word_char};
use crate::rows::{Cancel, Rows, argmax, sum_at};
use crate::{Error, Result};

/// Minus the log of the share of words typed wrong (one in 50).
const SLIP: f64 = 3.9;
/// A typed word more likely than this (log) is never wrong: no slip is cheap enough.
const LIKELY: f64 = -8.0;
/// The small model's odds under which a candidate is not worth asking the large model about.
const LOOK: f64 = -5.0;
/// Candidates this much worse than the typed word are not kept (the score may still turn them round).
const NEAR: f64 = 6.0;
const DEEPEST: f64 = -38.0;
/// A whole-word candidate this much better than the typed word: words of several tokens are not looked for.
const GOOD: f64 = 2.0;
/// Rows read for words of several tokens.
const STEPS: usize = 8;
/// What a letter still to come is taken to cost, in that search (the longer beginnings first).
const REST: f64 = 2.0;
/// Candidates the language model scores.
const SCORED: usize = 2;
/// Odds in favour of a listed correction (misspellings.json): the models have read such misspellings so often that they find them likely.
const LISTED: f64 = 4.0;
/// The least chance for a word with a capital inside a sentence: most are names.
const NAME: f64 = 0.5;
const LONGEST: usize = 24;
const OPENING: &str = "\"'“‘«(¿¡„‚—–-[{";
const CLOSING: &str = ".,;:!?…\"'”’»)]}—–-";

/// Scripts that are written without spaces between words, as ranges of code points from U+0E00 on (every character whose Unicode name
/// begins with CJK, HIRAGANA, KATAKANA, THAI, LAO, KHMER, MYANMAR, TIBETAN or BOPOMOFO; made from Python's `unicodedata`, Unicode 15.1).
const NO_SPACES: [(u32, u32); 56] = [
    (0xE01, 0xE3A),
    (0xE3F, 0xE5B),
    (0xE81, 0xE82),
    (0xE84, 0xE84),
    (0xE86, 0xE8A),
    (0xE8C, 0xEA3),
    (0xEA5, 0xEA5),
    (0xEA7, 0xEBD),
    (0xEC0, 0xEC4),
    (0xEC6, 0xEC6),
    (0xEC8, 0xECE),
    (0xED0, 0xED9),
    (0xEDC, 0xEDF),
    (0xF00, 0xF47),
    (0xF49, 0xF6C),
    (0xF71, 0xF97),
    (0xF99, 0xFBC),
    (0xFBE, 0xFCC),
    (0xFCE, 0xFD4),
    (0xFD9, 0xFDA),
    (0x1000, 0x109F),
    (0x1780, 0x17DD),
    (0x17E0, 0x17E9),
    (0x17F0, 0x17F9),
    (0x19E0, 0x19FF),
    (0x2E80, 0x2E99),
    (0x2E9B, 0x2EF3),
    (0x3041, 0x3096),
    (0x309B, 0x30FF),
    (0x3105, 0x312F),
    (0x31A0, 0x31E3),
    (0x31F0, 0x31FF),
    (0x3400, 0x4DBF),
    (0x4E00, 0x9FFF),
    (0xA9E0, 0xA9FE),
    (0xAA60, 0xAA7F),
    (0xF900, 0xFA6D),
    (0xFA70, 0xFAD9),
    (0x1AFF0, 0x1AFF3),
    (0x1AFF5, 0x1AFFB),
    (0x1AFFD, 0x1AFFE),
    (0x1B000, 0x1B001),
    (0x1B11F, 0x1B122),
    (0x1B132, 0x1B132),
    (0x1B150, 0x1B152),
    (0x1B155, 0x1B155),
    (0x1B164, 0x1B167),
    (0x20000, 0x2A6DF),
    (0x2A700, 0x2B739),
    (0x2B740, 0x2B81D),
    (0x2B820, 0x2CEA1),
    (0x2CEB0, 0x2EBE0),
    (0x2EBF0, 0x2EE5D),
    (0x2F800, 0x2FA1D),
    (0x30000, 0x3134A),
    (0x31350, 0x323AF),
];

// ---- what the models' tokens are read through ---------------------------------------------------------------------------------

/// What fixes.rs needs of the index of tokens by their bytes (the real `tokbytes::PrefixIndex` implements it).
pub trait Index {
    /// `[lo, hi)` in `sorted_ids()` of the tokens whose bytes start with `r`.
    fn range_for(&self, r: &[u8]) -> Range<usize>;
    /// Token ids sorted by their bytes (and by id among equal bytes).
    fn sorted_ids(&self) -> &[u32];
    /// The ids whose bytes are exactly `b` (a slice of `sorted_ids()`).
    fn by_bytes(&self, b: &[u8]) -> &[u32];
    /// A token that is only whitespace.
    fn ws_only(&self, id: u32) -> bool;
    /// The token ends a word when it comes next (its bytes begin with whitespace, or it is an end-of-text id).
    fn ends_word(&self, id: u32) -> bool;
    /// The ids for which `ends_word` holds, ascending.
    fn ends_ids(&self) -> &[u32];
    /// A token's bytes (`None` for control tokens and padding).
    fn token(&self, id: u32) -> Option<&[u8]>;
}

impl Index for PrefixIndex {
    fn range_for(&self, r: &[u8]) -> Range<usize> {
        PrefixIndex::range_for(self, r)
    }
    fn sorted_ids(&self) -> &[u32] {
        &self.sorted_ids
    }
    fn by_bytes(&self, b: &[u8]) -> &[u32] {
        PrefixIndex::by_bytes(self, b)
    }
    fn ws_only(&self, id: u32) -> bool {
        self.ws_only.get(id as usize).copied().unwrap_or(false)
    }
    fn ends_word(&self, id: u32) -> bool {
        self.ends_word.get(id as usize).copied().unwrap_or(false)
    }
    fn ends_ids(&self) -> &[u32] {
        &self.ends_ids
    }
    fn token(&self, id: u32) -> Option<&[u8]> {
        self.tb.get(id)
    }
}

// ---- small rules of Python's strings -----------------------------------------------------------------------------------------

/// `\w` of Python's `re` on text: a letter or a number of any script, or an underscore (marks are not).
fn is_w(c: char) -> bool {
    use GeneralCategory::*;
    c == '_'
        || matches!(
            get_general_category(c),
            UppercaseLetter | LowercaseLetter | TitlecaseLetter | ModifierLetter | OtherLetter | DecimalNumber | LetterNumber | OtherNumber
        )
}

fn is_lower(c: char) -> bool {
    c.is_lowercase()
}

fn is_title(c: char) -> bool {
    get_general_category(c) == GeneralCategory::TitlecaseLetter
}

/// `str.isupper()`: at least one cased character and no lower-case or title-case one.
fn py_isupper(s: &str) -> bool {
    let mut cased = false;
    for c in s.chars() {
        if is_lower(c) || is_title(c) {
            return false;
        }
        if c.is_uppercase() {
            cased = true;
        }
    }
    cased
}

/// `s[:1].isupper()`.
fn first_is_upper(s: &str) -> bool {
    s.chars().next().is_some_and(|c| py_isupper(c.encode_utf8(&mut [0; 4])))
}

fn rstrip(s: &str) -> &str {
    s.trim_end_matches(is_space)
}

fn char_before(s: &str, at: usize) -> Option<char> {
    s[..at].chars().next_back()
}

/// The first `n` characters of a string.
fn take_chars(s: &str, n: usize) -> &str {
    s.char_indices().nth(n).map_or(s, |(i, _)| &s[..i])
}

fn chars_of(s: &str) -> Vec<char> {
    s.chars().collect()
}

fn string_of(c: &[char]) -> String {
    c.iter().collect()
}

// ---- which word -----------------------------------------------------------------------------------------------------------------

/// The word to look at.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    /// Where it begins in the text before the caret (a byte offset).
    pub start: usize,
    /// As it stands, with its letters after the caret.
    pub typed: String,
    /// The whitespace before it.
    pub lead: String,
    /// What comes after it, as far as it is known.
    pub tail: String,
    /// It is still being typed.
    pub open: bool,
    /// The text before it has no accents.
    pub plain: bool,
    /// It has a capital inside a sentence.
    pub name: bool,
}

/// A word typed wrong and the one it was meant to be.
#[derive(Clone, Debug, PartialEq)]
pub struct Fix {
    pub word: String,
    pub conf: f64,
}

/// Where the word characters at the end of `s` begin.
fn run_left(s: &str) -> usize {
    let mut i = s.len();
    for (b, c) in s.char_indices().rev() {
        if !is_word_char(c) {
            break;
        }
        i = b;
    }
    i
}

/// Where the word characters at the start of `s` end.
fn run_right(s: &str) -> usize {
    s.char_indices().find(|&(_, c)| !is_word_char(c)).map_or(s.len(), |(b, _)| b)
}

/// The word at the caret (its letters after the caret included), else the one just before it with only closing punctuation and spaces
/// between; `None` when there is none there. `apart`: the letters after the caret are another word. `typing`: the word at the caret's end
/// may go on (otherwise the caret only rests there).
pub fn word_at(before: &str, after: &str, apart: bool, typing: bool) -> Option<Target> {
    let joined = if apart { "" } else { &after[..run_right(after)] };
    let i = run_left(before);
    if i < before.len() {
        let typed = format!("{}{joined}", &before[i..]);
        let rest = &after[joined.len()..];
        let tail = format!("{}{rest}", if apart && !after.is_empty() { " " } else { "" });
        return make_target(before, i, typed, tail, typing && joined.is_empty());
    }
    let mut j = before.len();
    while let Some(c) = char_before(before, j) {
        if !is_space(c) {
            break;
        }
        j -= c.len_utf8();
    }
    let (mut k, mut taken) = (j, 0);
    while let Some(c) = char_before(before, k) {
        if taken >= 3 || !CLOSING.contains(c) || is_word_char(c) {
            break;
        }
        k -= c.len_utf8();
        taken += 1;
    }
    if !char_before(before, k).is_some_and(is_word_char) {
        return None;
    }
    let i = run_left(&before[..k]);
    let tail = format!("{}{}", &before[k..], after);
    make_target(before, i, before[i..k].to_string(), tail, false)
}

fn make_target(before: &str, mut i: usize, mut typed: String, mut tail: String, open: bool) -> Option<Target> {
    // an apostrophe at either end is a quotation mark
    while let Some(c) = typed.chars().next() {
        if !APOSTROPHES.contains(&c) {
            break;
        }
        typed.drain(..c.len_utf8());
        i += c.len_utf8();
    }
    if !open {
        while let Some(c) = typed.chars().next_back() {
            if !APOSTROPHES.contains(&c) {
                break;
            }
            typed.pop();
            tail.insert(0, c);
        }
    }
    if typed.is_empty() || i > before.len() {
        return None; // nothing left, or it begins after the caret
    }
    let mut lead_end = i;
    while let Some(c) = char_before(before, lead_end) {
        if !OPENING.contains(c) {
            break;
        }
        lead_end -= c.len_utf8();
    }
    let mut j = lead_end;
    while let Some(c) = char_before(before, j) {
        if !is_space(c) {
            break;
        }
        j -= c.len_utf8();
    }
    let head = rstrip(&before[..j]);
    let name = first_is_upper(&typed) && head.chars().next_back().is_some_and(|c| !".!?:…".contains(c)) && !before[j..i].contains('\n');
    Some(Target { start: i, lead: before[j..i].to_string(), tail, open, plain: unaccented_writer(&before[..j]), name, typed })
}

fn spaced_script(word: &str) -> bool {
    !word.chars().any(|c| (c as u32) >= 0x0E00 && NO_SPACES.iter().any(|&(a, b)| (a..=b).contains(&(c as u32))))
}

/// Whether a word is one to look at: letters only, not code, not a name of a thing written in capitals, in a script with spaces.
pub fn worth(t: &Target, before: &str) -> bool {
    let w = t.typed.as_str();
    let n = w.chars().count();
    if !(2..=LONGEST).contains(&n) || !w.chars().all(is_word_char) {
        return false;
    }
    if (py_isupper(w) && n > 1) || w.chars().skip(1).any(|c| py_isupper(c.encode_utf8(&mut [0; 4]))) {
        return false;
    }
    // joined to something (a path, an address, a bracket): the models' tokens differ there
    if t.start > 0 && (t.lead.is_empty() || !t.lead.chars().all(is_space)) {
        return false;
    }
    if let Some(c) = t.tail.chars().next()
        && !(is_space(c) || CLOSING.contains(c))
    {
        return false;
    }
    // ".py", "/src", "-known": the word goes on past it
    let run = t.tail.char_indices().find(|&(_, c)| is_space(c) || is_w(c)).map_or(t.tail.len(), |(b, _)| b);
    if run > 0 && t.tail[run..].chars().next().is_some_and(is_w) {
        return false;
    }
    let upto = before.get(..t.start).unwrap_or(before);
    let line = upto.rsplit('\n').next().unwrap_or("");
    if line.matches('`').count() % 2 == 1 || upto.matches("```").count() % 2 == 1 {
        return false;
    }
    spaced_script(w)
}

/// Whether the word stands elsewhere: in what others wrote (the reply, the document, the session: all already in lower case), or twice
/// in what the person wrote. Names and terms are such words.
pub fn known(word: &str, others: &[&str], own: &[&str]) -> bool {
    let w = word.to_lowercase();
    let count = |text: &str, stop: usize| -> usize {
        let (mut n, mut from) = (0, 0);
        while n < stop {
            let Some(rel) = text.get(from..).and_then(|s| s.find(&w)) else { break };
            let (at, end) = (from + rel, from + rel + w.len());
            let glued = |c: char| is_word_char(c) && !APOSTROPHES.contains(&c);
            if !char_before(text, at).is_some_and(glued) && !text[end..].chars().next().is_some_and(glued) {
                n += 1;
            }
            from = at + text[at..].chars().next().map_or(1, char::len_utf8);
        }
        n
    };
    if others.iter().any(|t| count(t, 1) > 0) {
        return true;
    }
    let mut left = 2;
    for t in own {
        left -= count(t, left);
        if left == 0 {
            return true;
        }
    }
    false
}

// ---- what it was meant to be ---------------------------------------------------------------------------------------------------

fn log(x: f64) -> f64 {
    if x > 0.0 { x.ln() } else { -60.0 }
}

fn chance_at(row: &[f32], t: u32) -> f64 {
    row.get(t as usize).copied().unwrap_or(0.0) as f64
}

/// The tokens that may follow the word: the first one of the text after it when that is known, else what ends a word.
pub struct Ending<'a> {
    ids: Cow<'a, [u32]>,
}

/// `\s+(\S+)` at the start of a text: the word after its leading whitespace.
fn follows_word(tail: &str) -> Option<&str> {
    let rest = tail.trim_start_matches(is_space);
    if rest.len() == tail.len() || rest.is_empty() {
        return None;
    }
    Some(&rest[..rest.find(is_space).unwrap_or(rest.len())])
}

impl<'a> Ending<'a> {
    pub fn new(index: &'a dyn Index, encode: &mut dyn FnMut(&str) -> Vec<u32>, tail: &str) -> Self {
        let mut ids = Cow::Borrowed(index.ends_ids());
        let Some(first) = tail.chars().next() else { return Ending { ids } };
        if is_space(first) {
            let Some(word) = follows_word(tail) else { return Ending { ids } };
            let text = if first == ' ' { format!(" {word}") } else { take_chars(tail, 24).to_string() };
            if let Some(&id) = encode(&text).first() {
                ids = Cow::Owned(vec![id]);
            }
        } else if !is_w(first) {
            let r = index.range_for(&tail.as_bytes()[..first.len_utf8()]);
            if r.end > r.start {
                ids = Cow::Borrowed(&index.sorted_ids()[r]);
            }
        }
        Ending { ids }
    }

    /// The ids it may be.
    pub fn ids(&self) -> &[u32] {
        &self.ids
    }

    pub fn lp(&self, row: &[f32]) -> f64 {
        log(sum_at(row, &self.ids))
    }
}

/// The log-probability of these tokens one after another (and of what follows them).
fn path_lp(rows: &mut dyn Rows, ids: &[u32], ending: Option<&Ending>) -> Result<f64> {
    let mut lp = 0.0;
    for (k, &t) in ids.iter().enumerate() {
        lp += log(chance_at(&rows.row(&ids[..k])?, t));
    }
    Ok(lp
        + match ending {
            Some(e) => e.lp(&rows.row(ids)?),
            None => 0.0,
        })
}

/// (path, its log-probability, the kind of token a word begins with) after the whitespace before a word: its last space is the word's own.
fn start_of(rows: &mut dyn Rows, encode: &mut dyn FnMut(&str) -> Vec<u32>, lead: &str) -> Result<(Vec<u32>, f64, Begin)> {
    let kind = if lead.ends_with(' ') { Begin::Word } else { Begin::GoesOn };
    let ids = encode(if kind == Begin::Word { &lead[..lead.len() - 1] } else { lead });
    let lp = path_lp(rows, &ids, None)?;
    Ok((ids, lp, kind))
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub word: String,
    pub path: Vec<u32>,
    /// Its log-probability so far, without its end.
    pub lp: f64,
    pub cost: f64,
}

impl Candidate {
    pub fn score(&self) -> f64 {
        self.lp - self.cost
    }
}

/// The candidates by word, in the order they were first found (as a Python dict keeps them).
#[derive(Default)]
struct Out {
    list: Vec<Candidate>,
    at: HashMap<String, usize>,
}

impl Out {
    fn offer(&mut self, c: Candidate) {
        match self.at.get(&c.word) {
            Some(&i) => {
                if c.score() > self.list[i].score() {
                    self.list[i] = c;
                }
            }
            None => {
                self.at.insert(c.word.clone(), self.list.len());
                self.list.push(c);
            }
        }
    }

    fn best(&self) -> f64 {
        self.list.iter().map(Candidate::score).fold(-1e9, f64::max)
    }
}

/// The tokens that were likely enough, and where each lies against the typed word.
struct Looked {
    ids: Vec<u32>,
    lps: Vec<f64>,
    /// Row `k` of `m` (each `n + 1` long), the rows one character earlier, and the last characters.
    rows: Vec<f64>,
    before: Vec<f64>,
    last: Vec<i64>,
}

struct Search<'s> {
    table: &'s CharTable,
    target: &'s Target,
    w: TypedWord,
    floor: f64,
    out: Out,
}

impl Search<'_> {
    /// Put every token of `ids` after the word so far; the ones that make a whole word near enough are kept as candidates.
    fn look(&mut self, rows: &mut dyn Rows, path: &[u32], lp: f64, at: &Aligned, word: &str, ids: &[u32]) -> Result<Option<Looked>> {
        let row = rows.row(path)?;
        let threshold = (self.floor - lp).max(-30.0).exp() as f32;
        let (mut kept, mut lps) = (Vec::new(), Vec::new());
        for &id in ids {
            let chance = row.get(id as usize).copied().unwrap_or(0.0);
            if chance > threshold {
                kept.push(id);
                lps.push((chance as f64).ln());
            }
        }
        if kept.is_empty() {
            return Ok(None);
        }
        let (n, m) = (self.w.n, kept.len());
        let stride = n + 1;
        let (mut rows_, mut before, mut last) = (vec![0.0; m * stride], vec![0.0; m * stride], vec![0i64; m]);
        for k in 0..m {
            let (r, b) = (&mut rows_[k * stride..(k + 1) * stride], &mut before[k * stride..(k + 1) * stride]);
            last[k] = advance_into(&mut self.w, &at.row, at.before.as_deref(), at.last, self.table.chars(kept[k]), false, r, b).0;
        }
        for k in 0..m {
            let whole = rows_[k * stride + n];
            if whole < Costs::MOST && lp + lps[k] - whole > self.floor {
                let s = format!("{word}{}", string_of(self.table.chars(kept[k])));
                if s != self.target.typed {
                    let mut p = path.to_vec();
                    p.push(kept[k]);
                    self.out.offer(Candidate { word: s, path: p, lp: lp + lps[k], cost: whole });
                }
            }
        }
        Ok(Some(Looked { ids: kept, lps, rows: rows_, before, last }))
    }
}

/// The index of the first least value.
fn argmin(v: &[f64]) -> usize {
    let mut best = 0;
    for (i, &x) in v.iter().enumerate() {
        if x < v[best] {
            best = i;
        }
    }
    best
}

/// The ids of two ascending lists, each once, ascending (`np.union1d`).
fn union(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len() + b.len());
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        let next = match (a.get(i), b.get(j)) {
            (Some(&x), Some(&y)) if x == y => {
                i += 1;
                j += 1;
                x
            }
            (Some(&x), Some(&y)) if x < y => {
                i += 1;
                x
            }
            (Some(&x), None) => {
                i += 1;
                x
            }
            (_, Some(&y)) => {
                j += 1;
                y
            }
            (None, None) => break,
        };
        out.push(next);
    }
    out
}

/// A word begun in the search for words of several tokens.
struct Begun {
    neg: f64,
    seq: u64,
    path: Vec<u32>,
    lp: f64,
    at: Aligned,
    word: String,
    kind: Begin,
}

impl PartialEq for Begun {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Begun {}
impl PartialOrd for Begun {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Begun {
    /// The heap pops the greatest: the one with the least `neg`, then the earliest.
    fn cmp(&self, other: &Self) -> Ordering {
        other.neg.partial_cmp(&self.neg).unwrap_or(Ordering::Equal).then(other.seq.cmp(&self.seq))
    }
}

/// The words near the typed one that the rows find likely, best first. `typed_lp`: the typed word's own log-probability.
pub fn candidates(
    rows: &mut dyn Rows,
    table: &CharTable,
    encode: &mut dyn FnMut(&str) -> Vec<u32>,
    target: &Target,
    typed_lp: f64,
    cancel: Option<Cancel>,
) -> Result<Vec<Candidate>> {
    let typed = chars_of(&target.typed);
    let w = TypedWord::new(&typed);
    let n = w.n;
    let floor = (typed_lp - NEAR).max(DEEPEST);
    let (path0, lp0, kind0) = start_of(rows, encode, &target.lead)?;
    let mut s = Search { table, target, w, floor, out: Out::default() };
    let start = s.w.start();
    s.look(rows, &path0, lp0, &start, "", &table.words(kind0, &typed))?;
    let mut best = s.out.best();
    // nothing good of one token: words of several, best first
    if n >= 4 && best - SLIP < typed_lp + GOOD {
        let mut heap = BinaryHeap::new();
        heap.push(Begun { neg: -lp0, seq: 0, path: path0, lp: lp0, at: start, word: String::new(), kind: kind0 });
        let (mut seq, mut steps) = (0u64, 0usize);
        while !heap.is_empty() && steps <= STEPS {
            if cancel.is_some_and(|c| c()) {
                break;
            }
            let Some(Begun { neg, path, lp, at, word, kind, .. }) = heap.pop() else { break };
            if steps > 0 && (-neg < floor || -neg < best - 1.0) {
                break;
            }
            steps += 1;
            let rest: &[char] = if word.is_empty() { &typed } else { &typed[argmin(&at.row).saturating_sub(1)..] };
            let mut ids = table.beginnings(kind, rest);
            if !word.is_empty() {
                ids = union(&ids, &table.words(kind, rest));
            }
            let Some(found) = s.look(rows, &path, lp, &at, &word, &ids)? else { continue };
            let stride = n + 1;
            let m = found.ids.len();
            let (mut least, mut left, mut bound) = (vec![0.0; m], vec![0usize; m], vec![0.0; m]);
            for k in 0..m {
                let r = &found.rows[k * stride..(k + 1) * stride];
                let a = argmin(r);
                (least[k], left[k]) = (r[a], n - a);
                bound[k] = lp + found.lps[k] - least[k] - REST * left[k] as f64;
            }
            let mut on: Vec<usize> =
                (0..m).filter(|&k| left[k] > 0 && least[k] < Costs::MOST - 3.0 && lp + found.lps[k] - least[k] > floor).collect();
            on.sort_by(|&a, &b| bound[b].partial_cmp(&bound[a]).unwrap_or(Ordering::Equal));
            for &k in on.iter().take(40) {
                seq += 1;
                let mut p = path.clone();
                p.push(found.ids[k]);
                let aligned = Aligned {
                    row: found.rows[k * stride..(k + 1) * stride].to_vec(),
                    before: Some(found.before[k * stride..(k + 1) * stride].to_vec()),
                    last: found.last[k],
                };
                heap.push(Begun {
                    neg: -bound[k],
                    seq,
                    path: p,
                    lp: lp + found.lps[k],
                    at: aligned,
                    word: format!("{word}{}", string_of(table.chars(found.ids[k]))),
                    kind: Begin::GoesOn,
                });
            }
            best = s.out.best();
        }
    }
    let mut list = s.out.list;
    list.sort_by(|a, b| b.score().partial_cmp(&a.score()).unwrap_or(Ordering::Equal));
    Ok(list)
}

// ---- how sure ------------------------------------------------------------------------------------------------------------------

const FEATURES: [&str; 9] = ["odds", "typed", "cost", "typed_one_token", "one_token", "length", "margin", "capital", "small_odds"];

/// The regression's inputs, in the order of `FEATURES`. `other`: the next candidate's log-probability less its cost; `small_odds`: the
/// small model's odds less the language model's (`None` without the language model: 0).
pub fn features(
    target: &Target,
    n_typed: usize,
    typed_lp: f64,
    best: &Candidate,
    best_lp: f64,
    other: Option<f64>,
    small_odds: Option<f64>,
) -> [f64; 9] {
    let odds = best_lp - best.cost - SLIP - typed_lp;
    let margin = other.map_or(8.0, |o| best_lp - best.cost - o);
    let clamp = |x: f64, lo: f64, hi: f64| x.max(lo).min(hi);
    [
        clamp(odds, -30.0, 30.0),
        clamp(typed_lp, -30.0, 0.0),
        best.cost,
        (n_typed == 1) as u8 as f64,
        (best.path.len() == 1) as u8 as f64,
        clamp(target.typed.chars().count() as f64, 0.0, 12.0),
        clamp(margin, 0.0, 8.0),
        first_is_upper(&target.typed) as u8 as f64,
        clamp(small_odds.map_or(0.0, |s| s - odds), -10.0, 10.0),
    ]
}

/// One logistic regression of typo.json.
#[derive(Clone, Debug)]
pub struct PlanFit {
    pub w: Vec<f64>,
    pub b: f64,
    /// The chance from which a fix of a finished word shows.
    pub show: f64,
    /// The chance from which a fix of a word still being typed shows.
    pub open: f64,
}

/// The logistic regressions of typo.json, by plan (`both`: the small model and the large one; `small`: the small model alone), and the
/// chance from which a fix shows.
#[derive(Clone, Debug, Default)]
pub struct Scorer {
    pub plans: HashMap<String, PlanFit>,
    /// Common misspellings (English): the word typed wrong, in lower case, and the right one.
    pub listed: HashMap<String, String>,
}

impl Scorer {
    /// The regressions and the misspellings that come with the engine.
    pub fn bundled() -> Scorer {
        Scorer::from_json(include_str!("data/typo.json"), include_str!("data/misspellings.json"))
            .expect("the bundled typo.json and misspellings.json are valid")
    }

    /// The bundled regressions with another list of misspellings (misspellings.json's form): for tests held to answers made with an
    /// older list.
    pub fn bundled_with(misspellings: &str) -> Result<Scorer> {
        Scorer::from_json(include_str!("data/typo.json"), misspellings)
    }

    /// Read typo.json and misspellings.json; refused when typo.json is of other features than this engine computes.
    pub fn from_json(typo: &str, misspellings: &str) -> Result<Scorer> {
        let d: serde_json::Value = serde_json::from_str(typo)?;
        let feats: Vec<&str> = d["features"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default();
        if feats != FEATURES {
            return Err(Error::Model("typo.json is of other features than this engine computes".into()));
        }
        let mut plans = HashMap::new();
        let bad = || Error::Model("typo.json: a plan lacks its weights or thresholds".into());
        for (name, p) in d["plans"].as_object().ok_or_else(bad)? {
            let w = p["w"].as_array().ok_or_else(bad)?.iter().map(|x| x.as_f64().ok_or_else(bad)).collect::<Result<Vec<f64>>>()?;
            let get = |k: &str| p[k].as_f64().ok_or_else(bad);
            plans.insert(name.clone(), PlanFit { w, b: get("b")?, show: get("show")?, open: get("open")? });
        }
        let m: serde_json::Value = serde_json::from_str(misspellings)?;
        let listed = m["words"]
            .as_object()
            .map(|o| o.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect())
            .unwrap_or_default();
        Ok(Scorer { plans, listed })
    }

    /// The right word for a common misspelling, in English text or where no language was guessed.
    pub fn right_for(&self, typed: &str, lang: Option<&str>) -> Option<&str> {
        if !matches!(lang, None | Some("eng_Latn")) {
            return None;
        }
        self.listed.get(&typed.to_lowercase()).map(String::as_str).filter(|w| !w.is_empty())
    }

    /// The chance that a word is wrong and the candidate right, from the features (0 for a plan the file does not have).
    pub fn chance(&self, plan: &str, x: &[f64]) -> f64 {
        let Some(p) = self.plans.get(plan) else { return 0.0 };
        let z = p.b + p.w.iter().zip(x).fold(0.0, |s, (w, v)| s + w * v);
        1.0 / (1.0 + (-z.clamp(-30.0, 30.0)).exp())
    }

    /// The chance from which a fix shows (above 1 for a plan the file does not have: nothing shows).
    pub fn shows(&self, plan: &str, open: bool) -> f64 {
        self.plans.get(plan).map_or(2.0, |p| if open { p.open } else { p.show })
    }
}

/// Whether the two differ in nothing but accents (and case).
pub fn accents_only(word: &str, typed: &str) -> bool {
    word.chars().count() == typed.chars().count() && word.chars().zip(typed.chars()).all(|(a, b)| base_char(a) == base_char(b))
}

/// Whether the text so far has no accent at all: someone who writes without them has not mistyped a word that lacks one.
pub fn unaccented_writer(before: &str) -> bool {
    !before.chars().rev().take(600).any(|c| {
        if !is_word_char(c) || APOSTROPHES.contains(&c) {
            return false;
        }
        let mut low = c.to_lowercase();
        !matches!((low.next(), low.next()), (Some(x), None) if x == base_char(c))
    })
}

/// The candidate in the typed word's case: a first capital is kept, and a capital the place does not ask for is not put in.
pub fn dress(word: &str, typed: &str) -> String {
    if first_is_upper(typed) && !first_is_upper(word) {
        let mut it = word.chars();
        let head: String = it.next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
        return head + it.as_str();
    }
    word.to_string()
}

// ---- finding a fix ----------------------------------------------------------------------------------------------------------------

/// What the models read and the engine needs to look for a fix.
pub struct Words<'a> {
    pub table: &'a CharTable,
    pub index: &'a dyn Index,
    /// Text to the language model's ids.
    pub encode: &'a mut dyn FnMut(&str) -> Vec<u32>,
    pub scorer: &'a Scorer,
    pub cancel: Option<Cancel<'a>>,
    /// The text's language, when it was guessed.
    pub lang: Option<&'a str>,
}

/// What was worked out on the way to an answer (for tests, and to see why a fix was not made); a field is `None` where the work did not
/// get that far.
#[derive(Clone, Debug, Default)]
pub struct Trace {
    pub typed_small: Option<f64>,
    pub tokens: Option<usize>,
    /// Each candidate looked at: its word, cost and log-probability.
    pub found: Option<Vec<(String, f64, f64)>>,
    pub x: Option<Vec<f64>>,
    pub plan: Option<&'static str>,
    pub chance: Option<f64>,
    pub word: Option<String>,
    pub exact: Option<f64>,
}

/// Is this finished word typed wrong? `small`, `large`: the rows of the small model and of the large one after the text before the word
/// (the whitespace before it not included); `large` is `None` without the large model.
pub fn check_word(small: &mut dyn Rows, large: Option<&mut dyn Rows>, w: &mut Words, t: &Target) -> Result<Option<Fix>> {
    check_word_traced(small, large, w, t, &mut Trace::default())
}

pub fn check_word_traced(
    small: &mut dyn Rows,
    large: Option<&mut dyn Rows>,
    w: &mut Words,
    t: &Target,
    trace: &mut Trace,
) -> Result<Option<Fix>> {
    let ending = Ending::new(w.index, &mut *w.encode, &t.tail);
    let ids = (w.encode)(&format!("{}{}", t.lead, t.typed));
    let typed_small = path_lp(small, &ids, Some(&ending))?;
    let listed = w.scorer.right_for(&t.typed, w.lang);
    trace.typed_small = Some(typed_small);
    trace.tokens = Some(ids.len());
    if typed_small > LIKELY && listed.is_none() {
        return Ok(None);
    }
    let low = t.typed.to_lowercase();
    let mut found: Vec<Candidate> = candidates(small, w.table, &mut *w.encode, t, typed_small, w.cancel)?
        .into_iter()
        .filter(|c| c.word.to_lowercase() != low && !(t.plain && accents_only(&c.word, &t.typed)))
        .collect();
    if let Some(listed) = listed {
        let word = dress(listed, &t.typed);
        let path = (w.encode)(&format!("{}{word}", t.lead));
        let lp = path_lp(small, &path, None)?;
        let lower = word.to_lowercase();
        found.retain(|c| c.word.to_lowercase() != lower);
        found.insert(0, Candidate { word, path, lp, cost: -(SLIP + LISTED) });
    } else if found.first().is_none_or(|c| c.score() - SLIP - typed_small < LOOK - 2.0) {
        return Ok(None);
    }
    found.truncate(SCORED + 1);
    let mut small_lp = Vec::new();
    for c in &found {
        small_lp.push(path_lp(small, &c.path, Some(&ending))?);
    }
    let small_odds: Vec<f64> = small_lp.iter().zip(&found).map(|(lp, c)| lp - c.cost - SLIP - typed_small).collect();
    trace.found = Some(found.iter().zip(&small_lp).map(|(c, lp)| (c.word.clone(), c.cost, *lp)).collect());
    if small_odds.iter().copied().fold(f64::NEG_INFINITY, f64::max) < LOOK && listed.is_none() {
        return Ok(None);
    }
    let (mut plan, mut typed_lp, mut lps) = ("small", typed_small, small_lp);
    let has_large = large.is_some();
    if let Some(large) = large {
        plan = "both";
        typed_lp = path_lp(large, &ids, Some(&ending))?;
        lps = Vec::new();
        for (i, c) in found.iter().enumerate() {
            lps.push(if i < SCORED { path_lp(large, &c.path, Some(&ending))? } else { -60.0 });
        }
    }
    let mut order: Vec<usize> = (0..found.len()).collect();
    order.sort_by(|&a, &b| (-(lps[a] - found[a].cost)).partial_cmp(&-(lps[b] - found[b].cost)).unwrap_or(Ordering::Equal));
    let i = order[0];
    let other = order[1..].iter().map(|&j| lps[j] - found[j].cost).reduce(f64::max);
    let x = features(t, ids.len(), typed_lp, &found[i], lps[i], other, has_large.then(|| small_odds[i]));
    let p = w.scorer.chance(plan, &x);
    trace.x = Some(x.to_vec());
    trace.plan = Some(plan);
    trace.chance = Some(p);
    trace.word = Some(found[i].word.clone());
    if p < w.scorer.shows(plan, false).max(if t.name { NAME } else { 0.0 }) {
        return Ok(None);
    }
    let word = dress(&found[i].word, &t.typed);
    Ok(if word.to_lowercase() == low { None } else { Some(Fix { word, conf: p }) })
}

// ---- a word still being typed ------------------------------------------------------------------------------------------------

/// The letters a word needs before it is looked at while it is typed.
pub const OPEN_LETTERS: usize = 4;
pub const OPEN_ROWS: usize = 4;
/// What a letter still to come is taken to cost, when the beginnings of a word are added up.
const OPEN_REST: f64 = 1.2;
/// One slip.
const OPEN_COST: f64 = 9.0;
/// How much likelier (log) than every word that begins with exactly those letters.
const OPEN_MARGIN: f64 = 1.0;

/// A split of the bytes of a word into tokens still to be read.
struct Split {
    neg: f64,
    seq: u64,
    mass: f64,
    path: Vec<u32>,
    /// Where the bytes still to match begin in the whole.
    from: usize,
}

impl PartialEq for Split {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Split {}
impl PartialOrd for Split {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Split {
    fn cmp(&self, other: &Self) -> Ordering {
        other.neg.partial_cmp(&self.neg).unwrap_or(Ordering::Equal).then(other.seq.cmp(&self.seq))
    }
}

/// The chance of any word that begins with exactly these bytes (the whitespace before it first), over the likeliest ways to split them
/// into tokens: the ones that have the most letters behind them first.
pub fn beginning_mass(rows: &mut dyn Rows, index: &dyn Index, r: &[u8], max_rows: usize) -> Result<f64> {
    let n_lead = r.iter().position(|b| !b" \t\n\r\x0b\x0c".contains(b)).unwrap_or(r.len());
    let mut heap = BinaryHeap::new();
    heap.push(Split { neg: 0.0, seq: 0, mass: 1.0, path: Vec::new(), from: 0 });
    let (mut total, mut seq, mut max_rows) = (0.0, 0u64, max_rows);
    while max_rows > 0 {
        let Some(Split { mass, path, from, .. }) = heap.pop() else { break };
        max_rows -= 1;
        let row = rows.row(&path)?;
        let left = &r[from..];
        let range = index.range_for(left);
        if range.end > range.start {
            total += mass * sum_at(&row, &index.sorted_ids()[range]);
        }
        for n in 1..left.len() {
            for &t in index.by_bytes(&left[..n]) {
                if path.is_empty() && index.ws_only(t) && n == n_lead && left.first() == Some(&b' ') {
                    continue; // a lone space before a letter is never how a word is written
                }
                let m = mass * chance_at(&row, t);
                if m > 1e-14 {
                    seq += 1;
                    let mut p = path.clone();
                    p.push(t);
                    heap.push(Split { neg: -(m.ln() - OPEN_REST * (left.len() - n) as f64), seq, mass: m, path: p, from: from + n });
                }
            }
        }
    }
    Ok(total)
}

/// (the whole word, the chance of its end, the path) after a token that may be only its beginning: greedy to the word's end.
pub fn finish(
    rows: &mut dyn Rows,
    table: &CharTable,
    index: &dyn Index,
    path: &[u32],
    word: &str,
    max_tokens: usize,
) -> Result<(String, f64, Vec<u32>)> {
    let (mut p, mut word, mut path) = (1.0, word.to_string(), path.to_vec());
    for _ in 0..max_tokens {
        let row = rows.row(&path)?;
        let arg = argmax(&row) as u32;
        if index.ends_word(arg) || table.length(arg) == 0 || index.token(arg).is_some_and(|b| b.first() == Some(&b' ')) {
            return Ok((word, p * sum_at(&row, index.ends_ids()), path));
        }
        p *= chance_at(&row, arg);
        word.push_str(&string_of(table.chars(arg)));
        path.push(arg);
    }
    Ok((word, 0.0, path))
}

/// Is this word, still being typed, typed wrong so far? The whole word it was going to be, when one that begins nearly so is much likelier
/// than every word that begins exactly so.
pub fn check_open(small: &mut dyn Rows, large: Option<&mut dyn Rows>, w: &mut Words, t: &Target) -> Result<Option<Fix>> {
    check_open_traced(small, large, w, t, &mut Trace::default())
}

pub fn check_open_traced(
    small: &mut dyn Rows,
    large: Option<&mut dyn Rows>,
    w: &mut Words,
    t: &Target,
    trace: &mut Trace,
) -> Result<Option<Fix>> {
    if w.scorer.right_for(&t.typed, w.lang).is_some() {
        // the whole of a common misspelling already
        return check_word_traced(small, large, w, t, trace);
    }
    let r = format!("{}{}", t.lead, t.typed).into_bytes();
    let (path0, lp0, kind) = start_of(small, &mut *w.encode, &t.lead)?;
    let exact = log(beginning_mass(small, w.index, &r, OPEN_ROWS)?);
    trace.exact = Some(exact);
    if exact > LIKELY {
        return Ok(None);
    }
    let typed = chars_of(&t.typed);
    let mut tw = TypedWord::new(&typed);
    let longer = w.table.longer(kind, &typed);
    let row = small.row(&path0)?;
    let threshold = (exact.max(DEEPEST) + SLIP - lp0).exp() as f32;
    let (mut ids, mut lps) = (Vec::new(), Vec::new());
    for &id in &longer {
        let chance = row.get(id as usize).copied().unwrap_or(0.0);
        if chance > threshold {
            ids.push(id);
            lps.push((chance as f64).ln());
        }
    }
    if ids.is_empty() {
        return Ok(None);
    }
    let start = tw.start();
    let n = tw.n;
    let mut reached = Vec::with_capacity(ids.len());
    let (mut scratch_row, mut scratch_before) = (vec![0.0; n + 1], vec![0.0; n + 1]);
    for &id in &ids {
        let (_, re) = advance_into(&mut tw, &start.row, None, start.last, w.table.chars(id), true, &mut scratch_row, &mut scratch_before);
        reached.push(re);
    }
    let score: Vec<f64> = (0..ids.len()).map(|i| lp0 + lps[i] - reached[i] - SLIP).collect();
    let mut ok: Vec<usize> =
        (0..ids.len()).filter(|&i| reached[i] > 0.5 && reached[i] <= OPEN_COST && score[i] > exact + OPEN_MARGIN).collect();
    if ok.is_empty() {
        return Ok(None);
    }
    ok.sort_by(|&a, &b| score[b].partial_cmp(&score[a]).unwrap_or(Ordering::Equal));
    ok.truncate(4);
    if w.cancel.is_some_and(|c| c()) {
        return Ok(None);
    }
    let mut found: Vec<(String, Vec<u32>, f64, f64)> = Vec::new();
    for &i in ok.iter().take(SCORED) {
        let mut path = path0.clone();
        path.push(ids[i]);
        let (word, end, full) = finish(small, w.table, w.index, &path, &string_of(w.table.chars(ids[i])), 4)?;
        found.push((word, full, reached[i], lp0 + lps[i] + log(end)));
    }
    let mut total = exact.min(0.0).exp() + score.iter().map(|s| s.exp()).sum::<f64>();
    let mut plan = "small";
    if let Some(large) = large {
        plan = "both";
        let exact_large = beginning_mass(large, w.index, &r, OPEN_ROWS)?;
        let row = large.row(&path0)?;
        let base = if path0.is_empty() { 0.0 } else { path_lp(large, &path0, None)? };
        total = exact_large + ok.iter().map(|&i| (base + log(chance_at(&row, ids[i])) - reached[i] - SLIP).exp()).sum::<f64>();
        for f in &mut found {
            let end = sum_at(&large.row(&f.1)?, w.index.ends_ids());
            f.3 = path_lp(large, &f.1, None)? + log(end);
        }
    }
    let mut best = 0;
    for (i, f) in found.iter().enumerate() {
        if f.3 - f.2 > found[best].3 - found[best].2 {
            best = i;
        }
    }
    let best = &found[best];
    let p = (best.3 - best.2 - SLIP).exp() / total.max(1e-300);
    trace.chance = Some(p);
    trace.word = Some(best.0.clone());
    trace.plan = Some(plan);
    trace.found = Some(found.iter().map(|f| (f.0.clone(), f.2, f.3)).collect());
    if p < w.scorer.shows(plan, true).max(if t.name { NAME } else { 0.0 }) {
        return Ok(None);
    }
    let word = dress(&best.0, &t.typed);
    let n_typed = typed.len();
    if word.to_lowercase().starts_with(&t.typed.to_lowercase()) || (t.plain && accents_only(take_chars(&word, n_typed), &t.typed)) {
        return Ok(None);
    }
    Ok(Some(Fix { word, conf: p.min(1.0) }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rows::Row;
    use std::sync::Arc;

    // ---- a stand-in for tokbytes::PrefixIndex (port of tokbytes.py), and hand-made rows ----------------------------------------
    struct TestIndex {
        tb: Vec<Option<Vec<u8>>>,
        keys: Vec<Vec<u8>>,
        sorted: Vec<u32>,
        by: HashMap<Vec<u8>, Vec<u32>>,
        ws_only: Vec<bool>,
        ends_word: Vec<bool>,
        ends: Vec<u32>,
    }

    fn starts_with_whitespace(b: &[u8]) -> bool {
        let Some(&f) = b.first() else { return false };
        if b" \t\n\r\x0b\x0c".contains(&f) {
            return true;
        }
        if f < 0x80 {
            return false;
        }
        for n in [2, 3] {
            if let Some(s) = b.get(..n).and_then(|x| std::str::from_utf8(x).ok()) {
                return s.chars().next().is_some_and(is_space);
            }
        }
        false
    }

    impl TestIndex {
        fn new(tb: Vec<Option<Vec<u8>>>, end_ids: &[u32]) -> Self {
            let mut pairs: Vec<(Vec<u8>, u32)> = tb.iter().enumerate().filter_map(|(i, b)| b.clone().map(|b| (b, i as u32))).collect();
            pairs.sort();
            let keys = pairs.iter().map(|p| p.0.clone()).collect();
            let sorted = pairs.iter().map(|p| p.1).collect();
            let mut by: HashMap<Vec<u8>, Vec<u32>> = HashMap::new();
            for (b, i) in &pairs {
                by.entry(b.clone()).or_default().push(*i);
            }
            let ws_only =
                tb.iter().map(|b| b.as_ref().is_some_and(|b| !b.is_empty() && b.iter().all(|x| b" \t\n\r\x0b\x0c".contains(x)))).collect();
            let mut ends_word: Vec<bool> = tb.iter().map(|b| b.as_deref().is_some_and(starts_with_whitespace)).collect();
            for &i in end_ids {
                if (i as usize) < ends_word.len() {
                    ends_word[i as usize] = true;
                }
            }
            let ends = (0..ends_word.len() as u32).filter(|&i| ends_word[i as usize]).collect();
            TestIndex { tb, keys, sorted, by, ws_only, ends_word, ends }
        }
    }

    impl Index for TestIndex {
        fn range_for(&self, r: &[u8]) -> Range<usize> {
            let lo = self.keys.partition_point(|k| k.as_slice() < r);
            let mut upper = r.to_vec();
            while upper.last() == Some(&0xff) {
                upper.pop();
            }
            let Some(last) = upper.last_mut() else { return lo..self.keys.len() };
            *last += 1;
            lo..self.keys.partition_point(|k| k.as_slice() < upper.as_slice())
        }
        fn sorted_ids(&self) -> &[u32] {
            &self.sorted
        }
        fn by_bytes(&self, b: &[u8]) -> &[u32] {
            self.by.get(b).map_or(&[], |v| v.as_slice())
        }
        fn ws_only(&self, id: u32) -> bool {
            self.ws_only.get(id as usize).copied().unwrap_or(false)
        }
        fn ends_word(&self, id: u32) -> bool {
            self.ends_word.get(id as usize).copied().unwrap_or(false)
        }
        fn ends_ids(&self) -> &[u32] {
            &self.ends
        }
        fn token(&self, id: u32) -> Option<&[u8]> {
            self.tb.get(id as usize).and_then(|b| b.as_deref())
        }
    }

    const WORDS: [&str; 46] = [
        " the",
        " then",
        " they",
        " receive",
        " rec",
        " recipe",
        " re",
        " Re",
        "ceive",
        "ie",
        "ve",
        "ive",
        "ei",
        "cieve",
        " environ",
        "ment",
        "iron",
        " en",
        "vir",
        "o",
        " is",
        " a",
        " of",
        " and",
        " café",
        " cafe",
        " hello",
        " world",
        " wor",
        "ld",
        " more",
        " είναι",
        " ειναι",
        " ειν",
        "αι",
        " ",
        "\n",
        ".",
        ",",
        " .",
        " (",
        "the",
        "then",
        "ing",
        "s",
        "x",
    ];

    struct Fixture {
        tokens: Vec<Vec<u8>>,
        id: HashMap<String, u32>,
        index: TestIndex,
        table: CharTable,
    }

    impl Fixture {
        fn new() -> Self {
            let mut tokens: Vec<Vec<u8>> = WORDS.iter().map(|w| w.as_bytes().to_vec()).collect();
            tokens.extend(('a'..='z').map(|c| c.to_string().into_bytes()));
            tokens.push("é".as_bytes().to_vec());
            tokens.push("π".as_bytes().to_vec());
            let mut id = HashMap::new();
            for (i, t) in tokens.iter().enumerate() {
                id.entry(String::from_utf8(t.clone()).unwrap()).or_insert(i as u32);
            }
            let index = TestIndex::new(tokens.iter().cloned().map(Some).collect(), &[]);
            let table = CharTable::from_tokens(tokens.len(), |i| Some(tokens[i as usize].as_slice()));
            Fixture { tokens, id, index, table }
        }

        fn v(&self) -> usize {
            self.tokens.len()
        }

        fn id(&self, n: &str) -> u32 {
            self.id[n]
        }

        /// Greedy longest match over the tokens' bytes.
        fn encode(&self, text: &str) -> Vec<u32> {
            let data = text.as_bytes();
            let (mut out, mut at) = (Vec::new(), 0);
            while at < data.len() {
                let mut hit = false;
                for n in (1..=(data.len() - at).min(16)).rev() {
                    if let Some(i) = std::str::from_utf8(&data[at..at + n]).ok().and_then(|s| self.id.get(s)) {
                        out.push(*i);
                        at += n;
                        hit = true;
                        break;
                    }
                }
                if !hit {
                    at += 1;
                }
            }
            out
        }
    }

    /// rows(path) -> a vector of probabilities over the tokens: `default` for each, but what was set for that path.
    struct Hand<'f> {
        f: &'f Fixture,
        default: f32,
        set: HashMap<Vec<u32>, Vec<(u32, f32)>>,
        calls: Vec<Vec<u32>>,
    }

    impl<'f> Hand<'f> {
        fn new(f: &'f Fixture) -> Self {
            Hand { f, default: 1e-4, set: HashMap::new(), calls: Vec::new() }
        }
        fn default(mut self, d: f32) -> Self {
            self.default = d;
            self
        }
        /// After the tokens of `path`, these tokens have these chances.
        fn at(mut self, path: &[&str], probs: &[(&str, f32)]) -> Self {
            let p = path.iter().map(|n| self.f.id(n)).collect();
            self.set.insert(p, probs.iter().map(|(k, v)| (self.f.id(k), *v)).collect());
            self
        }
    }

    impl Rows for Hand<'_> {
        fn row(&mut self, path: &[u32]) -> Result<Row> {
            self.calls.push(path.to_vec());
            let mut row = vec![self.default; self.f.v()];
            for &(i, v) in self.set.get(path).map_or(&[][..], |v| v.as_slice()) {
                row[i as usize] = v;
            }
            Ok(Arc::from(row))
        }
    }

    /// Make the tokens one after another likely (0.9 each), and what comes after them (`then`, else a space).
    fn phrase<'f>(mut rows: Hand<'f>, names: &[&str], then: Option<&str>) -> Hand<'f> {
        for k in 0..names.len() {
            rows = rows.at(&names[..k], &[(names[k], 0.9)]);
        }
        rows.at(names, &[(then.unwrap_or(" "), 0.9)])
    }

    fn plan(show: f64, open: f64) -> PlanFit {
        let mut w = vec![0.0; 9];
        w[0] = 1.0;
        PlanFit { w, b: 0.0, show, open }
    }

    /// The chance is the logistic of the odds: the stand-in for typo.json, which is fitted again from time to time.
    fn scorer(small: PlanFit, both: PlanFit) -> Scorer {
        Scorer { plans: HashMap::from([("small".to_string(), small), ("both".to_string(), both)]), listed: HashMap::new() }
    }

    fn tgt(typed: &str, lead: &str, tail: &str, open: bool, plain: bool) -> Target {
        Target { start: lead.len(), typed: typed.into(), lead: lead.into(), tail: tail.into(), open, plain, name: false }
    }

    fn t(typed: &str) -> Target {
        tgt(typed, " ", "", false, true)
    }

    fn run_word(
        f: &Fixture,
        sc: &Scorer,
        small: &mut Hand,
        large: Option<&mut Hand>,
        target: &Target,
        lang: Option<&str>,
    ) -> (Option<Fix>, Trace) {
        let mut enc = |s: &str| f.encode(s);
        let mut w = Words { table: &f.table, index: &f.index, encode: &mut enc, scorer: sc, cancel: None, lang };
        let mut trace = Trace::default();
        let fix = check_word_traced(small, large.map(|l| l as &mut dyn Rows), &mut w, target, &mut trace).unwrap();
        (fix, trace)
    }

    fn run_open(f: &Fixture, sc: &Scorer, small: &mut Hand, large: Option<&mut Hand>, target: &Target) -> (Option<Fix>, Trace) {
        let mut enc = |s: &str| f.encode(s);
        let mut w = Words { table: &f.table, index: &f.index, encode: &mut enc, scorer: sc, cancel: None, lang: None };
        let mut trace = Trace::default();
        let fix = check_open_traced(small, large.map(|l| l as &mut dyn Rows), &mut w, target, &mut trace).unwrap();
        (fix, trace)
    }

    fn cands(f: &Fixture, rows: &mut Hand, target: &Target, typed_lp: f64, cancel: Option<Cancel>) -> Vec<Candidate> {
        let mut enc = |s: &str| f.encode(s);
        candidates(rows, &f.table, &mut enc, target, typed_lp, cancel).unwrap()
    }

    // ---- which word ----
    fn look(before: &str, after: &str, apart: bool, typing: bool) -> Option<(String, usize, String, String, bool)> {
        // the start in characters, as the Python tests count it
        word_at(before, after, apart, typing).map(|t| (t.typed, before[..t.start].chars().count(), t.lead, t.tail, t.open))
    }

    fn want(typed: &str, start: usize, lead: &str, tail: &str, open: bool) -> Option<(String, usize, String, String, bool)> {
        Some((typed.into(), start, lead.into(), tail.into(), open))
    }

    #[test]
    fn the_word_at_the_end_of_the_text() {
        assert_eq!(look("hello wrld", "", false, true), want("wrld", 6, " ", "", true));
        assert_eq!(
            look("hello wrld", "", false, false),
            want("wrld", 6, " ", "", false),
            "the caret only rests there: it is no word being typed"
        );
        assert_eq!(look("hello", "", false, true), want("hello", 0, "", "", true));
        assert_eq!(look("line\nwrld", "", false, true), want("wrld", 5, "\n", "", true));
        assert_eq!(look("line\n\nwrld", "", false, true), want("wrld", 6, "\n\n", "", true));
    }

    #[test]
    fn after_a_space_or_punctuation_the_word_before_is_looked_at_and_is_finished() {
        assert_eq!(look("hello wrld ", "", false, true), want("wrld", 6, " ", " ", false));
        assert_eq!(look("hello wrld  ", "", false, true), want("wrld", 6, " ", "  ", false));
        assert_eq!(look("hello wrld. ", "", false, true), want("wrld", 6, " ", ". ", false));
        assert_eq!(look("hello wrld, ", "", false, true), want("wrld", 6, " ", ", ", false));
        assert_eq!(look("hello wrld.", "", false, true), want("wrld", 6, " ", ".", false));
        assert_eq!(look("hello wrld ", "", false, false), want("wrld", 6, " ", " ", false));
        assert_eq!(look("hello \"wrld\"", "", false, true), want("wrld", 7, " \"", "\"", false));
        assert_eq!(look("hello (wrld)", "", false, true), want("wrld", 7, " (", ")", false));
    }

    #[test]
    fn inside_a_word_it_is_the_whole_word() {
        assert_eq!(look("hello wr", "ld more", false, true), want("wrld", 6, " ", " more", false));
        assert_eq!(look("hello wr", "ld", false, true), want("wrld", 6, " ", "", false));
        assert_eq!(look("hello wr", "ld", false, false), want("wrld", 6, " ", "", false));
        assert_eq!(look("hello wrld", "ld", false, true), want("wrldld", 6, " ", "", false));
        assert_eq!(
            look("hello wr", " more", false, true),
            want("wr", 6, " ", " more", true),
            "a space after the caret: the word ends there"
        );
    }

    #[test]
    fn apart_the_letters_after_the_caret_are_another_word() {
        assert_eq!(look("hello wr", "ld more", true, true), want("wr", 6, " ", " ld more", true));
        assert_eq!(look("hello wr", "ld more", true, false), want("wr", 6, " ", " ld more", false));
        assert_eq!(look("hello wr", " more", true, true), want("wr", 6, " ", "  more", true));
        assert_eq!(look("hello wrld", "ld", true, true), want("wrld", 6, " ", " ld", true));
    }

    #[test]
    fn a_quotation_mark_is_not_part_of_the_word() {
        assert_eq!(look("'quoted'", "", false, false), want("quoted", 1, "'", "'", false));
        assert_eq!(look("'quoted", "", false, true), want("quoted", 1, "'", "", true));
        assert_eq!(look("it's", "", false, true), want("it's", 0, "", "", true), "an apostrophe inside stays");
        assert_eq!(look("it's", "", false, false), want("it's", 0, "", "", false));
        assert_eq!(
            look("'quoted'", "", false, true),
            want("quoted'", 1, "'", "", true),
            "one being typed may go on: the last mark may be an apostrophe"
        );
    }

    #[test]
    fn a_caret_between_two_apostrophes_before_a_word_is_no_crash() {
        for (before, after) in [("say '", "'hello"), ("’", "'é!"), ("a ’", "’word")] {
            let t = word_at(before, after, false, true);
            assert!(t.is_none_or(|t| t.start <= before.len()), "{before} {after}");
        }
    }

    #[test]
    fn nothing_to_look_at() {
        for before in ["", "   ", "...", "hello ...", "123 ", "\n"] {
            assert!(word_at(before, "", false, true).is_none(), "{before:?}");
        }
    }

    fn check(before: &str, after: &str, apart: bool, typing: bool) -> bool {
        word_at(before, after, apart, typing).is_some_and(|t| worth(&t, before))
    }

    #[test]
    fn plain_words_are_worth_a_look() {
        for before in ["go wrld ", "wrld ", "go Wrld ", "go ab ", "go don't ", "καλημέρα ", "Hello. Teh ", "a\nb\nwrld ", "안녕하세요 "]
        {
            assert!(check(before, "", false, false), "{before}");
        }
        assert!(check(&format!("a {} ", "b".repeat(24)), "", false, false));
    }

    #[test]
    fn code_and_names_of_things_are_not() {
        let mut cases: Vec<String> =
            ["see file.py ", "see http://x ", "mail @name ", "go a/b ", "go HTTP ", "go camelCase ", "go wRld ", "go x ", "go a "]
                .iter()
                .map(|s| s.to_string())
                .collect();
        cases.push(format!("go {} ", "a".repeat(30)));
        cases.push(format!("go {} ", "a".repeat(25)));
        cases.extend(
            ["go wrld_foo ", "go foo.bar ", "a well-known ", "go -wrld ", "go x2 ", "go #tag ", "go $wrld ", "go ~/wrld "]
                .iter()
                .map(|s| s.to_string()),
        );
        for before in cases {
            assert!(!check(&before, "", false, false), "{before}");
        }
    }

    #[test]
    fn inside_backticks_or_a_code_block() {
        for before in ["go `wrld", "go `wrld ", "```\nwrld ", "```python\nx = 1\nwrld ", "`a`\n```\nwrld "] {
            assert!(!check(before, "", false, false), "{before:?}");
        }
        assert!(check("```\nfoo\n```\nwrld ", "", false, false), "the block is closed");
        assert!(check("go `x` and wrld ", "", false, false), "so is the span");
    }

    #[test]
    fn after_an_opening_bracket_or_quote_the_models_tokens_differ() {
        for before in ["go (wrld ", "go (wrld) ", "go \"wrld\" ", "go [wrld] ", "go {wrld ", "go “wrld” "] {
            assert!(!check(before, "", false, false), "{before}");
        }
    }

    #[test]
    fn the_word_goes_on_past_the_caret() {
        assert!(!check("see file", ".py", false, false), "a name with an extension");
        assert!(!check("see wr", "ld/b", false, false));
        assert!(check("see wrld", ". Next", false, false));
        assert!(check("see wrld", ", next", false, false));
        assert!(check("see wrld", "x", true, false), "apart: the letters after are another word");
    }

    #[test]
    fn scripts_written_without_spaces_are_left_alone() {
        for before in ["this is 中文 ", "これは日本語 ", "カタカナ ", "สวัสดี ", "ສະບາຍດີ ", "ជំរាបសួរ ", "မင်္ဂလာပါ ", "བཀྲ་ཤིས་ ", "ㄅㄆㄇ "]
        {
            assert!(!check(before, "", false, false), "{before}");
        }
        assert!(check("καλημέρα ", "", false, false) && check("привет ", "", false, false) && check("مرحبا ", "", false, false));
    }

    #[test]
    fn a_word_stuck_to_what_comes_after_is_not() {
        let mk = |tail: &str| Target {
            start: 0,
            typed: "wrld".into(),
            lead: String::new(),
            tail: tail.into(),
            open: false,
            plain: false,
            name: false,
        };
        assert!(!worth(&mk("x"), "wrld"));
        assert!(worth(&mk(" x"), "wrld"));
        assert!(worth(&mk("\nx"), "wrld"));
        assert!(!worth(&mk(")x"), "wrld"), "it goes on past the mark");
    }

    #[test]
    fn known_whole_words_only() {
        assert!(known("wrld", &["hello wrld there"], &[]));
        assert!(!known("wrld", &["hello wrlds"], &[]));
        assert!(!known("wrld", &["hello xwrld"], &[]));
        assert!(known("wrld", &["(wrld)"], &[]));
        assert!(known("wrld", &["wrld"], &[]));
        assert!(known("wrld", &["the wrld's"], &[]), "an apostrophe after it does not make it another word");
        assert!(known("don't", &["we don't"], &[]));
        assert!(known("ünï", &["à ünï à"], &[]));
    }

    #[test]
    fn known_others_once_the_persons_own_twice() {
        assert!(known("wrld", &["a wrld"], &[]));
        assert!(!known("wrld", &[], &["a wrld"]));
        assert!(known("wrld", &[], &["a wrld and wrld"]));
        assert!(known("wrld", &[], &["a wrld", "b wrld"]));
        assert!(!known("wrld", &[], &["a wrld", "b wrldx"]));
        assert!(known("wrld", &["a wrld"], &["b"]));
        assert!(!known("wrld", &[], &[]));
        assert!(!known("wrld", &["", "abc"], &["", "def"]));
        assert!(known("WRLD", &["a wrld"], &[]));
        assert!(known("Wrld", &[], &["wrld wrld"]));
        assert!(known("", &[" "], &[]) && !known("", &["abc"], &[]), "an empty word is found between characters and does not hang");
    }

    #[test]
    fn small_rules() {
        assert!(
            accents_only("café", "cafe") && accents_only("Cafe", "café") && accents_only("είναι", "ειναι") && accents_only("cafe", "cafe")
        );
        assert!(!accents_only("cafés", "cafe") && !accents_only("abc", "abd"));
        assert!(unaccented_writer("hello world") && unaccented_writer("") && unaccented_writer("don't, it’s"));
        assert!(!unaccented_writer("hello café") && !unaccented_writer("καλημέρα") && unaccented_writer("καλημερα"));
        assert!(unaccented_writer(&format!("é{}", "a".repeat(700))), "only the last 600 characters are read");
        assert!(!unaccented_writer(&format!("{}é", "a".repeat(100))));
        assert_eq!(dress("hello", "Helo"), "Hello");
        assert_eq!(dress("Hello", "helo"), "Hello", "a capital the place asks for stays");
        assert_eq!(dress("hello", "helo"), "hello");
        assert_eq!(dress("ελλάδα", "Ελαδα"), "Ελλάδα");
        assert_eq!(dress("", "Abc"), "");
    }

    #[test]
    fn python_string_rules() {
        assert!(
            py_isupper("ABC")
                && py_isupper("A1")
                && py_isupper("É")
                && !py_isupper("")
                && !py_isupper("1")
                && !py_isupper("Ab")
                && !py_isupper("ǅ")
        );
        assert!(first_is_upper("Éa") && !first_is_upper("éA") && !first_is_upper(""));
        assert!(is_w('_') && is_w('é') && is_w('٣') && is_w('中') && !is_w('\u{301}') && !is_w('-') && !is_w(' '));
        assert!(spaced_script("καλημέρα") && !spaced_script("日本") && !spaced_script("สวัสดี") && spaced_script("안녕"));
    }

    // ---- what it was meant to be ----
    #[test]
    fn ending_after_a_space_and_a_word_the_first_token_of_that_word() {
        let f = Fixture::new();
        let mut enc = |s: &str| f.encode(s);
        assert_eq!(Ending::new(&f.index, &mut enc, " more words").ids(), &[f.id(" more")]);
        assert_eq!(Ending::new(&f.index, &mut enc, " more").ids(), &[f.id(" more")]);
        // with punctuation: the tokens that begin so
        assert_eq!(Ending::new(&f.index, &mut enc, ". Next").ids(), &[f.id(".")]);
        assert_eq!(Ending::new(&f.index, &mut enc, ", ").ids(), &[f.id(",")]);
        // with nothing known: what ends a word
        for tail in ["", " ", "  ", " \n"] {
            assert_eq!(Ending::new(&f.index, &mut enc, tail).ids(), f.index.ends_ids(), "{tail:?}");
        }
        assert!(
            f.index.ends_ids().contains(&f.id(" "))
                && f.index.ends_ids().contains(&f.id(" the"))
                && !f.index.ends_ids().contains(&f.id("the"))
        );
    }

    #[test]
    fn ending_lp_is_the_log_of_the_chance_of_any_of_them() {
        let f = Fixture::new();
        let mut enc = |s: &str| f.encode(s);
        let mut row = vec![0.0f32; f.v()];
        row[f.id(" more") as usize] = 0.25;
        row[f.id(".") as usize] = 0.5;
        let near = |a: f64, b: f64| (a - b).abs() < 1e-5;
        assert!(near(Ending::new(&f.index, &mut enc, " more").lp(&row), 0.25f64.ln()));
        assert!(near(Ending::new(&f.index, &mut enc, ".").lp(&row), 0.5f64.ln()));
        assert!(near(Ending::new(&f.index, &mut enc, "").lp(&row), 0.25f64.ln()), " more ends a word: it begins with a space");
        assert!(Ending::new(&f.index, &mut enc, "").lp(&vec![0.0; f.v()]) < -50.0, "never minus infinity");
    }

    #[test]
    fn a_word_of_one_token_that_a_slip_turns_into_the_typed_one() {
        let f = Fixture::new();
        let mut rows = Hand::new(&f).at(&[], &[(" receive", 0.9)]);
        let found = cands(&f, &mut rows, &t("recieve"), -14.0, None);
        assert_eq!(found[0].word, "receive");
        assert_eq!(found[0].path, vec![f.id(" receive")]);
        assert!((found[0].cost - Costs::SWAP).abs() < 1e-9);
        assert!((found[0].lp - 0.9f64.ln()).abs() < 1e-5);
        assert!((found[0].score() - (found[0].lp - found[0].cost)).abs() < 1e-12);
        assert!(found.iter().all(|c| c.word != "recieve"), "the typed word is not its own candidate");
        assert!(found.windows(2).all(|w| w[0].score() >= w[1].score()), "best first");
    }

    #[test]
    fn candidates_the_other_ones() {
        let f = Fixture::new();
        for (tok, typed, word) in [(" the", "teh", "the"), (" είναι", "ειναι", "είναι"), (" café", "cafe", "café")] {
            let mut rows = Hand::new(&f).at(&[], &[(tok, 0.9)]);
            assert_eq!(cands(&f, &mut rows, &t(typed), -14.0, None)[0].word, word);
        }
        let mut rows = Hand::new(&f).at(&[], &[(" world", 0.9), (" of", 0.9)]);
        assert!(
            cands(&f, &mut rows, &t("recieve"), -14.0, None).iter().all(|c| c.word != "world" && c.word != "of"),
            "far words are not candidates"
        );
    }

    #[test]
    fn a_word_of_two_tokens() {
        let f = Fixture::new();
        let mut rows = Hand::new(&f).at(&[], &[(" environ", 0.9)]).at(&[" environ"], &[("ment", 0.9)]);
        let found = cands(&f, &mut rows, &t("enviroment"), -25.0, None);
        assert_eq!(found[0].word, "environment");
        assert_eq!(found[0].path, vec![f.id(" environ"), f.id("ment")]);
        assert!((found[0].cost - Costs::MISSING).abs() < 1e-9, "one letter left out");
        assert!((found[0].lp - 2.0 * 0.9f64.ln()).abs() < 1e-5);
        let cancel = || true;
        let mut rows = Hand::new(&f).at(&[], &[(" environ", 0.9)]).at(&[" environ"], &[("ment", 0.9)]);
        assert!(cands(&f, &mut rows, &t("enviroment"), -25.0, Some(&cancel)).is_empty(), "a cancelled search stops");
    }

    #[test]
    fn the_best_the_rows_find_likely_comes_first() {
        let f = Fixture::new();
        let mut rows = Hand::new(&f).at(&[], &[(" receive", 0.2), (" recipe", 0.7)]);
        let found: Vec<String> = cands(&f, &mut rows, &t("recieve"), -14.0, None).into_iter().map(|c| c.word).collect();
        let at = |w: &str| found.iter().position(|x| x == w).unwrap_or(99);
        assert!(at("receive") < at("recipe"));
        let mut rows = Hand::new(&f).at(&[], &[(" receive", 0.9), (" recipe", 0.001)]);
        assert_eq!(cands(&f, &mut rows, &t("recieve"), -14.0, None)[0].word, "receive");
    }

    fn typed_unlikely<'f>(f: &'f Fixture, names: &[&str]) -> Hand<'f> {
        phrase(Hand::new(f), names, None)
    }

    #[test]
    fn check_word_the_right_word_likely_gives_the_fix() {
        let f = Fixture::new();
        let sc = scorer(plan(0.5, 0.5), plan(0.5, 0.5));
        let (fix, trace) = run_word(&f, &sc, &mut typed_unlikely(&f, &[" receive"]), None, &t("recieve"), None);
        let fix = fix.unwrap();
        assert_eq!(fix.word, "receive");
        assert!((0.5..=1.0).contains(&fix.conf));
        assert_eq!((trace.plan, trace.word.as_deref()), (Some("small"), Some("receive")));
        let w = |names: &[&str], typed: &str, plain: bool| {
            run_word(&f, &sc, &mut typed_unlikely(&f, names), None, &tgt(typed, " ", "", false, plain), None).0.map(|x| x.word)
        };
        assert_eq!(w(&[" the"], "teh", true).as_deref(), Some("the"));
        assert_eq!(w(&[" είναι"], "ειναι", false).as_deref(), Some("είναι"));
        assert_eq!(w(&[" environ", "ment"], "enviroment", true).as_deref(), Some("environment"), "a word of two tokens");
        assert_eq!(w(&[" receive"], "Recieve", true).as_deref(), Some("Receive"), "the capital is kept");
        assert_eq!(w(&[" receive"], "qxzjw", true), None, "no token has the letters of what was typed");
        assert_eq!(w(&[" world"], "qxzjw", true), None);
    }

    #[test]
    fn a_typed_word_the_models_find_likely_is_no_typo() {
        let f = Fixture::new();
        let sc = scorer(plan(0.5, 0.5), plan(0.5, 0.5));
        let mut rows = phrase(Hand::new(&f), &[" rec", "ie", "ve"], None).at(&[], &[(" rec", 0.9), (" receive", 0.9)]);
        let (fix, trace) = run_word(&f, &sc, &mut rows, None, &t("recieve"), None);
        assert!(fix.is_none());
        assert!(trace.typed_small.unwrap() > LIKELY);
        assert!(trace.found.is_none(), "it did not even look for others");
    }

    #[test]
    fn a_difference_of_case_or_accents_only_is_no_fix() {
        let f = Fixture::new();
        let sc = scorer(plan(0.5, 0.5), plan(0.5, 0.5));
        let mut rows = Hand::new(&f).at(&[], &[(" receive", 0.9), (" Re", 0.0001)]).at(&[" receive"], &[(" ", 0.9)]);
        assert!(run_word(&f, &sc, &mut rows, None, &t("Receive"), None).0.is_none(), "receive is the typed word in another case");
        assert!(run_word(&f, &sc, &mut typed_unlikely(&f, &[" café"]), None, &tgt("cafe", " ", "", false, true), None).0.is_none());
        let fix = run_word(&f, &sc, &mut typed_unlikely(&f, &[" café"]), None, &tgt("cafe", " ", "", false, false), None).0.unwrap();
        assert_eq!(fix.word, "café");
    }

    #[test]
    fn the_large_rows_override_the_small_ones() {
        let f = Fixture::new();
        let sc = scorer(plan(0.5, 0.5), plan(0.5, 0.5));
        let mut small = typed_unlikely(&f, &[" receive"]);
        // the large model finds the typed word likely
        let mut large = phrase(Hand::new(&f), &[" rec", "ie", "ve"], None).at(&[], &[(" rec", 0.9), (" receive", 0.001)]);
        let (fix, trace) = run_word(&f, &sc, &mut small, Some(&mut large), &t("recieve"), None);
        assert!(fix.is_none());
        assert_eq!(trace.plan, Some("both"));
        // and where it agrees that the word is wrong, the fix stands
        let mut large = typed_unlikely(&f, &[" receive"]);
        let (fix, trace) = run_word(&f, &sc, &mut small, Some(&mut large), &t("recieve"), None);
        assert_eq!(fix.unwrap().word, "receive");
        assert_eq!(trace.plan, Some("both"));
    }

    #[test]
    fn the_large_rows_are_asked_only_when_the_small_ones_look_wrong() {
        let f = Fixture::new();
        let sc = scorer(plan(0.5, 0.5), plan(0.5, 0.5));
        let mut large = Hand::new(&f);
        let mut small = phrase(Hand::new(&f), &[" rec", "ie", "ve"], None);
        assert!(run_word(&f, &sc, &mut small, Some(&mut large), &t("recieve"), None).0.is_none());
        assert!(large.calls.is_empty());
        let mut small = typed_unlikely(&f, &[" world"]);
        assert!(run_word(&f, &sc, &mut small, Some(&mut large), &t("qxzjw"), None).0.is_none());
        assert!(large.calls.is_empty());
        let mut small = typed_unlikely(&f, &[" receive"]);
        run_word(&f, &sc, &mut small, Some(&mut large), &t("recieve"), None);
        assert!(!large.calls.is_empty());
        let mut distinct = large.calls.clone();
        distinct.sort();
        distinct.dedup();
        assert!(distinct.len() < 12, "only a few rows");
    }

    #[test]
    fn a_score_under_the_threshold_gives_none() {
        let f = Fixture::new();
        let sc = scorer(plan(1.1, 0.5), plan(1.1, 0.5));
        assert!(run_word(&f, &sc, &mut typed_unlikely(&f, &[" receive"]), None, &t("recieve"), None).0.is_none());
        let sc = scorer(plan(0.0, 0.5), plan(0.0, 0.5));
        assert_eq!(run_word(&f, &sc, &mut typed_unlikely(&f, &[" receive"]), None, &t("recieve"), None).0.unwrap().word, "receive");
    }

    #[test]
    fn a_better_candidate_gives_a_surer_fix_and_a_dearer_slip_a_less_sure_one() {
        let f = Fixture::new();
        let sc = scorer(plan(0.5, 0.5), plan(0.5, 0.5));
        let go = |p: f32, typed: &str, name: &str| {
            let mut rows = Hand::new(&f).default(1e-2).at(&[], &[(name, p)]).at(&[name], &[(" ", 0.5)]);
            run_word(&f, &sc, &mut rows, None, &t(typed), None).0
        };
        let (sure, less) = (go(0.5, "recieve", " receive").unwrap(), go(0.05, "recieve", " receive").unwrap());
        assert!(less.conf < sure.conf);
        let (near, far) = (go(0.05, "teh", " the").unwrap(), go(0.05, "tke", " the").unwrap());
        assert_eq!((near.word.as_str(), far.word.as_str()), ("the", "the"));
        assert!(far.conf < near.conf);
    }

    #[test]
    fn the_text_after_the_word_is_part_of_the_score() {
        let f = Fixture::new();
        let sc = scorer(plan(0.5, 0.5), plan(0.5, 0.5));
        for tail in [" more", ".", " more words", ""] {
            let mut base = Hand::new(&f).default(1e-2).at(&[], &[(" receive", 0.05)]).at(&[" receive"], &[(" more", 0.5), (".", 0.5)]);
            let target = tgt("recieve", " ", tail, false, true);
            assert!(run_word(&f, &sc, &mut base, None, &target, None).0.is_some(), "{tail:?}");
        }
        let target = tgt("recieve", " ", ".", false, true);
        let mut follows = Hand::new(&f).default(1e-2).at(&[], &[(" receive", 0.05)]).at(&[" receive"], &[(".", 0.9)]);
        let mut unlike = Hand::new(&f).default(1e-2).at(&[], &[(" receive", 0.05)]).at(&[" receive"], &[(" more", 0.9)]);
        let sure = run_word(&f, &sc, &mut follows, None, &target, None).0.unwrap();
        let less = run_word(&f, &sc, &mut unlike, None, &target, None).0.unwrap();
        assert!(sure.conf > less.conf, "a full stop that the word is likely to be followed by makes it surer");
    }

    #[test]
    fn a_cancelled_check_gives_none() {
        let f = Fixture::new();
        let sc = scorer(plan(0.5, 0.5), plan(0.5, 0.5));
        let mut rows = typed_unlikely(&f, &[" environ", "ment"]);
        let mut enc = |s: &str| f.encode(s);
        let cancel = || true;
        let mut w = Words { table: &f.table, index: &f.index, encode: &mut enc, scorer: &sc, cancel: Some(&cancel), lang: None };
        assert!(check_word(&mut rows, None, &mut w, &t("enviroment")).unwrap().is_none());
    }

    #[test]
    fn a_listed_misspelling_is_corrected_in_english_or_without_a_language() {
        let f = Fixture::new();
        let mut sc = scorer(plan(0.5, 0.5), plan(0.5, 0.5));
        sc.listed.insert("recieve".into(), "receive".into());
        // the models find the typed word likely, which would end the check; the list keeps it going
        let mut rows = phrase(Hand::new(&f), &[" rec", "ie", "ve"], None)
            .at(&[], &[(" rec", 0.9), (" receive", 0.5)])
            .at(&[" receive"], &[(" ", 0.9)]);
        let (fix, _) = run_word(&f, &sc, &mut rows, None, &t("recieve"), None);
        assert_eq!(fix.unwrap().word, "receive");
        let mut rows = phrase(Hand::new(&f), &[" rec", "ie", "ve"], None)
            .at(&[], &[(" rec", 0.9), (" receive", 0.5)])
            .at(&[" receive"], &[(" ", 0.9)]);
        assert!(run_word(&f, &sc, &mut rows, None, &t("recieve"), Some("ell_Grek")).0.is_none(), "another language: no list");
        let mut rows = phrase(Hand::new(&f), &[" rec", "ie", "ve"], None)
            .at(&[], &[(" rec", 0.9), (" receive", 0.5)])
            .at(&[" receive"], &[(" ", 0.9)]);
        assert!(run_word(&f, &sc, &mut rows, None, &t("recieve"), Some("eng_Latn")).0.is_some());
        assert_eq!(sc.right_for("RECIEVE", None), Some("receive"));
        assert_eq!(sc.right_for("recieve", Some("deu_Latn")), None);
    }

    // ---- a word still being typed ----
    #[test]
    fn beginning_mass_adds_up_the_words_that_begin_so() {
        let f = Fixture::new();
        let near = |a: f64, b: f64| (a - b).abs() < 1e-5;
        let mut rows =
            Hand::new(&f).default(0.0).at(&[], &[(" rec", 0.1), (" receive", 0.3), (" recipe", 0.2), (" re", 0.5), (" the", 0.4)]);
        assert!(
            near(beginning_mass(&mut rows, &f.index, b" rec", OPEN_ROWS).unwrap(), 0.6),
            " rec, receive and recipe: the tokens that begin with these bytes"
        );
        assert!(near(beginning_mass(&mut rows, &f.index, b" recei", OPEN_ROWS).unwrap(), 0.3));
        assert!(near(beginning_mass(&mut rows, &f.index, b" re", OPEN_ROWS).unwrap(), 1.1));
        assert_eq!(beginning_mass(&mut rows, &f.index, b" zzz", OPEN_ROWS).unwrap(), 0.0);
        // two tokens
        let mut rows = Hand::new(&f).default(0.0).at(&[], &[(" rec", 0.5)]).at(&[" rec"], &[("ie", 0.4), ("ive", 0.1)]);
        assert!(near(beginning_mass(&mut rows, &f.index, b" recie", OPEN_ROWS).unwrap(), 0.2));
        let mut both = Hand::new(&f)
            .default(0.0)
            .at(&[], &[(" rec", 0.5), (" re", 0.5)])
            .at(&[" rec"], &[("ie", 0.4)])
            .at(&[" re"], &[("cieve", 0.8)]);
        assert!(
            near(beginning_mass(&mut both, &f.index, b" recie", OPEN_ROWS).unwrap(), 0.5 * 0.4 + 0.5 * 0.8),
            "every way to split the bytes adds up"
        );
    }

    #[test]
    fn a_lone_space_before_a_letter_is_never_how_a_word_is_written() {
        let f = Fixture::new();
        let mut rows = Hand::new(&f).default(0.0).at(&[], &[(" ", 0.9), (" rec", 0.0)]).at(&[" "], &[("ceive", 0.9), ("o", 0.9)]);
        assert_eq!(beginning_mass(&mut rows, &f.index, b" ceive", OPEN_ROWS).unwrap(), 0.0);
        assert_eq!(beginning_mass(&mut rows, &f.index, b" o", OPEN_ROWS).unwrap(), 0.0);
    }

    #[test]
    fn the_rows_read_are_held_to_max_rows() {
        let f = Fixture::new();
        let mut rows = Hand::new(&f).default(0.05);
        beginning_mass(&mut rows, &f.index, b" recie", 2).unwrap();
        assert!(rows.calls.len() <= 2);
        let mut rows = Hand::new(&f).default(0.05);
        beginning_mass(&mut rows, &f.index, b" recie", OPEN_ROWS).unwrap();
        assert!(rows.calls.len() <= OPEN_ROWS);
        assert_eq!(beginning_mass(&mut Hand::new(&f).default(0.05), &f.index, b" recie", 0).unwrap(), 0.0);
    }

    #[test]
    fn finish_goes_on_greedily_to_the_end_of_the_word() {
        let f = Fixture::new();
        let mut rows = Hand::new(&f)
            .default(0.0)
            .at(&[" rec"], &[("ie", 0.6)])
            .at(&[" rec", "ie"], &[("ve", 0.7)])
            .at(&[" rec", "ie", "ve"], &[(" ", 0.8), (" the", 0.1)]);
        let (word, p, path) = finish(&mut rows, &f.table, &f.index, &[f.id(" rec")], "rec", 4).unwrap();
        assert_eq!(word, "recieve");
        assert!(
            (p - 0.6 * 0.7 * 0.9).abs() < 1e-5,
            "the chances of the tokens, and that it ends there (any token that begins with a space)"
        );
        assert_eq!(path, vec![f.id(" rec"), f.id("ie"), f.id("ve")]);
        let mut rows = Hand::new(&f).default(0.0).at(&[" receive"], &[(" ", 0.9)]);
        let (word, p, path) = finish(&mut rows, &f.table, &f.index, &[f.id(" receive")], "receive", 4).unwrap();
        assert_eq!((word.as_str(), path), ("receive", vec![f.id(" receive")]));
        assert!((p - 0.9).abs() < 1e-5);
        let mut rows = Hand::new(&f)
            .default(0.0)
            .at(&[" rec"], &[("ie", 0.6)])
            .at(&[" rec", "ie"], &[("ie", 0.6)])
            .at(&[" rec", "ie", "ie"], &[("ie", 0.6)]);
        let (word, p, path) = finish(&mut rows, &f.table, &f.index, &[f.id(" rec")], "rec", 2).unwrap();
        assert_eq!((word.as_str(), p, path.len()), ("recieie", 0.0, 3));
    }

    fn open(f: &Fixture, sc: &Scorer, small: &mut Hand, large: Option<&mut Hand>, typed: &str) -> (Option<Fix>, Trace) {
        run_open(f, sc, small, large, &tgt(typed, " ", "", true, true))
    }

    fn receive_rows(f: &Fixture) -> Hand<'_> {
        Hand::new(f).at(&[], &[(" receive", 0.5)]).at(&[" receive"], &[(" ", 0.9)])
    }

    #[test]
    fn check_open_a_prefix_with_a_slip_gives_the_whole_word() {
        let f = Fixture::new();
        let sc = scorer(plan(0.5, 0.5), plan(0.5, 0.5));
        let (fix, trace) = open(&f, &sc, &mut receive_rows(&f), None, "recie");
        let fix = fix.unwrap();
        assert_eq!(fix.word, "receive");
        assert!(fix.conf > 0.5 && fix.conf <= 1.0);
        assert_eq!((trace.plan, trace.word.as_deref()), (Some("small"), Some("receive")));
        assert!(trace.exact.unwrap() < LIKELY);
        // a right prefix, and nothing likely near
        for typed in ["recei", "rece"] {
            assert!(open(&f, &sc, &mut receive_rows(&f), None, typed).0.is_none(), "{typed}");
        }
        assert!(open(&f, &sc, &mut receive_rows(&f), None, "recei").1.exact.unwrap() > LIKELY);
        assert!(open(&f, &sc, &mut Hand::new(&f), None, "recie").0.is_none());
        assert!(open(&f, &sc, &mut Hand::new(&f).at(&[], &[(" world", 0.9)]), None, "recie").0.is_none());
        // the whole word never begins with what was typed
        let mut rows = Hand::new(&f).at(&[], &[(" receive", 0.5), (" recipe", 0.4)]);
        if let Some(fix) = open(&f, &sc, &mut rows, None, "recie").0 {
            assert!(!fix.word.to_lowercase().starts_with("recie"));
        }
    }

    #[test]
    fn check_open_under_the_threshold_gives_none_and_the_large_rows_decide() {
        let f = Fixture::new();
        let sc = scorer(plan(0.5, 1.1), plan(0.5, 1.1));
        assert!(open(&f, &sc, &mut receive_rows(&f), None, "recie").0.is_none());
        let sc = scorer(plan(0.5, 0.0), plan(0.5, 1.1));
        assert!(open(&f, &sc, &mut receive_rows(&f), None, "recie").0.is_some());
        let (fix, trace) = open(&f, &sc, &mut receive_rows(&f), Some(&mut receive_rows(&f)), "recie");
        assert!(fix.is_none());
        assert_eq!(trace.plan, Some("both"), "the threshold is the plan's own");
        let sc = scorer(plan(0.5, 0.5), plan(0.5, 0.5));
        // the large model finds a word that begins with recie likely
        let mut large = Hand::new(&f).at(&[], &[(" rec", 0.9)]).at(&[" rec"], &[("ie", 0.9)]);
        let (fix, trace) = open(&f, &sc, &mut receive_rows(&f), Some(&mut large), "recie");
        assert!(fix.is_none());
        assert_eq!(trace.plan, Some("both"));
        assert_eq!(open(&f, &sc, &mut receive_rows(&f), Some(&mut receive_rows(&f)), "recie").0.unwrap().word, "receive");
    }

    // ---- how sure ----
    fn cand(cost: f64, tokens: usize) -> Candidate {
        Candidate { word: "receive".into(), path: (0..tokens as u32).collect(), lp: -1.0, cost }
    }

    #[test]
    fn the_features_are_in_the_order_and_bounded() {
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        let x = features(&t("Recieve"), 3, -80.0, &cand(4.0, 1), -0.5, None, None);
        assert_eq!(x[1], -30.0, "typed: bounded below");
        assert_eq!(x[6], 8.0, "no other candidate: the most it can be");
        assert_eq!(x[8], 0.0, "no language model: 0");
        assert_eq!((x[7], x[3], x[4], x[5], x[2]), (1.0, 0.0, 1.0, 7.0, 4.0));
        let x = features(&t("recieve"), 1, -10.0, &cand(4.0, 2), -0.5, Some(-9.0), Some(2.0));
        assert_eq!((x[7], x[3], x[4]), (0.0, 1.0, 0.0));
        assert!(near(x[6], -0.5 - 4.0 + 9.0));
        assert!(near(x[0], -0.5 - 4.0 - SLIP + 10.0));
        assert!(near(x[8], 2.0 - x[0]));
        let top = features(&t(&"x".repeat(20)), 1, 0.0, &cand(4.0, 1), 100.0, None, Some(200.0));
        assert_eq!((top[0], top[5], top[8]), (30.0, 12.0, 10.0));
    }

    #[test]
    fn the_shipped_typo_json_is_of_the_features_the_engine_computes() {
        let s = Scorer::bundled();
        assert_eq!(s.plans.len(), 2);
        for (name, p) in &s.plans {
            assert_eq!(p.w.len(), FEATURES.len(), "{name}");
            assert!(p.show > 0.0 && p.show <= 1.0 && p.open > 0.0 && p.open <= 1.0, "{name}");
        }
        assert_eq!(s.shows("both", false), 0.35);
        assert_eq!(s.shows("small", true), 0.72);
        assert_eq!(s.right_for("abitrary", None), Some("arbitrary"));
        // three letters, and Wikipedia's lists; a word of German ("wich") is not on it, nor the start of a common word ("noth", "nothing")
        assert_eq!(s.right_for("teh", None), Some("the"));
        assert_eq!(s.right_for("alot", Some("eng_Latn")), Some("a lot"));
        assert_eq!(s.right_for("tommorow", None), Some("tomorrow"));
        assert_eq!(s.right_for("teh", Some("deu_Latn")), None);
        assert_eq!((s.right_for("wich", None), s.right_for("noth", None)), (None, None));
        assert_eq!(s.listed.len(), 4950);
        // another set of features is refused
        let bad = r#"{"features":["odds"],"plans":{}}"#;
        assert!(Scorer::from_json(bad, r#"{"words":{}}"#).is_err());
    }

    #[test]
    fn the_chance_is_between_0_and_1_and_goes_up_with_the_odds() {
        let s = Scorer::bundled();
        let base = features(&t("recieve"), 3, -14.0, &cand(4.0, 1), -1.0, None, None);
        for plan in ["small", "both"] {
            let mut last = -1.0;
            for odds in (-30..=30).step_by(2) {
                let mut x = base;
                x[0] = odds as f64;
                let p = s.chance(plan, &x);
                assert!((0.0..=1.0).contains(&p) && p >= last, "{plan} {odds} {p}");
                last = p;
            }
            assert!(last > 0.5, "a very good score is more likely right than wrong");
            for v in [-1e6, 1e6] {
                assert!((0.0..=1.0).contains(&s.chance(plan, &[v; 9])));
            }
        }
        assert_eq!(s.chance("nope", &base), 0.0);
    }

    // ---- the reference numbers ----
    fn golden(name: &str) -> serde_json::Value {
        let p = format!("{}/tests/golden/{name}", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
    }

    #[test]
    fn golden_word_at_worth_known_and_small_rules() {
        let g = golden("fixes.json");
        for c in g["word_at"].as_array().unwrap() {
            let (before, after) = (c["before"].as_str().unwrap(), c["after"].as_str().unwrap());
            let got = word_at(before, after, c["apart"].as_bool().unwrap(), c["typing"].as_bool().unwrap());
            let label = format!("word_at({before:?}, {after:?})");
            match (&c["target"], got) {
                (serde_json::Value::Null, None) => {}
                (want, Some(t)) => {
                    assert_eq!(before[..t.start].chars().count() as u64, want["start"].as_u64().unwrap(), "{label}");
                    assert_eq!(t.typed, want["typed"].as_str().unwrap(), "{label}");
                    assert_eq!(t.lead, want["lead"].as_str().unwrap(), "{label}");
                    assert_eq!(t.tail, want["tail"].as_str().unwrap(), "{label}");
                    assert_eq!(t.open, want["open"].as_bool().unwrap(), "{label}");
                    assert_eq!(t.plain, want["plain"].as_bool().unwrap(), "{label}");
                    assert_eq!(t.name, want["name"].as_bool().unwrap(), "{label}");
                    assert_eq!(worth(&t, before), c["worth"].as_bool().unwrap(), "worth {label}");
                }
                (want, got) => panic!("{label}: {got:?} against {want}"),
            }
        }
        for c in g["known"].as_array().unwrap() {
            let list =
                |v: &serde_json::Value| -> Vec<String> { v.as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect() };
            let (others, own) = (list(&c[1]), list(&c[2]));
            let (o, m): (Vec<&str>, Vec<&str>) = (others.iter().map(String::as_str).collect(), own.iter().map(String::as_str).collect());
            assert_eq!(known(c[0].as_str().unwrap(), &o, &m), c[3].as_bool().unwrap(), "{c}");
        }
        for c in g["dress"].as_array().unwrap() {
            assert_eq!(dress(c[0].as_str().unwrap(), c[1].as_str().unwrap()), c[2].as_str().unwrap(), "{c}");
        }
        for c in g["accents_only"].as_array().unwrap() {
            assert_eq!(accents_only(c[0].as_str().unwrap(), c[1].as_str().unwrap()), c[2].as_bool().unwrap(), "{c}");
        }
        for c in g["unaccented"].as_array().unwrap() {
            assert_eq!(unaccented_writer(c[0].as_str().unwrap()), c[1].as_bool().unwrap(), "{c}");
        }
    }

    /// The small model's rows after a context, made peaked by `sharp`, as `RowsOf` of tools/golden/make.py: the tiny release's model, the
    /// log-probabilities times `sharp` and normalised again, spread over the language model's ids with end-of-text at id 0.
    fn tiny_rows(context: &[u32], sharp: f32) -> Box<dyn Rows> {
        use crate::slm::{Slm, SlmRunner, log_softmax};
        use std::collections::HashMap;
        let dir = format!("{}/tests/golden/tiny", env!("CARGO_MANIFEST_DIR"));
        let cfg = crate::config::SlmConfig::from_release_json(&std::fs::read_to_string(format!("{dir}/config.json")).unwrap()).unwrap();
        let model = Arc::new(Slm::load(&cfg, std::path::Path::new(&format!("{dir}/model.safetensors")), 1).unwrap());
        let mut runner = SlmRunner::new(model);
        let mut ids = vec![crate::vocab::BOS, crate::vocab::DOC];
        ids.extend(crate::vocab::to_slm(context));
        runner.prepare(&ids).unwrap();
        let mut seen: HashMap<Vec<u32>, Row> = HashMap::new();
        Box::new(move |path: &[u32]| -> Result<Row> {
            if let Some(r) = seen.get(path) {
                return Ok(r.clone());
            }
            let sp: Vec<u32> = path.iter().map(|x| x + crate::vocab::NSPEC).collect();
            let lp = runner.logprobs(&sp)?;
            let mut lp: Vec<f32> = lp.iter().map(|&x| x * sharp).map(|x| if x.is_finite() { x } else { f32::NEG_INFINITY }).collect();
            log_softmax(&mut lp);
            let row = crate::vocab::spread(&lp, Some(0)).0;
            seen.insert(path.to_vec(), row.clone());
            Ok(row)
        })
    }

    /// The fake large model of make.py: after any path its chances are the top list of fake-llm.json for the last token (mod the vocabulary),
    /// the rest of the mass spread evenly (`dense_from_top` with a uniform tail).
    struct FakeLarge {
        table: Vec<(Vec<u32>, Vec<f32>)>,
        prompt: Vec<u32>,
        v: usize,
    }

    impl Rows for FakeLarge {
        fn row(&mut self, path: &[u32]) -> Result<Row> {
            let last = self.prompt.iter().chain(path).last().copied().unwrap_or(0) as usize;
            let (ids, lps) = &self.table[last % self.table.len()];
            let pr: Vec<f64> = lps.iter().map(|&l| (l as f64).exp()).collect();
            let r = 1.0 - pr.iter().sum::<f64>();
            let mut t: Vec<f64> = vec![1.0 / self.v as f64; self.v];
            for &i in ids {
                t[i as usize] = 0.0;
            }
            let s: f64 = t.iter().sum();
            let mut p: Vec<f32> = if r > 0.0 && s > 0.0 { t.iter().map(|x| (x * (r / s)) as f32).collect() } else { vec![0.0; self.v] };
            for (&i, &x) in ids.iter().zip(&pr) {
                p[i as usize] = x as f32;
            }
            Ok(Arc::from(p))
        }
    }

    /// Every check of fixes.json: the fix, its confidence and the numbers on the way (the trace) against the Python engine's. It needs the small
    /// model's rows over the tiny release.
    #[test]
    fn golden_checks_against_the_python_engine() {
        let g = golden("fixes.json");
        let tokb = golden("tokbytes.json");
        let tb: Vec<Option<Vec<u8>>> = tokb["bytes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().map(|s| (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()))
            .collect();
        let ends: Vec<u32> = tokb["ends"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as u32).collect();
        let index = TestIndex::new(tb.clone(), &ends);
        let table = CharTable::from_tokens(tb.len(), |i| tb[i as usize].as_deref());
        let tok = tokenizers::Tokenizer::from_file(format!("{}/tests/golden/tiny/tokenizer.json", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let mut encode = |s: &str| tok.encode(s, false).map(|e| e.get_ids().to_vec()).unwrap_or_default();
        let fake: Vec<(Vec<u32>, Vec<f32>)> = golden("fake-llm.json")
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                (
                    e[0].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as u32).collect(),
                    e[1].as_array().unwrap().iter().map(|x| x.as_f64().unwrap() as f32).collect(),
                )
            })
            .collect();
        let sharp = g["sharp"].as_f64().unwrap() as f32;
        // the list of misspellings the Python engine had when it made these answers (the engine's own list has grown since: Wikipedia's)
        let listed = std::fs::read_to_string(format!("{}/tests/golden/misspellings_python.json", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let scorer = Scorer::from_json(include_str!("data/typo.json"), &listed).unwrap();
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-4 * a.abs().max(b.abs()).max(1e-3);
        for c in g["checks"].as_array().unwrap() {
            let (before, after, typing) = (c["before"].as_str().unwrap(), c["after"].as_str().unwrap(), c["typing"].as_bool().unwrap());
            let target = word_at(before, after, false, typing).unwrap();
            let context = encode(c["context"].as_str().unwrap());
            let mut small = tiny_rows(&context, sharp);
            let mut large = FakeLarge { table: fake.clone(), prompt: context.clone(), v: tokb["bytes"].as_array().unwrap().len() };
            let lang = c["lang"].as_str();
            let mut w = Words { table: &table, index: &index, encode: &mut encode, scorer: &scorer, cancel: None, lang };
            let mut trace = Trace::default();
            let big: Option<&mut dyn Rows> = if c["large"].as_bool().unwrap() { Some(&mut large) } else { None };
            let fix = if target.open {
                check_open_traced(small.as_mut(), big, &mut w, &target, &mut trace)
            } else {
                check_word_traced(small.as_mut(), big, &mut w, &target, &mut trace)
            }
            .unwrap();
            let label = format!("{before:?} + {after:?}");
            match (&c["fix"], &fix) {
                (serde_json::Value::Null, None) => {}
                (want, Some(f)) => {
                    assert_eq!(f.word, want[0].as_str().unwrap(), "{label}");
                    assert!(close(f.conf, want[1].as_f64().unwrap()), "{label}: {} against {}", f.conf, want[1]);
                }
                (want, got) => panic!("{label}: {got:?} against {want}"),
            }
            let tr = &c["trace"];
            let num = |k: &str, got: Option<f64>| match (tr.get(k), got) {
                (Some(want), Some(g)) => assert!(close(g, want.as_f64().unwrap()), "{label}: {k} {g} against {want}"),
                (None, None) => {}
                (want, got) => panic!("{label}: {k}: {got:?} against {want:?}"),
            };
            num("typed_small", trace.typed_small);
            num("chance", trace.chance);
            num("exact", trace.exact);
            assert_eq!(tr.get("tokens").and_then(|x| x.as_u64()), trace.tokens.map(|n| n as u64), "{label}: tokens");
            assert_eq!(tr.get("plan").and_then(|x| x.as_str()), trace.plan, "{label}: plan");
            assert_eq!(tr.get("word").and_then(|x| x.as_str()), trace.word.as_deref(), "{label}: word");
            match (tr.get("x"), &trace.x) {
                (Some(want), Some(x)) => {
                    // log-odds and their differences (`small_odds` is one): the small model's own noise in single precision is a few
                    // millionths, which a difference of two numbers near 2 shows as 1e-4 of itself; so an absolute bound as well
                    for (a, b) in x.iter().zip(want.as_array().unwrap()) {
                        let b = b.as_f64().unwrap();
                        assert!(close(*a, b) || (a - b).abs() <= 1e-4, "{label}: x {x:?} against {want}");
                    }
                }
                (None, None) => {}
                (want, got) => panic!("{label}: x: {got:?} against {want:?}"),
            }
            match (tr.get("found"), &trace.found) {
                (Some(want), Some(found)) => {
                    let want = want.as_array().unwrap();
                    assert_eq!(found.len(), want.len(), "{label}: found");
                    for (f, wnt) in found.iter().zip(want) {
                        assert_eq!(f.0, wnt[0].as_str().unwrap(), "{label}: found word");
                        assert!(
                            close(f.1, wnt[1].as_f64().unwrap()) && close(f.2, wnt[2].as_f64().unwrap()),
                            "{label}: found {f:?} against {wnt}"
                        );
                    }
                }
                (None, None) => {}
                (want, got) => panic!("{label}: found: {got:?} against {want:?}"),
            }
        }
    }
}
