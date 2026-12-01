//! A word list for finishing the word being typed: for each language, its commonest words with how often they are used.
//!
//! The models have no dictionary: they find the words the typed letters allow by reading, and a rare word they have not read often is
//! never among them. A phone keyboard completes from a list of words with their frequencies, which is why it climbs once a letter or
//! two are typed. This module holds such a list (the file `training/scripts/build_wordlist.py` makes, counted in the pretraining text) and
//! chooses among the words that begin with the typed letters, by what the models say of each (`pick`).
//!
//! File format "GRWL" 1 (little endian): magic, a u8 version, a u16 number of languages; then for each language a u8 length and the
//! FLORES code, a u64 offset of its section from the start of the file, a u32 length of the section and a u32 number of words (a code
//! that has no section of its own repeats another's offset). A section holds the words sorted by their lower-case form, each as a varint
//! of the bytes shared with the word before, a varint of the length of the rest times 4 plus how it is written (0 as it stands, 1 first
//! letter capital, 2 all capitals, 3 capitals by a mask that follows), the rest's bytes, the mask (3 only) and a byte `q`: the frequency
//! is `2^(q / 8)`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::decode::{Marg, Spelled, first_step_bound, spelled_many};
use crate::error::{Error, Result};
use crate::rows::{Cancel, Rows};
use crate::tokbytes::PrefixIndex;

const MAGIC: &[u8; 4] = b"GRWL";
const VERSION: u8 = 1;
/// What the engine does with the list, per request.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct WordsOptions {
    /// The words are used when at least this many letters of the word are typed.
    pub min_prefix: usize,
    /// How many of the commonest words that begin with the typed letters are weighed.
    pub m: usize,
    /// The weight of the word's share of the listed words' frequency, beside the models' chance (`log P + lam * log f`).
    pub lam: f64,
    /// At most this many words are given the models' full reading (the likeliest first: the search stops sooner when the rest cannot win).
    pub weigh: usize,
    /// Rows of the models that a word's other spellings may cost.
    pub budget: usize,
    /// Words are not read past this long after the list's work began: at least `cap_ms` milliseconds, and as long as the rest of the
    /// request took (`cap_ratio` times): a guard on a slow computer, where the list may not double a suggestion's time. 0: no limit.
    pub cap_ms: f64,
    pub cap_ratio: f64,
}

impl Default for WordsOptions {
    fn default() -> Self {
        WordsOptions { min_prefix: 2, m: 20, lam: 0.25, weigh: 4, budget: 3, cap_ms: 25.0, cap_ratio: 1.0 }
    }
}

/// One language's words, decoded: the lower-case forms in one arena, in order, with their frequencies.
pub struct Lang {
    arena: Vec<u8>,
    /// `starts[i]..starts[i + 1]` in `arena`.
    starts: Vec<u32>,
    q: Vec<u8>,
    casing: Vec<u8>,
    masks: HashMap<u32, u32>,
}

/// A word of the list that begins with the letters typed.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    /// The word in the case it is usually written (the lower-case form when it is usually written so).
    pub form: String,
    pub freq: f64,
}

/// The words that begin with some letters: the commonest `m`, and the frequency of all of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Begin {
    pub words: Vec<Listed>,
    pub total: f64,
}

fn varint(b: &[u8], at: &mut usize) -> Option<u32> {
    let (mut v, mut shift) = (0u32, 0);
    loop {
        let x = *b.get(*at)?;
        *at += 1;
        v |= u32::from(x & 0x7f).checked_shl(shift)?;
        if x & 0x80 == 0 {
            return Some(v);
        }
        shift += 7;
        if shift > 28 {
            return None;
        }
    }
}

fn freq(q: u8) -> f64 {
    (f64::from(q) / 8.0).exp2()
}

