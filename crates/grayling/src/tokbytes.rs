//! The exact bytes of every token id, and a fast index of "which tokens fit these typed bytes".
//!
//! Byte-level BPE (Qwen3.5, GPT-2 style): GPT-2's byte-to-character map, inverted. Control tokens (special tokens and `<|...|>`
//! markers) and ids beyond the tokenizer's vocabulary (the model's padded rows) have no bytes: they are never suggested.
//!
//! The bytes of all the ids are in one arena with offsets (the real vocabulary has 248,000 tokens): no `Vec` per token and no map
//! from bytes to ids; "the ids whose bytes are exactly these" is an equal range of the list sorted by (bytes, id).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use tokenizers::Tokenizer;

use crate::text::{is_number, is_space};

/// The bytes that end a word when a token carries them (what Python's `WS_END` holds).
pub const WS_END: [u8; 4] = [b' ', b'\n', b'\t', b'\r'];
/// What Python's `bytes.strip()` strips.
pub const WS_BYTES: [u8; 6] = [b' ', b'\t', b'\n', b'\r', 0x0b, 0x0c];
const END_TOKENS: [&str; 5] = ["<|endoftext|>", "<|im_end|>", "<eos>", "</s>", "<end_of_turn>"];

/// The cached sets are dropped when there are more than this many (a cheap stand-in for an LRU), or hold more ids than `MAX_ALLOWED_IDS`.
const ALLOWED_CACHE: usize = 20_000;
const MAX_ALLOWED_IDS: usize = 4_000_000;
const STEP_CACHE: usize = 4_000;

/// Whether `b` ends a word as a last byte.
pub fn is_ws_end(b: u8) -> bool {
    WS_END.contains(&b)
}

/// Whether the bytes hold something other than `bytes.strip()`'s whitespace.
pub fn has_content(b: &[u8]) -> bool {
    b.iter().any(|c| !WS_BYTES.contains(c))
}

/// `bytes.rstrip(b' \n\t\r')`.
pub fn rstrip_ws_end(b: &[u8]) -> &[u8] {
    let n = b.iter().rposition(|&c| !is_ws_end(c)).map_or(0, |i| i + 1);
    &b[..n]
}

/// `b.decode('utf-8', errors='ignore')`: the invalid sequences are dropped one at a time, as Python does (which a replacement
/// character and then a removal of it would not do for a text that holds a real one).
pub fn decode_ignore(mut b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len());
    loop {
        match std::str::from_utf8(b) {
            Ok(s) => {
                out.push_str(s);
                return out;
            }
            Err(e) => {
                let (good, rest) = b.split_at(e.valid_up_to());
                out.push_str(std::str::from_utf8(good).unwrap_or_default());
                match e.error_len() {
                    Some(n) => b = &rest[n..],
                    None => return out,
                }
            }
        }
    }
}

/// GPT-2's byte-to-character map, inverted: the byte a character stands for. The printable bytes stand for themselves; the other 68
/// (in the order of their values) for U+0100 and up.
fn uni_to_byte(c: char) -> Option<u8> {
    const MISSING: [u8; 68] = {
        let mut out = [0u8; 68];
        let (mut n, mut b) = (0, 0usize);
        while b < 256 {
            let printable = (b >= 0x21 && b <= 0x7e) || (b >= 0xa1 && b <= 0xac) || b >= 0xae;
            if !printable {
                out[n] = b as u8;
                n += 1;
            }
            b += 1;
        }
        out
    };
    match c as u32 {
        v @ (0x21..=0x7e | 0xa1..=0xac | 0xae..=0xff) => Some(v as u8),
        v @ 0x100..=0x143 => Some(MISSING[v as usize - 0x100]),
        _ => None,
    }
}

/// `^<\|.*\|>$` as Python's `re.match` reads it: `.` is anything but a newline, and `$` also matches before a last newline.
fn is_control_marker(s: &str) -> bool {
    let t = s.strip_suffix('\n').unwrap_or(s);
    t.len() >= 4 && t.starts_with("<|") && t.ends_with("|>") && !t.contains('\n')
}

