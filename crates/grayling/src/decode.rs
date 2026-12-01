//! Constrained greedy decoding of the word being typed, and its confidence.
//!
//! Greedy inside the allowed set of the typed bytes R (the ids whose bytes start with R, or are a prefix of it), then unconstrained,
//! until the word ends (the next arg max begins with whitespace or is end-of-text, or the token carries the whitespace) or the token
//! limit. The confidence is the product of the renormalised step probabilities inside the allowed sets, times the mass of the
//! word-ending tokens at the end. It is the research's decoder (scripts/real_chances.py) on one path.
//!
//! That confidence follows ONE spelling of the word. `marginal` adds up the others too (" sug"+"gestion", " sugg"+"estion"): the
//! chance of the word however the tokenizer could write it, which ranks suggestions better (the research's c_marg, ws/wordconf.py).

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashSet};

use crate::error::{Error, Result};
use crate::rows::{Cancel, Rows, argmax, sum_at};
use crate::text::rstrip;
use crate::tokbytes::{PrefixIndex, decode_ignore, has_content, is_ws_end, rstrip_ws_end};

pub const MAX_TOKENS: usize = 8;
/// The other spellings of a word: the model rows computed for them at most (beyond the greedy path's, which are there already), and
/// the path mass under which a spelling is not followed.
pub const MARG_BUDGET: usize = 8;
pub const MARG_MIN_MASS: f64 = 0.002;

#[derive(Clone, Debug, PartialEq)]
pub struct Decoded {
    /// The bytes decoded, the typed bytes R first.
    pub produced: Vec<u8>,
    /// The chance the word is right.
    pub conf: f64,
    /// The word ended (rather than the token limit or a dead end).
    pub ended: bool,
    /// The tokens decoded, those a following word would be decoded after.
    pub path: Vec<u32>,
    pub tokens: usize,
    /// The word ended because end-of-text was the likeliest next token.
    pub eot: bool,
}

fn cancelled(cancel: Option<Cancel>) -> Result<()> {
    if cancel.is_some_and(|c| c()) { Err(Error::Cancelled) } else { Ok(()) }
}

/// Decode a word. `rows.row(path)` is the probability vector over the ids after the target and the tokens of `path` (all zeros where
/// the distribution has no mass, such as outside the language model's top ids). `r`: the bytes typed (whitespace before the word
/// included; empty to decode a whole next word).
pub fn decode(
    rows: &mut dyn Rows,
    index: &PrefixIndex,
    r: &[u8],
    path: &[u32],
    max_tokens: usize,
    cancel: Option<Cancel>,
) -> Result<Decoded> {
    let mut r = r;
    let mut produced: Vec<u8> = Vec::new();
    let mut conf = 1.0f64;
    let mut path = path.to_vec();
    let n0 = path.len();
    for step in 0..max_tokens {
        cancelled(cancel)?;
        let started = has_content(&produced);
        let allowed = index.step_allowed(r, started);
        let done = |produced: Vec<u8>, conf: f64, ended: bool, path: Vec<u32>, eot: bool| {
            let tokens = path.len() - n0;
            Decoded { produced, conf, ended, path, tokens, eot }
        };
        if allowed.is_empty() {
            return Ok(done(produced, 0.0, false, path, false));
        }
        let want_end = r.is_empty() && started; // a word is under way: does it end here?
        let row = rows.row(&path)?;
        let total = sum_at(&row, &allowed);
        if want_end {
            let arg = argmax(&row);
            if index.ends_word.get(arg).copied().unwrap_or(false) {
                let ends = sum_at(&row, &index.ends_ids);
                return Ok(done(produced, conf * ends, true, path, index.is_end(arg as u32)));
            }
        }
        if total.is_nan() || total <= 0.0 {
            return Ok(done(produced, 0.0, false, path, false));
        }
        let mut best = 0;
        for (j, &t) in allowed.iter().enumerate() {
            if row[t as usize] > row[allowed[best] as usize] {
                best = j;
            }
        }
        let tok = allowed[best];
        conf *= row[tok as usize] as f64 / total;
        let b = index.bytes(tok);
        produced.extend_from_slice(b);
        r = if b.len() < r.len() { &r[b.len()..] } else { &[] };
        if r.is_empty() && b.last().is_some_and(|&c| is_ws_end(c)) && has_content(&produced) {
            // the token carries the whitespace that ends the word
            path.push(tok);
            return Ok(done(produced, conf, true, path, false));
        }
        if step == max_tokens - 1 {
            // the token limit: the next row would not be read
            return Ok(done(produced, conf, false, path, false));
        }
        path.push(tok);
    }
    let tokens = path.len() - n0;
    Ok(Decoded { produced, conf, ended: false, path, tokens, eot: false })
}