impl Lang {
    /// A section of the file.
    pub fn parse(b: &[u8], words: usize) -> Result<Lang> {
        let bad = || Error::Model("the word list is damaged".into());
        let (mut arena, mut starts, mut q, mut casing) = (Vec::new(), vec![0u32], Vec::with_capacity(words), Vec::with_capacity(words));
        let mut masks = HashMap::new();
        let (mut at, mut prev_start) = (0usize, 0usize);
        for i in 0..words {
            let shared = varint(b, &mut at).ok_or_else(bad)? as usize;
            let rest = varint(b, &mut at).ok_or_else(bad)?;
            let (len, case) = ((rest >> 2) as usize, (rest & 3) as u8);
            let suffix = b.get(at..at + len).ok_or_else(bad)?;
            at += len;
            if shared > arena.len() - prev_start {
                return Err(bad());
            }
            let start = arena.len();
            arena.extend_from_within(prev_start..prev_start + shared);
            arena.extend_from_slice(suffix);
            prev_start = start;
            starts.push(u32::try_from(arena.len()).map_err(|_| bad())?);
            if case == 3 {
                masks.insert(i as u32, varint(b, &mut at).ok_or_else(bad)?);
            }
            q.push(*b.get(at).ok_or_else(bad)?);
            at += 1;
            casing.push(case);
        }
        Ok(Lang { arena, starts, q, casing, masks })
    }

    pub fn len(&self) -> usize {
        self.q.len()
    }

    pub fn is_empty(&self) -> bool {
        self.q.is_empty()
    }

    fn key(&self, i: usize) -> &[u8] {
        &self.arena[self.starts[i] as usize..self.starts[i + 1] as usize]
    }

    /// The word in the case it is usually written.
    fn form(&self, i: usize) -> String {
        let key = String::from_utf8_lossy(self.key(i)).into_owned();
        match self.casing[i] {
            0 => key,
            1 => {
                let mut c = key.chars();
                c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
            }
            2 => key.to_uppercase(),
            _ => {
                let mask = self.masks.get(&(i as u32)).copied().unwrap_or(0);
                key.chars()
                    .enumerate()
                    .flat_map(|(k, c)| if mask >> k & 1 == 1 { c.to_uppercase().collect::<Vec<_>>() } else { vec![c] })
                    .collect()
            }
        }
    }

    /// The frequency of a word (its lower-case form), if the list has it.
    pub fn frequency(&self, key: &str) -> Option<f64> {
        let (mut lo, mut hi) = (0usize, self.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.key(mid) < key.as_bytes() { lo = mid + 1 } else { hi = mid }
        }
        (lo < self.len() && self.key(lo) == key.as_bytes()).then(|| freq(self.q[lo]))
    }

    /// The frequency of the rarest word of the list: what a word that is not in it is given at most (it was seen fewer times).
    pub fn floor(&self) -> f64 {
        freq(self.q.iter().copied().min().unwrap_or(0))
    }

    /// The commonest `m` words whose lower-case form begins with `prefix` (lower case), with the frequency of all of them.
    pub fn beginning(&self, prefix: &str, m: usize) -> Begin {
        let p = prefix.as_bytes();
        let n = self.len();
        let (mut lo, mut hi) = (0usize, n);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.key(mid) < p { lo = mid + 1 } else { hi = mid }
        }
        let first = lo;
        let mut end = first;
        while end < n && self.key(end).starts_with(p) {
            end += 1;
        }
        let mut ids: Vec<usize> = (first..end).collect();
        let total: f64 = ids.iter().map(|&i| freq(self.q[i])).sum();
        if ids.len() > m {
            ids.select_nth_unstable_by(m - 1, |&a, &b| self.q[b].cmp(&self.q[a]).then(a.cmp(&b)));
            ids.truncate(m);
        }
        ids.sort_by(|&a, &b| self.q[b].cmp(&self.q[a]).then(a.cmp(&b)));
        Begin { words: ids.into_iter().map(|i| Listed { form: self.form(i), freq: freq(self.q[i]) }).collect(), total }
    }
}

enum Source {
    #[cfg(feature = "native")]
    File(std::path::PathBuf),
    Bytes(Arc<[u8]>),
}