/// The bytes of every token id, in one arena. An id may have none (control tokens, ids past the vocabulary), which differs from
/// having no bytes at all.
#[derive(Clone, Default)]
pub struct TokenBytes {
    arena: Vec<u8>,
    /// `off[i]..off[i + 1]` is the id's bytes in the arena.
    off: Vec<u32>,
    /// One bit for each id: has bytes.
    has: Vec<u64>,
}

impl TokenBytes {
    /// The bytes of the ids `0..n_vocab` (0: the tokenizer's size); ids past the tokenizer's vocabulary get none, as control tokens do.
    pub fn from_tokenizer(tok: &Tokenizer, n_vocab: usize) -> Self {
        let vocab = tok.get_vocab(true);
        let n = if n_vocab == 0 { tok.get_vocab_size(true) } else { n_vocab };
        let added = tok.get_added_tokens_decoder();
        let top = vocab.values().max().map_or(0, |&m| m as usize + 1);
        let mut by_id: Vec<Option<&str>> = vec![None; top];
        for (s, &i) in &vocab {
            by_id[i as usize] = Some(s.as_str());
        }
        let mut tb = TokenBytes::with_capacity(n, vocab.keys().map(|k| k.len()).sum());
        for i in 0..n {
            let id = i as u32;
            let s = by_id.get(i).copied().flatten();
            let a = added.get(&id);
            let control = a.is_some_and(|t| t.special || is_control_marker(&t.content));
            match (s, a) {
                (Some(_), _) if control => tb.push(None),
                (Some(_), Some(t)) => tb.push(Some(t.content.as_bytes())), // a plain added token: its content is literal text
                (Some(s), None) => {
                    let mapped: Option<Vec<u8>> = s.chars().map(uni_to_byte).collect();
                    match mapped {
                        Some(b) => tb.push(Some(&b)),
                        None => tb.push(Some(s.as_bytes())),
                    }
                }
                (None, _) => tb.push(None),
            }
        }
        tb
    }

    /// From a list: the bytes of each id, or `None`.
    pub fn from_tokens<B: AsRef<[u8]>>(tokens: &[Option<B>]) -> Self {
        let mut tb = TokenBytes::with_capacity(tokens.len(), tokens.iter().flatten().map(|b| b.as_ref().len()).sum());
        for t in tokens {
            tb.push(t.as_ref().map(|b| b.as_ref()));
        }
        tb
    }

    fn with_capacity(n: usize, bytes: usize) -> Self {
        let mut off = Vec::with_capacity(n + 1);
        off.push(0);
        TokenBytes { arena: Vec::with_capacity(bytes), off, has: vec![0; n.div_ceil(64)] }
    }

    fn push(&mut self, b: Option<&[u8]>) {
        let i = self.off.len() - 1;
        if let Some(b) = b {
            self.arena.extend_from_slice(b);
            self.has[i / 64] |= 1 << (i % 64);
        }
        self.off.push(self.arena.len() as u32);
    }