/// How a whole-word confidence is searched for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marg {
    /// The threshold the word is shown at: the search stops as soon as whether the sum reaches it is settled.
    pub theta: Option<f64>,
    pub budget: usize,
    pub min_mass: f64,
    pub max_tokens: usize,
}

impl Default for Marg {
    fn default() -> Self {
        Marg { theta: None, budget: MARG_BUDGET, min_mass: MARG_MIN_MASS, max_tokens: MAX_TOKENS }
    }
}

/// The rows made before the search began: they cost no budget (the others do, for every word that needs them, whoever made them first).
type Known<'a> = Option<&'a HashSet<Vec<u32>>>;

/// A spelling waiting to be followed, best first by path mass, then in the order it was found.
struct Pending {
    neg_mass: f64,
    seq: u64,
    path: Vec<u32>,
    done: usize,
}

impl PartialEq for Pending {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Pending {}
impl PartialOrd for Pending {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Pending {
    // `BinaryHeap` pops the greatest: that is the smallest (-mass, seq), as Python's heapq pops it
    fn cmp(&self, o: &Self) -> Ordering {
        o.neg_mass.total_cmp(&self.neg_mass).then(o.seq.cmp(&self.seq))
    }
}

struct Search<'a> {
    index: &'a PrefixIndex,
    r: &'a [u8],
    /// What every spelling must write, the typed bytes included.
    t: &'a [u8],
    start: usize,
    max_tokens: usize,
    min_mass: f64,
    /// The path of the greedy decoding and how long a prefix of it was asked for already (and so costs no budget).
    greedy: Vec<u32>,
    free_len: usize,
    acc: f64,
    seq: u64,
    heap: BinaryHeap<Pending>,
    /// The spelling that ends the word with the most chance (what it adds to the sum, the tokens written): where a following word is decoded.
    best: (f64, Vec<u32>),
}

/// What the next token may be for a spelling that has written `done` bytes of `t` (`r` the bytes typed), as shares of `mass`: the chance
/// that one token writes the rest and the whitespace after it (with the likeliest such token), and the tokens that write a beginning
/// of the rest, each with its share (how many bytes, whitespace-only tokens only where the step allows them). None: the step has no mass.
struct Next {
    closing: f64,
    closing_best: Option<u32>,
    tokens: Vec<(u32, usize, f64)>,
}

fn next_tokens(row: &[f32], index: &PrefixIndex, t: &[u8], r: &[u8], done: usize, mass: f64, want_tokens: bool) -> Option<Next> {
    let rest = &t[done.min(t.len())..];
    let typed = if done < r.len() { &r[done..] } else { &[] };
    let allowed = index.step_allowed(typed, has_content(&t[..done.min(t.len())]));
    let total = sum_at(row, &allowed);
    if total.is_nan() || total <= 0.0 {
        return None;
    }
    let closing_ids = index.closing(rest);
    let closing = if closing_ids.is_empty() { 0.0 } else { mass * sum_at(row, &closing_ids) / total };
    let mut closing_best: Option<u32> = None;
    for &c in &closing_ids {
        if closing_best.is_none_or(|b| row[c as usize] > row[b as usize]) {
            closing_best = Some(c);
        }
    }
    let mut tokens = Vec::new();
    if want_tokens {
        let mut spaces: Option<HashSet<u32>> = None; // the whitespace-only tokens this step may take
        for n in 1..=rest.len().min(index.max_len) {
            for &t in index.by_bytes(&rest[..n]) {
                if index.ws_only[t as usize] {
                    let ok = spaces.get_or_insert_with(|| allowed.iter().copied().filter(|&i| index.ws_only[i as usize]).collect());
                    if !ok.contains(&t) {
                        continue;
                    }
                }
                tokens.push((t, n, mass * row[t as usize] as f64 / total));
            }
        }
    }
    Some(Next { closing, closing_best, tokens })
}

impl Search<'_> {
    fn is_free(&self, known: Known, p: &[u32]) -> bool {
        (p.len() <= self.free_len && self.greedy.starts_with(p)) || known.is_some_and(|k| k.contains(p))
    }