/// The words of every language of a list file, each decoded when first needed.
pub struct WordList {
    source: Source,
    /// code -> (offset, length, words)
    index: HashMap<String, (u64, u32, u32)>,
    langs: HashMap<(u64, u32), Arc<Lang>>,
}

impl WordList {
    /// The list in a file: its header is read now, a language's words when it is first used.
    #[cfg(feature = "native")]
    pub fn open(path: &std::path::Path) -> Result<WordList> {
        use std::io::Read;
        let mut f = std::fs::File::open(path).map_err(|e| Error::Model(format!("{}: {e}", path.display())))?;
        let mut head = [0u8; 7];
        f.read_exact(&mut head).map_err(|e| Error::Model(format!("{}: {e}", path.display())))?;
        let n = u16::from_le_bytes([head[5], head[6]]) as usize;
        // each language's entry is at most 1 + 255 + 16 bytes
        let mut rest = Vec::new();
        f.by_ref().take(n as u64 * 272).read_to_end(&mut rest)?;
        let mut all = head.to_vec();
        all.extend_from_slice(&rest);
        let index = Self::header(&all)?;
        Ok(WordList { source: Source::File(path.to_path_buf()), index, langs: HashMap::new() })
    }

    /// The list from the bytes of its file (a web page).
    pub fn from_bytes(bytes: Vec<u8>) -> Result<WordList> {
        let index = Self::header(&bytes)?;
        Ok(WordList { source: Source::Bytes(bytes.into()), index, langs: HashMap::new() })
    }

    fn header(b: &[u8]) -> Result<HashMap<String, (u64, u32, u32)>> {
        let bad = || Error::Model("the word list is damaged".into());
        if b.get(..4) != Some(MAGIC) || b.get(4) != Some(&VERSION) {
            return Err(Error::Model("this is not a word list this engine reads".into()));
        }
        let n = u16::from_le_bytes([*b.get(5).ok_or_else(bad)?, *b.get(6).ok_or_else(bad)?]) as usize;
        let mut at = 7;
        let mut index = HashMap::new();
        for _ in 0..n {
            let l = *b.get(at).ok_or_else(bad)? as usize;
            let code = std::str::from_utf8(b.get(at + 1..at + 1 + l).ok_or_else(bad)?).map_err(|_| bad())?.to_string();
            at += 1 + l;
            let e = b.get(at..at + 16).ok_or_else(bad)?;
            let off = u64::from_le_bytes(e[..8].try_into().map_err(|_| bad())?);
            let len = u32::from_le_bytes(e[8..12].try_into().map_err(|_| bad())?);
            let words = u32::from_le_bytes(e[12..16].try_into().map_err(|_| bad())?);
            at += 16;
            index.insert(code, (off, len, words));
        }
        Ok(index)
    }

    /// The languages that have words.
    pub fn languages(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self.index.keys().map(|s| s.as_str()).collect();
        v.sort_unstable();
        v
    }

    pub fn has(&self, lang: &str) -> bool {
        self.index.contains_key(lang)
    }

    /// A language's words, decoded now if they were not.
    pub fn lang(&mut self, lang: &str) -> Result<Option<Arc<Lang>>> {
        let Some(&(off, len, words)) = self.index.get(lang) else { return Ok(None) };
        if let Some(l) = self.langs.get(&(off, len)) {
            return Ok(Some(l.clone()));
        }
        let section: Vec<u8> = match &self.source {
            #[cfg(feature = "native")]
            Source::File(p) => {
                use std::io::{Read, Seek, SeekFrom};
                let mut f = std::fs::File::open(p).map_err(|e| Error::Model(format!("{}: {e}", p.display())))?;
                f.seek(SeekFrom::Start(off))?;
                let mut v = vec![0u8; len as usize];
                f.read_exact(&mut v).map_err(|e| Error::Model(format!("{}: {e}", p.display())))?;
                v
            }
            Source::Bytes(b) => {
                b.get(off as usize..off as usize + len as usize).ok_or_else(|| Error::Model("the word list is damaged".into()))?.to_vec()
            }
        };
        let l = Arc::new(Lang::parse(&section, words as usize)?);
        self.langs.insert((off, len), l.clone());
        Ok(Some(l))
    }
}