    /// How many ids there are.
    pub fn len(&self) -> usize {
        self.off.len() - 1
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The bytes of an id; `None` for a control token and for an id past the vocabulary.
    pub fn get(&self, id: u32) -> Option<&[u8]> {
        let i = id as usize;
        if i >= self.len() || self.has[i / 64] >> (i % 64) & 1 == 0 {
            return None;
        }
        Some(&self.arena[self.off[i] as usize..self.off[i + 1] as usize])
    }

    /// The bytes of an id that has some (empty for one that has not).
    fn bytes(&self, id: u32) -> &[u8] {
        self.get(id).unwrap_or(&[])
    }

    /// The memory held, in bytes.
    pub fn memory(&self) -> usize {
        self.arena.capacity() + self.off.capacity() * 4 + self.has.capacity() * 8
    }
}

/// Ids that mean "the text ends here" (end-of-text, end-of-turn).
pub fn end_token_ids(tok: &Tokenizer, n_vocab: usize) -> Vec<u32> {
    let mut ids: Vec<u32> = tok
        .get_added_tokens_decoder()
        .iter()
        .filter(|(i, t)| END_TOKENS.contains(&t.content.as_str()) && (n_vocab == 0 || (**i as usize) < n_vocab))
        .map(|(&i, _)| i)
        .collect();
    ids.sort_unstable();
    ids
}

/// True if the bytes begin with a whitespace character (ASCII or Unicode).
pub fn starts_with_whitespace(b: &[u8]) -> bool {
    let Some(&first) = b.first() else {
        return false;
    };
    if WS_BYTES.contains(&first) {
        return true;
    }
    if first < 0x80 {
        return false;
    }
    for n in [2, 3] {
        // the first character of a multi-byte sequence
        if let Ok(s) = std::str::from_utf8(&b[..n.min(b.len())]) {
            return !s.is_empty() && s.chars().all(is_space);
        }
    }
    false
}

/// Token ids sorted by bytes. `allowed(R)`: the ids whose bytes start with R, plus the ids whose bytes are a proper prefix of R.
///
/// Starting with R is one contiguous range of the sorted list (a binary search); proper prefixes are at most `len(R)` more searches.
/// Results are cached. `ends_word`: the tokens that end a word when they come next (their bytes start with whitespace, or they are an
/// end-of-text id).
pub struct PrefixIndex {
    pub tb: TokenBytes,
    /// The ids that have bytes, sorted by (bytes, id).
    pub sorted_ids: Vec<u32>,
    /// The ids that have bytes, ascending.
    pub valid_ids: Arc<[u32]>,
    /// Tokens that are only whitespace: a lone " " before a letter is never how the tokenizer writes a word (the space joins the
    /// word's first token), so they are kept out of the first step of a word (`step_allowed`).
    pub ws_only: Vec<bool>,
    pub ends_word: Vec<bool>,
    pub ends_ids: Vec<u32>,
    pub end_ids: Vec<u32>,
    pub max_len: usize,
    closing: OnceLock<Vec<(u32, u32)>>,
    cache: Mutex<AllowedCache>,
    step_cache: Mutex<StepCache>,
}

/// `step_allowed`'s answers by (typed bytes, started).
type StepCache = HashMap<(Vec<u8>, bool), Arc<[u32]>>;

#[derive(Default)]
struct AllowedCache {
    map: HashMap<Vec<u8>, Arc<[u32]>>,
    ids: usize,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl PrefixIndex {
    pub fn new(tb: TokenBytes, end_ids: Vec<u32>) -> Self {
        let n = tb.len();
        let mut sorted_ids: Vec<u32> = (0..n as u32).filter(|&i| tb.get(i).is_some()).collect();
        sorted_ids.sort_unstable_by(|&a, &b| tb.bytes(a).cmp(tb.bytes(b)).then(a.cmp(&b)));
        let valid_ids: Arc<[u32]> = (0..n as u32).filter(|&i| tb.get(i).is_some()).collect();
        let max_len = sorted_ids.iter().map(|&i| tb.bytes(i).len()).max().unwrap_or(0);
        let ws_only: Vec<bool> = (0..n as u32).map(|i| tb.get(i).is_some_and(|b| !b.is_empty() && !has_content(b))).collect();
        let mut ends_word: Vec<bool> = (0..n as u32).map(|i| tb.get(i).is_some_and(starts_with_whitespace)).collect();
        for &i in &end_ids {
            if let Some(e) = ends_word.get_mut(i as usize) {
                *e = true;
            }
        }
        let ends_ids = (0..n as u32).filter(|&i| ends_word[i as usize]).collect();
        PrefixIndex {
            tb,
            sorted_ids,
            valid_ids,
            ws_only,
            ends_word,
            ends_ids,
            end_ids,
            max_len,
            closing: OnceLock::new(),
            cache: Mutex::default(),
            step_cache: Mutex::default(),
        }
    }

    /// Whether the id is one of the end-of-text ids given to `new`.
    pub fn is_end(&self, id: u32) -> bool {
        self.end_ids.contains(&id)
    }

    /// The bytes of an id (empty for one that has none, which is never asked for in an allowed set).
    pub fn bytes(&self, id: u32) -> &[u8] {
        self.tb.bytes(id)
    }

    /// `[lo, hi)` in `sorted_ids`: the tokens whose bytes start with R.
    pub fn range_for(&self, r: &[u8]) -> std::ops::Range<usize> {
        let lo = self.sorted_ids.partition_point(|&i| self.bytes(i) < r);
        let mut upper = r.to_vec();
        while upper.last() == Some(&0xff) {
            upper.pop();
        }
        let Some(last) = upper.last_mut() else {
            return lo..self.sorted_ids.len();
        };
        *last += 1;
        lo..lo + self.sorted_ids[lo..].partition_point(|&i| self.bytes(i) < upper.as_slice())
    }

    /// The ids whose bytes are exactly `b`, ascending (a slice of `sorted_ids`).
    pub fn by_bytes(&self, b: &[u8]) -> &[u32] {
        let lo = self.sorted_ids.partition_point(|&i| self.bytes(i) < b);
        let n = self.sorted_ids[lo..].partition_point(|&i| self.bytes(i) == b);
        &self.sorted_ids[lo..lo + n]
    }

    /// The allowed ids for the bytes still to match (every valid id if R is empty): the range in byte order, then the proper
    /// prefixes from short to long. The order is Python's, because an argmax takes the first of equal values.
    pub fn allowed(&self, r: &[u8]) -> Arc<[u32]> {
        if r.is_empty() {
            return self.valid_ids.clone();
        }
        if let Some(hit) = locked(&self.cache).map.get(r) {
            return hit.clone();
        }
        let range = self.range_for(r);
        let mut ids: Vec<u32> = self.sorted_ids[range].to_vec();
        for n in 1..r.len() {
            ids.extend_from_slice(self.by_bytes(&r[..n]));
        }
        let ids: Arc<[u32]> = ids.into();
        let mut c = locked(&self.cache);
        if c.map.len() >= ALLOWED_CACHE || c.ids > MAX_ALLOWED_IDS {
            c.map.clear();
            c.ids = 0;
        }
        c.ids += ids.len();
        c.map.insert(r.to_vec(), ids.clone());
        ids
    }

    /// The ids a decoding step may take: `allowed(R)` without the tokens that are only whitespace where one would not be written.
    ///
    /// The tokenizer joins one space to the word after it (" gain" is one token; a lone " " precedes digits, and whitespace runs
    /// and newlines have tokens of their own). So with R = whitespace W + the rest of the word, a whitespace-only token is kept only
    /// if it leaves W's last character for the word (shorter than W), or it is all of W and W ends with a newline or the word
    /// starts with a digit. With R only whitespace (the person already typed the separator; or R empty, a whole next word is
    /// wanted) no whitespace-only token may be the word, except one that is exactly a typed newline run, after which the
    /// word follows. `started`: a word is already under way (R empty then means mid-word: nothing is filtered).
    pub fn step_allowed(&self, r: &[u8], started: bool) -> Arc<[u32]> {
        if r.is_empty() && started {
            return self.valid_ids.clone();
        }
        let key = (r.to_vec(), started);
        if let Some(hit) = locked(&self.step_cache).get(&key) {
            return hit.clone();
        }
        let base = self.allowed(r);
        let w = r.iter().take_while(|b| WS_BYTES.contains(b)).count();
        let mut out = base.clone();
        if (r.is_empty() || w > 0) && base.iter().any(|&i| self.ws_only[i as usize]) {
            let (lead, rest) = r.split_at(w);
            let nl = matches!(lead.last(), Some(b'\n' | b'\r'));
            let first = decode_ignore(&rest[..rest.len().min(4)]).chars().next();
            let digit = first.is_some_and(is_number);
            let keep = |n: usize| {
                if rest.is_empty() { n == w && w > 0 && nl } else { n < w || (n == w && (nl || digit)) }
            };
            out = base.iter().copied().filter(|&i| !self.ws_only[i as usize] || keep(self.bytes(i).len())).collect();
        }
        let mut c = locked(&self.step_cache);
        if c.len() > STEP_CACHE {
            c.clear();
        }
        c.insert(key, out.clone());
        out
    }

    /// The tokens that end a word by carrying its whitespace, by the bytes before it: `b"cat"` gives the ids of `b"cat "` and
    /// `b"cat\n"`. Built when first asked for (the whole-word confidence needs it): a sorted list of (id, length of its stem).
    pub fn closing(&self, stem: &[u8]) -> Vec<u32> {
        let list = self.closing.get_or_init(|| {
            let mut list: Vec<(u32, u32)> = Vec::new();
            for &id in &self.sorted_ids {
                let b = self.bytes(id);
                let s = rstrip_ws_end(b).len();
                if s > 0 && s < b.len() {
                    list.push((id, s as u32));
                }
            }
            // stable: for one stem the tokens stay in the order of their bytes (as Python's dictionary has them)
            list.sort_by(|&(a, la), &(b, lb)| self.bytes(a)[..la as usize].cmp(&self.bytes(b)[..lb as usize]));
            list
        });
        let key = |&(id, l): &(u32, u32)| &self.bytes(id)[..l as usize];
        let lo = list.partition_point(|e| key(e) < stem);
        let n = list[lo..].partition_point(|e| key(e) == stem);
        list[lo..lo + n].iter().map(|e| e.0).collect()
    }

    /// The memory held, in bytes (the caches as they are now).
    pub fn memory(&self) -> usize {
        let cached: usize = locked(&self.cache).map.values().map(|v| v.len() * 4).sum();
        self.tb.memory()
            + self.sorted_ids.capacity() * 4
            + self.valid_ids.len() * 4
            + self.ws_only.capacity()
            + self.ends_word.capacity()
            + self.ends_ids.capacity() * 4
            + self.closing.get().map_or(0, |c| c.capacity() * 8)
            + cached
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index(tokens: &[Option<&[u8]>], ends: &[u32]) -> PrefixIndex {
        PrefixIndex::new(TokenBytes::from_tokens(tokens), ends.to_vec())
    }

    #[test]
    fn the_byte_alphabet() {
        assert_eq!(uni_to_byte('a'), Some(b'a'));
        assert_eq!(uni_to_byte('Ġ'), Some(b' '));
        assert_eq!(uni_to_byte('Ċ'), Some(b'\n'));
        assert_eq!(uni_to_byte('\u{143}'), Some(0xad));
        assert_eq!(uni_to_byte('\u{144}'), None);
        assert_eq!(uni_to_byte('\u{ad}'), None);
        assert_eq!(uni_to_byte('€'), None);
    }

    #[test]
    fn control_markers() {
        assert!(is_control_marker("<|im_end|>") && is_control_marker("<|x|>\n") && is_control_marker("<||>"));
        assert!(!is_control_marker("<|>") && !is_control_marker("<eos>") && !is_control_marker("<|a\nb|>") && !is_control_marker(" <|x|>"));
    }

    #[test]
    fn decoding_that_ignores_what_is_invalid() {
        assert_eq!(decode_ignore(b"ab\xffcd\xce"), "abcd");
        assert_eq!(decode_ignore("a\u{fffd}b".as_bytes()), "a\u{fffd}b");
        assert_eq!(decode_ignore(b"\xe2\x80x"), "x");
        assert_eq!(decode_ignore(b""), "");
    }

    #[test]
    fn the_allowed_set_of_an_impossible_word_is_empty() {
        let ix = index(&[Some(b"a"), Some(b"ab"), None, Some(b" c")], &[]);
        assert!(ix.allowed(b"x").is_empty());
        let mut a = ix.allowed(b"a").to_vec();
        a.sort();
        assert_eq!(a, [0, 1]);
        let mut a = ix.allowed(b"abc").to_vec();
        a.sort();
        assert_eq!(a, [0, 1]); // the tokens that are prefixes of the typed bytes
    }

    #[test]
    fn whitespace_only_tokens_are_not_taken_where_the_tokenizer_would_not_write_them() {
        let names: [&[u8]; 12] = [b" ", b"  ", b"\n", b"\n\n", b" ga", b" g", b"ga", b"1", b" the", b"\n ", b" 3", b"x"];
        let tokens: Vec<Option<&[u8]>> = names.iter().map(|b| Some(*b)).collect();
        let ix = index(&tokens, &[]);
        let step = |r: &[u8], started: bool| {
            let mut v: Vec<&[u8]> = ix.step_allowed(r, started).iter().map(|&i| names[i as usize]).collect();
            v.sort();
            v
        };
        assert_eq!(step(b" ga", false), [b" g".as_slice(), b" ga"]); // a lone space never comes before a letter
        assert_eq!(step(b" g", false), [b" g".as_slice(), b" ga"]);
        assert_eq!(step(b" 1", false), [b" ".as_slice()]); // before a digit it does
        assert_eq!(step(b"  ga", false), [b" ".as_slice()]); // two spaces: the first is a token of its own
        assert_eq!(step(b" ", false), [b" 3".as_slice(), b" g", b" ga", b" the"]); // the separator is typed: the word is the next one
        assert_eq!(step(b"\n", false), [b"\n".as_slice()]); // a typed newline run is consumed exactly, the word follows
        assert_eq!(step(b"\n\nx", false), [b"\n".as_slice(), b"\n\n"]);
        assert!(!step(b"", false).contains(&b" ".as_slice()) && !step(b"", false).contains(&b"\n".as_slice()));
        assert!(step(b"", false).contains(&b"ga".as_slice()));
        assert_eq!(ix.step_allowed(b"", true).len(), ix.valid_ids.len()); // mid-word nothing is filtered
        assert!(ix.ws_only[0] && ix.ws_only[3] && !ix.ws_only[4]);
    }

    #[test]
    fn closing_tokens_and_equal_ranges() {
        let ix = index(&[Some(b"cat"), Some(b"cat "), Some(b"cat\n"), Some(b" "), Some(b"cat "), None, Some(b"a\x0b")], &[]);
        assert_eq!(ix.closing(b"cat"), [2, 1, 4]); // in the order of the bytes: "cat\n" < "cat "
        assert_eq!(ix.closing(b"a\x0b"), Vec::<u32>::new()); // only b" \n\t\r" are the ends of words
        assert!(ix.closing(b"dog").is_empty());
        assert_eq!(ix.by_bytes(b"cat "), [1, 4]);
        assert!(ix.by_bytes(b"ca").is_empty());
        assert_eq!(ix.range_for(b"cat").len(), 4);
        assert_eq!(ix.range_for(b"\xff").len(), 0);
    }

    #[test]
    fn the_allowed_ids_come_in_the_order_the_decoder_breaks_ties_by() {
        // the range in byte order (ids ascending inside one byte string), then the proper prefixes from short to long
        let ix = index(&[Some(b"abc"), Some(b"a"), Some(b"ab"), Some(b"ab"), Some(b"x"), Some(b"abcd"), Some(b"a")], &[]);
        assert_eq!(*ix.allowed(b"abc"), [0, 5, 1, 6, 2, 3]);
        assert_eq!(*ix.allowed(b"ab"), [2, 3, 0, 5, 1, 6]);
        assert_eq!(*ix.allowed(b""), [0, 1, 2, 3, 4, 5, 6]);
        assert_eq!(*ix.allowed(b"ab"), [2, 3, 0, 5, 1, 6]); // from the cache
    }

    #[test]
    fn starting_with_whitespace() {
        assert!(starts_with_whitespace(b" a") && starts_with_whitespace("\u{a0}x".as_bytes()) && starts_with_whitespace(b"\x0b"));
        assert!(!starts_with_whitespace(b"a ") && !starts_with_whitespace(b"") && !starts_with_whitespace(b"\xc2"));
    }
}