    fn expand(&mut self, rows: &mut dyn Rows, known: Known, p: &[u32], done: usize, mass: f64) -> Result<()> {
        let index = self.index;
        let rest = &self.t[done.min(self.t.len())..];
        let row = rows.row(p)?;
        if rest.is_empty() {
            // all spelled: does the word end here?
            let add = mass * sum_at(&row, &index.ends_ids);
            self.acc += add;
            if add > self.best.0 {
                self.best = (add, p.to_vec());
            }
            return Ok(());
        }
        // (the tokens that write a beginning of the rest are only needed while the token limit is not reached: the row after the last
        // allowed token is not read)
        let want = p.len() - self.start + 1 < self.max_tokens;
        let Some(next) = next_tokens(&row, index, self.t, self.r, done, mass, want) else { return Ok(()) };
        if next.closing > 0.0 {
            // a token that writes the rest and the whitespace after it
            self.acc += next.closing;
            if next.closing > self.best.0 {
                let mut path = p.to_vec();
                path.extend(next.closing_best);
                self.best = (next.closing, path);
            }
        }
        for (t, n, m) in next.tokens {
            let mut child = p.to_vec();
            child.push(t);
            if self.is_free(known, &child) {
                self.expand(rows, known, &child, done + n, m)?;
            } else if m >= self.min_mass {
                self.seq += 1;
                self.heap.push(Pending { neg_mass: -m, seq: self.seq, path: child, done: done + n });
            }
        }
        Ok(())
    }
}

/// The chance of the word `d` decoded (from `path`, with the typed bytes R) over all its spellings: the sum, over the token paths
/// that spell the same bytes and then end the word, of each path's confidence as `decode` counts it. Best first by path mass; the
/// greedy path's rows are free, at most `budget` others are computed, and spellings under `min_mass` are dropped: a lower bound of the
/// full sum, never under `d.conf`. A word that did not end keeps `d.conf`.
///
/// With `theta` (the threshold the word is shown at) it stops as soon as whether the sum reaches it is settled: the sum is there, or
/// even every spelling still waiting could not take it there. The decision is the same as with the whole budget; the number returned
/// is then the sum so far.
pub fn marginal(
    rows: &mut dyn Rows,
    index: &PrefixIndex,
    d: &Decoded,
    r: &[u8],
    path: &[u32],
    m: &Marg,
    cancel: Option<Cancel>,
) -> Result<f64> {
    if !(d.ended && d.conf > 0.0 && has_content(&d.produced)) {
        return Ok(d.conf);
    }
    let t = rstrip_ws_end(&d.produced);
    // the paths whose rows decode() asked for: the greedy path's prefixes (the typed `path` first), and the whole of it when the
    // word ended on the next row rather than by a token that carries the whitespace
    let mut greedy: Vec<u32> = path.to_vec();
    greedy.extend_from_slice(d.path.get(path.len()..).unwrap_or(&[]));
    let carries =
        d.path.get(path.len()..).and_then(|g| g.last()).is_some_and(|&last| index.bytes(last).last().is_some_and(|&c| is_ws_end(c)));
    let free_len = if carries || greedy.len() == path.len() { greedy.len().saturating_sub(1) } else { greedy.len() };
    let mut s = Search {
        index,
        r,
        t,
        start: path.len(),
        max_tokens: m.max_tokens,
        min_mass: m.min_mass,
        greedy,
        free_len,
        acc: 0.0,
        seq: 0,
        heap: BinaryHeap::new(),
        best: (0.0, Vec::new()),
    };
    s.expand(rows, None, path, 0, 1.0)?;
    let mut extra = 0;
    while extra < m.budget && !s.heap.is_empty() {
        if let Some(theta) = m.theta {
            let waiting: f64 = s.heap.iter().map(|h| h.neg_mass).sum();
            if s.acc.max(d.conf) >= theta || s.acc - waiting < theta {
                break;
            }
        }
        cancelled(cancel)?;
        let Some(top) = s.heap.pop() else { break };
        extra += 1;
        s.expand(rows, None, &top.path, top.done, -top.neg_mass)?;
    }
    Ok(s.acc.max(d.conf).min(1.0))
}

/// The most a word can have, from the first row alone: the chance that the first token (or the first tokens, for a spelling in several)
/// of any spelling of `t` is the one the model gives, with the tokens that write the whole word and its whitespace. The word's whole
/// chance never exceeds it, and it costs no row beyond the one after the typed text (`rows.row(&[])`, which decoding asked for).
pub fn first_step_bound(rows: &mut dyn Rows, index: &PrefixIndex, t: &[u8], r: &[u8]) -> Result<f64> {
    let row = rows.row(&[])?;
    let Some(n) = next_tokens(&row, index, t, r, 0, 1.0, true) else { return Ok(0.0) };
    Ok((n.closing + n.tokens.iter().map(|x| x.2).sum::<f64>()).min(1.0))
}