/// The letters being typed at the end of R (the typed bytes with the whitespace before them): where they begin (a byte offset) and how many
/// characters they are. None when no word is being typed (R ends in a space or a sign), or the letters follow a digit.
pub fn typed_letters(r: &str) -> Option<(usize, usize)> {
    let is_in = |c: char| c.is_alphabetic() || crate::text::is_mark(c) || c == '\'' || c == '\u{2019}' || c == '-';
    let mut at = r.len();
    for (i, c) in r.char_indices().rev() {
        if !is_in(c) {
            break;
        }
        at = i;
    }
    // a quote or a hyphen that begins them is not part of the word
    while let Some(c) = r[at..].chars().next() {
        if c.is_alphabetic() || crate::text::is_mark(c) {
            break;
        }
        at += c.len_utf8();
    }
    if at >= r.len() {
        return None;
    }
    if r[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric()) {
        return None;
    }
    Some((at, r[at..].chars().count()))
}

/// The lower-case form of a prefix, if it has as many characters as it had (the list keys have).
fn lower(s: &str) -> Option<String> {
    let l: String = s.chars().flat_map(|c| c.to_lowercase()).collect();
    (l.chars().count() == s.chars().count()).then_some(l)
}

/// A word weighed: the bytes it writes (the whitespace before it and the typed letters included), the share of the listed frequency, and
/// what the models said.
#[derive(Clone, Debug)]
struct Weighed {
    t: Vec<u8>,
    ln_f: f64,
    bound: f64,
}

/// What `pick` chose.
#[derive(Clone, Debug, PartialEq)]
pub struct Picked {
    /// What the word writes: the typed bytes first.
    pub t: Vec<u8>,
    /// The models' chance of the word.
    pub chance: f64,
    /// The tokens of its likeliest spelling.
    pub path: Vec<u32>,
    /// It is the word the models decoded themselves.
    pub own: bool,
    /// How many words were read in full.
    pub weighed: usize,
}

/// Chooses the word: among the listed words that begin with the typed letters and the word the models decoded (`own`: the bytes it writes
/// and its chance), the one with the highest `ln P(word) + lam * ln f(word)`, P the models' chance of the whole word after the context
/// and f the word's share of the frequency of the listed words with these letters. The words are read best first by what the first row
/// of the models allows them at most, and the search stops when none left could win or `weigh` words were read.
#[allow(clippy::too_many_arguments)]
pub fn pick(
    rows: &mut dyn Rows,
    index: &PrefixIndex,
    r: &[u8],
    typed_at: usize,
    lang: &Lang,
    begin: &Begin,
    own: Option<(&[u8], f64, &[u32])>,
    o: &WordsOptions,
    marg: &Marg,
    cancel: Option<Cancel>,
    stop: Option<&dyn Fn() -> bool>,
) -> Result<Option<Picked>> {
    let marg = &Marg { budget: o.budget, ..*marg };
    let typed = std::str::from_utf8(&r[typed_at..]).unwrap_or("");
    let typed_chars = typed.chars().count();
    let mut known: HashSet<Vec<u32>> = rows.cached_paths().into_iter().collect();
    known.insert(Vec::new());
    if let Some((_, _, path)) = own {
        for k in 1..path.len() {
            known.insert(path[..k].to_vec()); // the rows the decoding of the word asked for are there already
        }
    }
    let mut cands: Vec<Weighed> = Vec::new();
    let mut seen: HashSet<Vec<u8>> = HashSet::new();
    let mut add = |t: Vec<u8>, freq: f64, cands: &mut Vec<Weighed>, rows: &mut dyn Rows| -> Result<()> {
        if !seen.insert(t.clone()) {
            return Ok(());
        }
        let bound = first_step_bound(rows, index, &t, r)?;
        cands.push(Weighed { t, ln_f: (freq / begin.total.max(freq)).ln(), bound });
        Ok(())
    };
    if let Some((t, _, _)) = own {
        // the word the models decoded is a candidate whether the list has it or not (a listed word of the same letters is the same word)
        // (the models may decode the sign after a word with it: its frequency is that of the letters before the sign)
        let text = String::from_utf8_lossy(&t[typed_at..]).into_owned();
        let chars: Vec<char> = text.chars().collect();
        let stem_len = (0..chars.len())
            .take_while(|&i| {
                chars[i].is_alphabetic()
                    || crate::text::is_mark(chars[i])
                    || (matches!(chars[i], '\'' | '-' | '\u{2019}') && chars.get(i + 1).is_some_and(|c| c.is_alphabetic()))
            })
            .count();
        let key = lower(&chars[..stem_len].iter().collect::<String>());
        let listed = key.as_deref().and_then(|k| lang.frequency(k));
        add(t.to_vec(), listed.unwrap_or_else(|| lang.floor()), &mut cands, rows)?;
    }
    for w in &begin.words {
        // what the person typed stays as typed; the rest of the word is in the case the list has it
        let rest: String = w.form.chars().skip(typed_chars).collect();
        let mut t = r[..typed_at].to_vec();
        t.extend_from_slice(typed.as_bytes());
        t.extend_from_slice(rest.as_bytes());
        add(t, w.freq, &mut cands, rows)?;
    }
    if cands.is_empty() {
        return Ok(None);
    }
    // the likeliest to win first (by what each can have at most)
    let mut order: Vec<usize> = (0..cands.len()).collect();
    let upper = |c: &Weighed| c.bound.max(1e-300).ln() + o.lam * c.ln_f;
    order.sort_by(|&a, &b| upper(&cands[b]).total_cmp(&upper(&cands[a])));
    let mut best: Option<(f64, Picked)> = None;
    let mut weighed = 0usize;
    // the word the models decoded is known to have at least its own chance: the words that cannot beat that are not read
    if let Some((t, conf, path)) = own
        && let Some(c) = cands.iter().find(|c| c.t.as_slice() == t)
    {
        best = Some((conf.ln() + o.lam * c.ln_f, Picked { t: t.to_vec(), chance: conf, path: path.to_vec(), own: true, weighed: 0 }));
    }
    // the likeliest words are read together (their rows are made in one batch), those that could still win
    let group: Vec<usize> =
        order.iter().copied().take(o.weigh.max(1)).filter(|&i| best.as_ref().is_none_or(|(s, _)| upper(&cands[i]) > *s)).collect();
    if !group.is_empty() && !stop.is_some_and(|f| f()) {
        let ts: Vec<&[u8]> = group.iter().map(|&i| cands[i].t.as_slice()).collect();
        let sps = spelled_many(rows, index, &ts, r, marg, &known, cancel, stop)?;
        weighed = group.len();
        for (&i, sp) in group.iter().zip(sps) {
            consider(&cands[i], sp, own, o, &mut best);
        }
    }
    Ok(best.map(|(_, mut p)| {
        p.weighed = weighed;
        p
    }))
}

/// A word read: it is the best so far when its score is.
fn consider(c: &Weighed, sp: Spelled, own: Option<(&[u8], f64, &[u32])>, o: &WordsOptions, best: &mut Option<(f64, Picked)>) {
    let is_own = own.is_some_and(|(t, _, _)| t == c.t.as_slice());
    let (chance, path) = match own {
        Some((_, conf, path)) if is_own && conf >= sp.chance => (conf, path.to_vec()),
        _ => (sp.chance, sp.path),
    };
    if chance <= 0.0 {
        return;
    }
    let score = chance.ln() + o.lam * c.ln_f;
    if best.as_ref().is_none_or(|(s, _)| score > *s) {
        *best = Some((score, Picked { t: c.t.clone(), chance, path, own: is_own, weighed: 0 }));
    }
}