/// What `spelled` finds.
#[derive(Clone, Debug, PartialEq)]
pub struct Spelled {
    /// The chance of the word `t` over its spellings (a lower bound, as `marginal`'s).
    pub chance: f64,
    /// The tokens of the spelling that ends the word with the most chance: a following word is decoded after them.
    pub path: Vec<u32>,
}

/// The chance of each of several given words (the bytes the person has typed, `r`, and the rest of the word; the whitespace before it
/// included) over all its spellings, as `marginal` counts it but for words nobody decoded. Every spelling's row that is not made yet
/// costs one of `m.budget` for its word; the rows asked for are added to `known`. The words are searched together, a spelling of each in
/// turn, so that the rows they need in one round are made in one batch (`Rows::rows`): the chances are the same as one word at a time.
#[allow(clippy::too_many_arguments)]
pub fn spelled_many(
    rows: &mut dyn Rows,
    index: &PrefixIndex,
    ts: &[&[u8]],
    r: &[u8],
    m: &Marg,
    known: &HashSet<Vec<u32>>,
    cancel: Option<Cancel>,
    stop: Option<&dyn Fn() -> bool>,
) -> Result<Vec<Spelled>> {
    let known = Some(known);
    let mut searches: Vec<Search> = ts
        .iter()
        .map(|&t| Search {
            index,
            r,
            t,
            start: 0,
            max_tokens: m.max_tokens,
            min_mass: m.min_mass,
            greedy: Vec::new(),
            free_len: 0,
            acc: 0.0,
            seq: 0,
            heap: BinaryHeap::new(),
            best: (0.0, Vec::new()),
        })
        .collect();
    for s in &mut searches {
        s.expand(rows, known, &[], 0, 1.0)?;
    }
    let mut extra = vec![0usize; searches.len()];
    loop {
        cancelled(cancel)?;
        if stop.is_some_and(|f| f()) {
            break; // out of time: what is summed so far is a lower bound
        }
        // the next spelling of each word that may still have one
        let mut round: Vec<(usize, Pending)> = Vec::new();
        for (i, s) in searches.iter_mut().enumerate() {
            if extra[i] < m.budget
                && let Some(top) = s.heap.pop()
            {
                if !s.is_free(known, &top.path) {
                    extra[i] += 1;
                }
                round.push((i, top));
            }
        }
        if round.is_empty() {
            break;
        }
        let want: Vec<Vec<u32>> = round.iter().map(|(_, t)| t.path.clone()).filter(|p| !rows.cached(p)).collect();
        if want.len() > 1 {
            rows.rows(&want)?; // made together; the expansions below find them
        }
        for (i, top) in round {
            searches[i].expand(rows, known, &top.path, top.done, -top.neg_mass)?;
        }
    }
    Ok(searches.into_iter().map(|s| Spelled { chance: s.acc.min(1.0), path: s.best.1 }).collect())
}

/// [`spelled_many`] for one word.
pub fn spelled(
    rows: &mut dyn Rows,
    index: &PrefixIndex,
    t: &[u8],
    r: &[u8],
    m: &Marg,
    known: &HashSet<Vec<u32>>,
    cancel: Option<Cancel>,
) -> Result<Spelled> {
    Ok(spelled_many(rows, index, &[t], r, m, known, cancel, None)?.remove(0))
}

/// What was decoded past the typed bytes, as text, without the whitespace that ended it.
pub fn text_after(produced: &[u8], r: &[u8]) -> String {
    let tail = produced.get(r.len()..).unwrap_or(&[]);
    rstrip(&decode_ignore(tail)).to_string()
}

/// A following word with its leading whitespace (a single space when the decoded token did not carry one).
pub fn next_word_text(produced: &[u8]) -> String {
    let s = decode_ignore(produced);
    let s = rstrip(&s);
    match s.chars().next() {
        None => String::new(),
        Some(c) if crate::text::is_space(c) => s.to_string(),
        Some(_) => format!(" {s}"),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use super::*;
    use crate::rows::Row;
    use crate::tokbytes::TokenBytes;

    // a tiny vocabulary of made-up tokens
    const TOKENS: [Option<&[u8]>; 16] = [
        Some(b"he"),
        Some(b"hello"),
        Some(b"h"),
        Some(b"llo"),
        Some(b"l"),
        Some(b"lo"),
        Some(b" world"),
        Some(b" there"),
        Some(b" "),
        Some(b"wor"),
        Some(b"ld"),
        Some(b"!"),
        Some(b"a"),
        Some(b"a "),
        None,
        Some(b"\n"),
    ];
    const EOT: u32 = 14; // a token without bytes that ends the text

    fn index() -> PrefixIndex {
        PrefixIndex::new(TokenBytes::from_tokens(&TOKENS), vec![EOT])
    }

    fn id(t: &[u8]) -> u32 {
        TOKENS.iter().position(|x| *x == Some(t)).unwrap() as u32
    }

    fn row_of(n: usize, spec: &[(u32, f32)]) -> Row {
        let mut r = vec![0.0f32; n];
        for &(k, v) in spec {
            r[k as usize] = v;
        }
        r.into()
    }

    /// Rows from a table: a path that is not there is an error.
    fn table(entries: Vec<(Vec<u32>, Row)>) -> impl FnMut(&[u32]) -> Result<Row> {
        let map: HashMap<Vec<u32>, Row> = entries.into_iter().collect();
        move |p: &[u32]| map.get(p).cloned().ok_or_else(|| Error::Request(format!("no row for {p:?}")))
    }

    fn run(rows: &mut dyn Rows, ix: &PrefixIndex, r: &[u8], path: &[u32], max_tokens: usize) -> Decoded {
        decode(rows, ix, r, path, max_tokens, None).unwrap()
    }

    #[test]
    fn constrained_then_free_and_the_confidence_is_the_product() {
        let ix = index();
        let n = TOKENS.len();
        let mut rows = table(vec![
            (vec![], row_of(n, &[(id(b"he"), 0.3), (id(b"hello"), 0.2), (id(b"h"), 0.1), (id(b"a"), 0.4)])), // typed "h": the allowed set renormalises
            (vec![id(b"he")], row_of(n, &[(id(b"llo"), 0.6), (id(b"l"), 0.2), (id(b"lo"), 0.1), (id(b" world"), 0.1)])),
            (vec![id(b"he"), id(b"llo")], row_of(n, &[(id(b" world"), 0.7), (id(b"!"), 0.3)])), // the next token begins with whitespace: the word ends
        ]);
        let d = run(&mut rows, &ix, b"h", &[], 8);
        assert_eq!(d.produced, b"hello");
        let want = (0.3 / 0.6) * 0.6 * 0.7;
        assert!((d.conf - want).abs() < 1e-6, "{} {want}", d.conf);
        assert!(d.ended && !d.eot);
        assert_eq!((d.tokens, d.path.len()), (2, 2));
        assert_eq!(text_after(&d.produced, b"h"), "ello");
    }

    #[test]
    fn a_token_carrying_the_whitespace_ends_the_word() {
        let ix = index();
        let mut rows = |_: &[u32]| Ok(row_of(16, &[(id(b"a "), 0.5), (id(b"a"), 0.2)]));
        let d = run(&mut rows, &ix, b"", &[], 8);
        assert_eq!(d.produced, b"a ");
        assert!(d.ended);
        assert_eq!(d.path, [id(b"a ")]);
        assert!((d.conf - 0.5 / 0.7).abs() < 1e-6);
    }

    #[test]
    fn end_of_text_ends_the_word_and_counts_its_mass() {
        let ix = index();
        let mut rows =
            table(vec![(vec![], row_of(16, &[(id(b"hello"), 1.0)])), (vec![id(b"hello")], row_of(16, &[(EOT, 0.6), (id(b"!"), 0.4)]))]);
        let d = run(&mut rows, &ix, b"he", &[], 8);
        assert_eq!(d.produced, b"hello");
        assert!(d.ended && d.eot);
        assert!((d.conf - 0.6).abs() < 1e-6);
    }

    #[test]
    fn no_mass_in_the_allowed_set_is_confidence_zero() {
        let ix = index();
        let d = run(&mut |_: &[u32]| Ok(row_of(16, &[(id(b"a"), 1.0)])), &ix, b"h", &[], 8); // the model only knows tokens that do not fit "h"
        assert_eq!((d.conf, d.ended), (0.0, false));
        let d = run(&mut |_: &[u32]| Ok(row_of(16, &[])), &ix, b"zzz", &[], 8);
        assert_eq!((d.produced.as_slice(), d.conf), (b"".as_slice(), 0.0));
    }

    #[test]
    fn the_token_limit() {
        let ix = index();
        let d = run(&mut |_: &[u32]| Ok(row_of(16, &[(id(b"l"), 0.5), (id(b"a"), 0.5)])), &ix, b"", &[], 3);
        assert!(!d.ended);
        assert_eq!(d.produced.len(), 3);
        assert_eq!((d.tokens, d.path.len()), (2, 2)); // the third token's row is never read
        let d = run(&mut |_: &[u32]| Ok(row_of(16, &[])), &ix, b"", &[1, 2], 0);
        assert_eq!((d.conf, d.tokens, d.path.len()), (1.0, 0, 2));
    }

    #[test]
    fn the_next_word_starts_from_the_path() {
        let ix = index();
        let (hello, world, there) = (id(b"hello"), id(b" world"), id(b" there"));
        let mut rows = table(vec![
            (vec![], row_of(16, &[(hello, 1.0)])),
            (vec![hello], row_of(16, &[(world, 0.9), (there, 0.1)])),
            (vec![hello, world], row_of(16, &[(there, 1.0)])),
        ]);
        let d = run(&mut rows, &ix, b"hel", &[], 8);
        assert_eq!(d.path, [hello]);
        let d2 = run(&mut rows, &ix, b"", &d.path, 8);
        assert_eq!(d2.produced, b" world");
        assert!(d2.ended);
        assert_eq!(next_word_text(&d2.produced), " world");
        assert_eq!(next_word_text(b"world "), " world");
        assert_eq!(next_word_text(b""), "");
    }

    #[test]
    fn a_lone_space_is_not_the_word() {
        let ix = index();
        let (sp, world, there, bang) = (id(b" "), id(b" world"), id(b" there"), id(b"!"));
        // the person typed the separator (R is a space): the likeliest token is a lone space, which must not be taken
        let mut rows = table(vec![
            (vec![], row_of(16, &[(sp, 0.6), (world, 0.1), (there, 0.05)])),
            (vec![world], row_of(16, &[(bang, 0.2), (there, 0.8)])),
            (vec![world, there], row_of(16, &[(world, 1.0)])),
        ]);
        let d = run(&mut rows, &ix, b" ", &[], 8);
        assert_eq!(d.produced, b" world");
        assert_eq!(text_after(&d.produced, b" "), "world");
        assert!(d.ended);
        assert!((d.conf - (0.1 / 0.15) * 0.8).abs() < 1e-6);
        let d2 = run(&mut rows, &ix, b"", &d.path, 8); // the next word, too, is not a lone space
        assert_eq!(d2.produced, b" there");
    }

    #[test]
    fn a_typed_newline_is_consumed_and_the_word_follows() {
        let ix = index();
        let (nl, hello) = (id(b"\n"), id(b"hello"));
        let mut rows = table(vec![
            (vec![], row_of(16, &[(nl, 0.9), (hello, 0.1)])),
            (vec![nl], row_of(16, &[(hello, 0.7), (id(b"a "), 0.2)])),
            (vec![nl, hello], row_of(16, &[(id(b" world"), 1.0)])),
        ]);
        let d = run(&mut rows, &ix, b"\n", &[], 8);
        assert_eq!(d.produced, b"\nhello");
        assert_eq!(text_after(&d.produced, b"\n"), "hello");
    }

    #[test]
    fn cancel_between_steps() {
        let ix = index();
        let calls = RefCell::new(0);
        let cancel = || {
            *calls.borrow_mut() += 1;
            *calls.borrow() > 2
        };
        let r = decode(&mut |_: &[u32]| Ok(row_of(16, &[(id(b"l"), 1.0)])), &ix, b"", &[], 8, Some(&cancel));
        assert!(matches!(r, Err(Error::Cancelled)));
        assert_eq!(*calls.borrow(), 3);
    }

    #[test]
    fn text_is_cut_as_python_decodes_it() {
        assert_eq!(text_after(b"ab\xffcd ", b"a"), "bcd");
        assert_eq!(text_after("a\u{fffd}b ".as_bytes(), b"a"), "\u{fffd}b"); // a real U+FFFD stays
        assert_eq!(text_after(b"ab", b"abc"), "");
        assert_eq!(next_word_text(b"\xe2\x80\x83x"), "\u{2003}x");
    }

    // ---- the whole-word confidence ----------------------------------------------------------------------------------------

    /// The sum `marginal` stands for, over every token sequence there is: each that spells the word and then ends it (by a token
    /// that carries the whitespace, or by the row after it), with the confidence `decode` would give that sequence.
    fn brute(rows: &mut dyn Rows, ix: &PrefixIndex, d: &Decoded, r: &[u8], max_tokens: usize) -> f64 {
        struct B<'a> {
            ix: &'a PrefixIndex,
            r: &'a [u8],
            t: &'a [u8],
            max_tokens: usize,
            total: f64,
        }
        fn go(b: &mut B, rows: &mut dyn Rows, p: &mut Vec<u32>, spelled: &[u8], mass: f64) {
            let row = rows.row(p).unwrap();
            let done = spelled.len();
            if spelled == b.t {
                b.total += mass * sum_at(&row, &b.ix.ends_ids);
                return;
            }
            let allowed = b.ix.step_allowed(if done < b.r.len() { &b.r[done..] } else { b"" }, has_content(spelled));
            let z = sum_at(&row, &allowed);
            if z.is_nan() || z <= 0.0 {
                return;
            }
            let ok: std::collections::HashSet<u32> = allowed.iter().copied().collect();
            for &t in b.ix.valid_ids.iter() {
                let tb = b.ix.bytes(t);
                if tb.is_empty() || !ok.contains(&t) {
                    continue;
                }
                let new = [spelled, tb].concat();
                let m = mass * row[t as usize] as f64 / z;
                if new != b.t && rstrip_ws_end(&new) == b.t && is_ws_end(tb[tb.len() - 1]) && !rstrip_ws_end(tb).is_empty() {
                    b.total += m;
                } else if b.t.starts_with(&new) && p.len() + 1 < b.max_tokens {
                    p.push(t);
                    go(b, rows, p, &new, m);
                    p.pop();
                }
            }
        }
        let t = rstrip_ws_end(&d.produced).to_vec();
        let mut b = B { ix, r, t: &t, max_tokens, total: 0.0 };
        go(&mut b, rows, &mut Vec::new(), b"", 1.0);
        b.total.min(1.0)
    }

    // a vocabulary with many ways to write the same words
    const SPELLINGS: [Option<&[u8]>; 18] = [
        Some(b"c"),
        Some(b"ca"),
        Some(b"cat"),
        Some(b"at"),
        Some(b"t"),
        Some(b"a"),
        Some(b"s"),
        Some(b"cats"),
        Some(b"cat "),
        Some(b"t "),
        Some(b"at "),
        Some(b" "),
        Some(b" c"),
        Some(b" cat"),
        Some(b" ca"),
        Some(b"\n"),
        Some(b"!"),
        None,
    ];

    fn spelling_index() -> PrefixIndex {
        PrefixIndex::new(TokenBytes::from_tokens(&SPELLINGS), vec![SPELLINGS.len() as u32 - 1])
    }

    /// A row for every path, the same each time it is asked.
    fn random_rows(seed: u64, n: usize, skew: i32) -> impl FnMut(&[u32]) -> Result<Row> {
        let mut memo: HashMap<Vec<u32>, Row> = HashMap::new();
        move |path: &[u32]| {
            let row = memo.entry(path.to_vec()).or_insert_with(|| {
                let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15)
                    ^ path.iter().fold(path.len() as u64, |a, &x| a.wrapping_mul(31).wrapping_add(x as u64 + 1));
                let mut next = || {
                    s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
                    let mut z = s;
                    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                    (z ^ (z >> 31)) as f64 / u64::MAX as f64
                };
                let mut p: Vec<f64> = (0..n).map(|_| next().powi(skew)).collect();
                p[n - 1] *= 0.5;
                let sum: f64 = p.iter().sum();
                p.iter().map(|v| (v / sum) as f32).collect()
            });
            Ok(row.clone())
        }
    }

    /// (seed, R, rows, what decode found) for each case where a word ended.
    fn cases() -> Vec<(u64, &'static [u8], i32, Decoded)> {
        let ix = spelling_index();
        let mut out = Vec::new();
        for seed in 0..150u64 {
            for r in [b"".as_slice(), b"c", b"ca", b" c", b" "] {
                let skew = 1 + (seed % 5) as i32;
                let d = run(&mut random_rows(seed, SPELLINGS.len(), skew), &ix, r, &[], 8);
                if d.ended && d.conf > 0.0 && has_content(&d.produced) {
                    out.push((seed, r, skew, d));
                }
            }
        }
        out
    }

    fn big() -> Marg {
        Marg { budget: 1_000_000, min_mass: 0.0, ..Marg::default() }
    }

    #[test]
    fn with_a_budget_enough_it_is_the_sum_over_every_spelling() {
        let ix = spelling_index();
        let cases = cases();
        assert!(cases.len() > 200, "{}", cases.len());
        let mut more = 0;
        for (seed, r, skew, d) in &cases {
            let mut rows = random_rows(*seed, SPELLINGS.len(), *skew);
            let want = brute(&mut rows, &ix, d, r, 8);
            let got = marginal(&mut rows, &ix, d, r, &[], &big(), None).unwrap();
            assert!((got - want).abs() < 1e-5, "seed {seed} R {r:?} {:?}: {got} against {want}", d.produced);
            assert!(got >= d.conf - 1e-9);
            more += (got > d.conf + 1e-6) as usize;
        }
        assert!(more > 20, "only {more} words had another spelling");
    }

    #[test]
    fn the_budget_and_the_least_mass_only_lower_it_and_the_greedy_path_is_free() {
        let ix = spelling_index();
        for (seed, r, skew, d) in cases() {
            let mut rows = random_rows(seed, SPELLINGS.len(), skew);
            let full = marginal(&mut rows, &ix, &d, r, &[], &big(), None).unwrap();
            let seen = RefCell::new(std::collections::HashSet::new());
            let mut spy = |p: &[u32]| {
                seen.borrow_mut().insert(p.to_vec());
                rows(p)
            };
            let capped = marginal(&mut spy, &ix, &d, r, &[], &Marg { budget: 2, ..Marg::default() }, None).unwrap();
            assert!(capped <= full + 1e-6 && capped >= d.conf - 1e-9);
            let greedy: Vec<Vec<u32>> = (0..=d.path.len()).map(|i| d.path[..i].to_vec()).collect();
            assert!(seen.borrow().iter().filter(|p| !greedy.contains(p)).count() <= 2);
        }
    }

    #[test]
    fn stopping_once_settled_gives_the_same_decision_as_the_whole_budget() {
        let ix = spelling_index();
        let mut stopped_early = 0;
        for (seed, r, skew, d) in cases() {
            for budget in [1, 4, 8] {
                let all = Marg { budget, ..Marg::default() };
                let mut rows = random_rows(seed, SPELLINGS.len(), skew);
                let full = marginal(&mut rows, &ix, &d, r, &[], &all, None).unwrap();
                for theta in [0.0, d.conf, full - 1e-4, full + 1e-4, 0.05, 0.3, 0.7, 1.0] {
                    let (calls, early_calls) =
                        (RefCell::new(std::collections::HashSet::new()), RefCell::new(std::collections::HashSet::new()));
                    marginal(
                        &mut |p: &[u32]| {
                            calls.borrow_mut().insert(p.to_vec());
                            rows(p)
                        },
                        &ix,
                        &d,
                        r,
                        &[],
                        &all,
                        None,
                    )
                    .unwrap();
                    let early = marginal(
                        &mut |p: &[u32]| {
                            early_calls.borrow_mut().insert(p.to_vec());
                            rows(p)
                        },
                        &ix,
                        &d,
                        r,
                        &[],
                        &Marg { theta: Some(theta), ..all },
                        None,
                    )
                    .unwrap();
                    assert_eq!(early >= theta, full >= theta, "seed {seed} R {r:?} budget {budget} theta {theta}");
                    assert!(early <= full + 1e-9);
                    stopped_early += (early_calls.borrow().len() < calls.borrow().len()) as usize;
                }
            }
        }
        assert!(stopped_early > 100, "{stopped_early}");
    }

    #[test]
    fn a_word_that_did_not_end_keeps_its_confidence_and_a_cancel_stops_it() {
        let ix = spelling_index();
        let mut rows = random_rows(3, SPELLINGS.len(), 2);
        let d = run(&mut rows, &ix, b"", &[], 1);
        if !d.ended {
            let m = Marg { max_tokens: 1, ..Marg::default() };
            assert_eq!(marginal(&mut rows, &ix, &d, b"", &[], &m, None).unwrap(), d.conf);
        }
        for (seed, r, skew, d) in cases() {
            let mut rows = random_rows(seed, SPELLINGS.len(), skew);
            if marginal(&mut rows, &ix, &d, r, &[], &big(), None).unwrap() > d.conf + 0.05 {
                let yes = || true;
                assert!(matches!(marginal(&mut rows, &ix, &d, r, &[], &Marg::default(), Some(&yes)), Err(Error::Cancelled)));
                return;
            }
        }
        panic!("no word with another spelling");
    }

    #[test]
    fn the_greedy_path_after_an_earlier_path_is_free_too() {
        // the next word, decoded after a path: the rows of `path` and of the tokens after it are the greedy path's own
        let ix = spelling_index();
        let mut rows = random_rows(7, SPELLINGS.len(), 3);
        let first = run(&mut rows, &ix, b"c", &[], 8);
        let second = run(&mut rows, &ix, b"", &first.path, 8);
        if second.ended && second.conf > 0.0 && has_content(&second.produced) {
            let seen = RefCell::new(std::collections::HashSet::new());
            let m = Marg { budget: 0, ..Marg::default() };
            let got = marginal(
                &mut |p: &[u32]| {
                    seen.borrow_mut().insert(p.to_vec());
                    rows(p)
                },
                &ix,
                &second,
                b"",
                &first.path,
                &m,
                None,
            )
            .unwrap();
            assert!(got >= second.conf - 1e-9);
            assert!(seen.borrow().iter().all(|p| p.starts_with(&first.path) && second.path.starts_with(p)));
        }
    }
}