/// The lower-case form of the letters typed, for looking them up (None when lower-casing changes their number).
pub fn key_of(letters: &str) -> Option<String> {
    lower(letters)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn varint_bytes(mut n: u32) -> Vec<u8> {
        let mut out = Vec::new();
        loop {
            let b = (n & 0x7f) as u8;
            n >>= 7;
            if n == 0 {
                out.push(b);
                return out;
            }
            out.push(b | 0x80);
        }
    }

    /// A list file of one language from (key, casing, mask, q), the keys sorted.
    fn file(code: &str, rows: &[(&str, u8, u32, u8)]) -> Vec<u8> {
        let mut sec = Vec::new();
        let mut prev: &[u8] = b"";
        for &(k, c, mask, q) in rows {
            let kb = k.as_bytes();
            let s = kb.iter().zip(prev).take_while(|(a, b)| a == b).count();
            sec.extend(varint_bytes(s as u32));
            sec.extend(varint_bytes(((kb.len() - s) * 4) as u32 + u32::from(c)));
            sec.extend_from_slice(&kb[s..]);
            if c == 3 {
                sec.extend(varint_bytes(mask));
            }
            sec.push(q);
            prev = kb;
        }
        let head = 7 + 1 + code.len() + 16;
        let mut f = b"GRWL".to_vec();
        f.push(1);
        f.extend_from_slice(&1u16.to_le_bytes());
        f.push(code.len() as u8);
        f.extend_from_slice(code.as_bytes());
        f.extend_from_slice(&(head as u64).to_le_bytes());
        f.extend_from_slice(&(sec.len() as u32).to_le_bytes());
        f.extend_from_slice(&(rows.len() as u32).to_le_bytes());
        f.extend(sec);
        f
    }

    fn list() -> WordList {
        let rows = [
            ("ibm", 2, 0, 80),
            ("iphone", 3, 0b10, 70),
            ("the", 0, 0, 200),
            ("then", 0, 0, 150),
            ("there", 0, 0, 160),
            ("these", 0, 0, 140),
            ("thick", 0, 0, 90),
            ("tom", 1, 0, 100),
        ];
        WordList::from_bytes(file("eng_Latn", &rows)).unwrap()
    }

    #[test]
    fn words_that_begin_with_letters_commonest_first() {
        let mut l = list();
        let en = l.lang("eng_Latn").unwrap().unwrap();
        let b = en.beginning("th", 3);
        assert_eq!(b.words.iter().map(|w| w.form.as_str()).collect::<Vec<_>>(), ["the", "there", "then"]);
        let all: f64 = [200u8, 150, 160, 140, 90].iter().map(|&q| freq(q)).sum();
        assert!((b.total - all).abs() < 1e-6 * all, "the share is of every word with the letters, not of the m shown");
        assert!(en.beginning("zz", 5).words.is_empty());
        assert_eq!(en.beginning("", 2).words.len(), 2);
    }

    #[test]
    fn casing_comes_back() {
        let mut l = list();
        let en = l.lang("eng_Latn").unwrap().unwrap();
        let f = |p: &str| en.beginning(p, 5).words[0].form.clone();
        assert_eq!((f("to"), f("ib"), f("ip")), ("Tom".to_string(), "IBM".to_string(), "iPhone".to_string()));
    }

    #[test]
    fn a_language_without_words_and_a_damaged_file() {
        let mut l = list();
        assert!(l.lang("deu_Latn").unwrap().is_none());
        assert_eq!(l.languages(), ["eng_Latn"]);
        assert!(WordList::from_bytes(b"nope".to_vec()).is_err());
        let mut bad = file("eng_Latn", &[("the", 0, 0, 200)]);
        bad.truncate(bad.len() - 2);
        assert!(WordList::from_bytes(bad).unwrap().lang("eng_Latn").is_err());
    }

    #[test]
    fn letters_being_typed() {
        assert_eq!(typed_letters("th"), Some((0, 2)));
        assert_eq!(typed_letters(" th"), Some((1, 2)));
        assert_eq!(typed_letters(" \"th"), Some((2, 2)));
        assert_eq!(typed_letters(" don'"), Some((1, 4)));
        assert_eq!(typed_letters(" '"), None);
        assert_eq!(typed_letters(" "), None);
        assert_eq!(typed_letters(" 3rd"), None);
        assert_eq!(typed_letters(" θα"), Some((1, 2)));
        assert_eq!(typed_letters(""), None);
    }

    #[test]
    fn lower_case_keys() {
        assert_eq!(key_of("Th").as_deref(), Some("th"));
        assert_eq!(key_of("İ"), None);
        assert_eq!(key_of("ΘΑ").as_deref(), Some("θα"));
    }

    // ---- choosing among the words -------------------------------------------------------------------------------------------

    use crate::rows::Row;
    use crate::tokbytes::TokenBytes;

    const TOKENS: [Option<&[u8]>; 9] =
        [Some(b"the"), Some(b"then"), Some(b"there"), Some(b"th"), Some(b"e"), Some(b"n"), Some(b"re"), Some(b" "), None];

    fn row(spec: &[(usize, f32)]) -> Row {
        let mut r = vec![0.0f32; TOKENS.len()];
        for &(i, p) in spec {
            r[i] = p;
        }
        r.into()
    }

    /// The models after "...th": "the" 0.5 of the time, "there" 0.1, "then" 0.1, and each word ends with a space.
    fn model(path: &[u32]) -> Result<Row> {
        Ok(match path {
            [] => row(&[(3, 0.5), (0, 0.25), (1, 0.1), (2, 0.1)]),
            [3] => row(&[(4, 0.7), (6, 0.2)]),
            [0] => row(&[(7, 0.6), (5, 0.3)]),
            [3, 4] => row(&[(7, 0.6), (5, 0.3)]),
            [1] | [2] | [0, 5] | [3, 4, 5] | [3, 6] => row(&[(7, 0.9)]),
            _ => row(&[]),
        })
    }

    fn weigh(lam: f64, own: Option<(&[u8], f64)>) -> Option<Picked> {
        let mut list = list();
        let lang = list.lang("eng_Latn").unwrap().unwrap();
        let ix = PrefixIndex::new(TokenBytes::from_tokens(&TOKENS), vec![8]);
        let begin = Begin {
            words: vec![
                Listed { form: "the".into(), freq: 1000.0 },
                Listed { form: "there".into(), freq: 5000.0 },
                Listed { form: "then".into(), freq: 100.0 },
            ],
            total: 6100.0,
        };
        let o = WordsOptions { lam, budget: 8, ..WordsOptions::default() }; // (a toy model: the spellings of a word are few, and the best come last in mass)
        let own = own.map(|(t, c)| (t, c, &[][..]));
        pick(&mut model, &ix, b"th", 0, &lang, &begin, own, &o, &Marg::default(), None, None).unwrap()
    }

    #[test]
    fn the_models_decide_when_the_list_has_no_weight() {
        let p = weigh(0.0, None).unwrap();
        assert_eq!(p.t, b"the");
        assert!(p.chance > 0.2, "the whole-word chance adds the spellings: {}", p.chance);
    }

    #[test]
    fn a_common_word_wins_over_a_likelier_one_when_the_list_weighs_enough() {
        let p = weigh(3.0, None).unwrap();
        assert_eq!(p.t, b"there", "{p:?}");
        assert!(!p.own);
    }

    #[test]
    fn the_word_the_models_decoded_is_a_candidate_even_when_the_list_has_not_got_it() {
        let p = weigh(0.5, Some((b"thx", 0.3))).unwrap();
        assert_ne!(p.t, b"thx", "an unlisted word has a tiny frequency: {p:?}");
        let q = weigh(0.5, Some((b"the", 0.5))).unwrap();
        assert_eq!(q.t, b"the");
        assert!(q.own && q.chance >= 0.5);
    }
}
