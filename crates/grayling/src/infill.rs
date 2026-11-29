//! A suggestion inside a text: the likely words from the text before the caret, weighed by how well the text after it follows each.
//!
//! The models read left to right, so nothing is filled in between two sides at once. `nbest` lists the likely words as decoding finds
//! them, best first, with the paths that spell the same word added up; `fitting` mixes their chances with their chances given that the
//! text after the caret comes right after the word (its first token, in the row each word already has for its end). Not wholly, because
//! the word is often not the last one the person puts in before that text: 0.4 of it was best over places with one to six words taken out.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use crate::error::{Error, Result};
use crate::rows::{Cancel, Rows, sum_at};
use crate::tokbytes::{PrefixIndex, has_content, is_ws_end, rstrip_ws_end};

pub const MAX_ROWS: usize = 6;
/// Tokens followed from each row.
pub const WIDTH: usize = 8;
pub const MIN_MASS: f64 = 0.004;
pub const MAX_TOKENS: usize = 8;
/// How much of the chance goes to "the text after the caret comes right after this word".
pub const DIRECTLY: f64 = 0.4;

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    /// Its bytes, the typed ones first.
    pub text: Vec<u8>,
    /// Over every way the rows spelled it.
    pub chance: f64,
    /// The likeliest of those.
    pub path: Vec<u32>,
    /// Its chance.
    pub top: f64,
}

/// A path waiting to be followed, best first by mass, then in the order it was found.
struct Waiting {
    neg_mass: f64,
    seq: u64,
    path: Vec<u32>,
    /// How many of the typed bytes are still to be matched (they are the last ones of R).
    left: usize,
    made: Vec<u8>,
}

impl PartialEq for Waiting {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Waiting {}
impl PartialOrd for Waiting {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Waiting {
    // `BinaryHeap` pops the greatest: that is the smallest (-mass, seq), as Python's heapq pops it
    fn cmp(&self, o: &Self) -> Ordering {
        o.neg_mass.total_cmp(&self.neg_mass).then(o.seq.cmp(&self.seq))
    }
}

/// The words found so far, in the order they were found.
#[derive(Default)]
struct Found {
    words: Vec<Word>,
    at: HashMap<Vec<u8>, usize>,
}

impl Found {
    fn add(&mut self, text: &[u8], path: &[u32], mass: f64) {
        match self.at.get(text) {
            None => {
                self.at.insert(text.to_vec(), self.words.len());
                self.words.push(Word { text: text.to_vec(), chance: mass, path: path.to_vec(), top: mass });
            }
            Some(&i) => {
                let w = &mut self.words[i];
                w.chance += mass;
                if mass > w.top {
                    w.path = path.to_vec();
                    w.top = mass;
                }
            }
        }
    }

    fn best(&self) -> Option<f64> {
        self.words.iter().map(|w| w.chance).reduce(f64::max)
    }
}

/// The `k` largest of the chances at the allowed ids, largest first (equal ones: the lower index first).
fn largest(row: &[f32], allowed: &[u32], k: usize) -> Vec<(f32, usize)> {
    let mut top: Vec<(f32, usize)> = Vec::with_capacity(k + 1);
    for (i, &t) in allowed.iter().enumerate() {
        let v = row[t as usize];
        if top.len() == k && (v.is_nan() || v <= top[k - 1].0) {
            continue;
        }
        let at = top.partition_point(|e| e.0 >= v);
        top.insert(at, (v, i));
        top.truncate(k);
    }
    top
}

/// The likely words that begin with the typed bytes R (the whitespace before the word first), best first.
pub fn nbest(rows: &mut dyn Rows, index: &PrefixIndex, r: &[u8], max_rows: usize, cancel: Option<Cancel>) -> Result<Vec<Word>> {
    let mut heap = BinaryHeap::new();
    heap.push(Waiting { neg_mass: -1.0, seq: 0, path: Vec::new(), left: 0, made: Vec::new() });
    let (mut seq, mut n_rows) = (0u64, 0usize);
    let mut found = Found::default();
    while n_rows < max_rows {
        let Some(item) = heap.pop() else { break };
        if cancel.is_some_and(|c| c()) {
            return Err(Error::Cancelled);
        }
        let Waiting { neg_mass, path, left, made, .. } = item;
        let mass = -neg_mass;
        if let Some(best) = found.best()
            && mass < 0.05 * best
        {
            break;
        }
        let left = &r[left..];
        let started = has_content(&made);
        let allowed = index.step_allowed(left, started);
        if allowed.is_empty() {
            continue;
        }
        let row = rows.row(&path)?;
        n_rows += 1;
        let mut total = sum_at(&row, &allowed);
        if total.is_nan() || total <= 0.0 {
            continue;
        }
        if left.is_empty() && started {
            // the word may end here
            found.add(rstrip_ws_end(&made), &path, mass * sum_at(&row, &index.ends_ids));
            total = 1.0;
        }
        if path.len() >= MAX_TOKENS {
            continue;
        }
        for (chance, i) in largest(&row, &allowed, WIDTH.min(allowed.len())) {
            let tok = allowed[i];
            if started && left.is_empty() && index.ends_word[tok as usize] {
                continue;
            }
            let m = mass * chance as f64 / total;
            if m < MIN_MASS {
                break;
            }
            let b = index.bytes(tok);
            let rest = if b.len() < left.len() { left.len() - b.len() } else { 0 };
            let mut grown = made.clone();
            grown.extend_from_slice(b);
            let mut next = path.clone();
            next.push(tok);
            if rest == 0 && b.last().is_some_and(|&c| is_ws_end(c)) && has_content(&grown) {
                // the token carries the whitespace that ends the word
                found.add(rstrip_ws_end(&grown), &next, m);
                continue;
            }
            seq += 1;
            heap.push(Waiting { neg_mass: -m, seq, path: next, left: r.len() - rest, made: grown });
        }
    }
    let mut out: Vec<Word> = found.words.into_iter().filter(|w| w.text.len() >= r.len()).collect();
    out.sort_by(|a, b| b.chance.total_cmp(&a.chance));
    Ok(out)
}

/// (word, chance) best first: each word's chance mixed (`directly` of it) with its chance given that `after_ids` (the first token of
/// the text after the caret) come right after it.
pub fn fitting(words: Vec<Word>, rows: &mut dyn Rows, after_ids: &[u32], directly: f64) -> Result<Vec<(Word, f64)>> {
    let Some(&after) = after_ids.first().filter(|_| !words.is_empty()) else {
        return Ok(words
            .into_iter()
            .map(|w| {
                let c = w.chance;
                (w, c)
            })
            .collect());
    };
    let mut follows = Vec::with_capacity(words.len());
    for w in &words {
        follows.push(rows.row(&w.path)?[after as usize] as f64);
    }
    let given: Vec<f64> = words.iter().zip(&follows).map(|(w, f)| w.chance * f.max(1e-7)).collect();
    let given_sum: f64 = given.iter().sum();
    let chance_sum: f64 = words.iter().map(|w| w.chance).sum();
    let mut out: Vec<(Word, f64)> = words
        .into_iter()
        .zip(given)
        .map(|(w, g)| {
            let mixed = (1.0 - directly) * w.chance + directly * (g / given_sum * chance_sum);
            (w, mixed)
        })
        .collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use super::*;
    use crate::rows::Row;
    use crate::tokbytes::TokenBytes;

    const NAMES: [&str; 17] =
        [" wor", " world", " word", " work", " w", "ld", "rd", "k", "ds", " ", " the", "\n", "x", "ld ", " ing", "ing", " a"];

    fn index() -> PrefixIndex {
        let tokens: Vec<Option<&[u8]>> = NAMES.iter().map(|n| Some(n.as_bytes())).collect();
        PrefixIndex::new(TokenBytes::from_tokens(&tokens), vec![])
    }

    fn id(n: &str) -> u32 {
        NAMES.iter().position(|x| *x == n).unwrap() as u32
    }

    /// rows(path) -> chances over the tokens: nothing but what was set for that path.
    #[derive(Default)]
    struct Table {
        set: HashMap<Vec<u32>, Vec<(u32, f32)>>,
        calls: Vec<Vec<u32>>,
    }

    impl Table {
        fn at(mut self, path: &[&str], probs: &[(&str, f32)]) -> Self {
            self.set.insert(path.iter().map(|n| id(n)).collect(), probs.iter().map(|&(n, v)| (id(n), v)).collect());
            self
        }
    }

    impl Rows for Table {
        fn row(&mut self, path: &[u32]) -> Result<Row> {
            self.calls.push(path.to_vec());
            let mut r = vec![0.0f32; NAMES.len()];
            for &(i, v) in self.set.get(path).map_or(&[][..], |v| v) {
                r[i as usize] = v;
            }
            Ok(r.into())
        }
    }

    fn texts(found: &[Word]) -> Vec<&[u8]> {
        found.iter().map(|w| w.text.as_slice()).collect()
    }

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-5, "{a} against {b}");
    }

    fn best(t: &mut Table, r: &[u8]) -> Vec<Word> {
        nbest(t, &index(), r, MAX_ROWS, None).unwrap()
    }

    #[test]
    fn words_of_one_token_best_first() {
        let mut t = Table::default().at(&[], &[(" world", 0.5), (" word", 0.3), (" work", 0.1), (" wor", 0.05)]);
        for w in ["world", "word", "work", "wor"] {
            t = t.at(&[&format!(" {w}")], &[(" ", 0.8)]);
        }
        let found = best(&mut t, b" wor");
        assert_eq!(texts(&found), [b" world".as_slice(), b" word", b" work", b" wor"]);
        assert!(found.windows(2).all(|w| w[0].chance >= w[1].chance));
        near(found[0].chance / found[1].chance, 5.0 / 3.0);
        assert_eq!(found[0].path, [id(" world")]);
        near(found[0].chance, 0.5 / 0.95 * 0.8);
        near(found[0].top, found[0].chance);
    }

    #[test]
    fn a_word_of_two_tokens_and_paths_that_spell_the_same_word_are_added_up() {
        let mut t = Table::default()
            .at(&[], &[(" world", 0.2), (" wor", 0.6)])
            .at(&[" world"], &[(" ", 0.9)])
            .at(&[" wor"], &[("ld", 0.5), (" ", 0.1)])
            .at(&[" wor", "ld"], &[(" ", 0.9)]);
        let found = best(&mut t, b" wor");
        assert_eq!(found.len(), 2, "each word once, however it is spelled");
        let w = found.iter().find(|w| w.text == b" world").unwrap();
        let (one, two) = (0.2 / 0.8 * 0.9, 0.75 * 0.5 * 0.9);
        near(w.chance, one + two);
        assert_eq!(w.path, [id(" wor"), id("ld")], "the likeliest of the paths");
        near(w.top, two);
        assert!(w.chance > w.top);
        near(found.iter().find(|w| w.text == b" wor").unwrap().chance, 0.75 * 0.1);
    }

    #[test]
    fn the_typed_bytes_come_first_in_every_word() {
        let mut t = Table::default()
            .at(&[], &[(" world", 0.4), (" wor", 0.3), (" w", 0.2)])
            .at(&[" wor"], &[("k", 0.5), ("ds", 0.2), (" ", 0.1)])
            .at(&[" world"], &[(" ", 0.9)])
            .at(&[" wor", "k"], &[(" ", 0.9)])
            .at(&[" wor", "ds"], &[(" ", 0.9)]);
        for typed in [b" wor".as_slice(), b" wo", b" w"] {
            let found = best(&mut t, typed);
            assert!(!found.is_empty(), "{typed:?}");
            assert!(found.iter().all(|w| w.text.starts_with(typed)), "{typed:?}");
        }
        let found = best(&mut t, b" wor");
        assert!(texts(&found).contains(&b" work".as_slice()) && texts(&found).contains(&b" words".as_slice()));
    }

    #[test]
    fn a_word_ends_where_whitespace_comes() {
        let mut t = Table::default()
            .at(&[], &[(" wor", 0.6)])
            .at(&[" wor"], &[("ld ", 0.5), ("k", 0.3), (" the", 0.1), (" ", 0.1)])
            .at(&[" wor", "k"], &[("\n", 0.9)]);
        let found = best(&mut t, b" wor");
        let by = texts(&found);
        assert!(by.contains(&b" world".as_slice()), "a token that carries the space that ends the word");
        assert!(by.contains(&b" work".as_slice()));
        for w in &found {
            assert_eq!(w.text, rstrip_ws_end(&w.text), "no whitespace at the end");
            assert_eq!(w.text.split(|c| c.is_ascii_whitespace()).filter(|p| !p.is_empty()).count(), 1, "one word");
        }
        assert!(!by.contains(&b" wor the".as_slice()));
    }

    #[test]
    fn the_rows_read_are_held_to_max_rows() {
        let mut t = Table::default()
            .at(&[], &[(" wor", 0.6), (" world", 0.4)])
            .at(&[" wor"], &[("ld", 0.9), (" ", 0.1)])
            .at(&[" world"], &[(" ", 0.9)])
            .at(&[" wor", "ld"], &[(" ", 0.9)]);
        assert!(nbest(&mut t, &index(), b" wor", 1, None).unwrap().is_empty(), "the first row alone completes no word");
        assert_eq!(t.calls.len(), 1);
        for n in [2, 3, 6] {
            t.calls.clear();
            nbest(&mut t, &index(), b" wor", n, None).unwrap();
            assert!(t.calls.len() <= n);
        }
        t.calls.clear();
        assert!(!best(&mut t, b" wor").is_empty());
        assert!(t.calls.len() <= MAX_ROWS);
    }

    #[test]
    fn a_cancelled_search_is_an_error() {
        let mut t = Table::default().at(&[], &[(" world", 0.5)]).at(&[" world"], &[(" ", 0.9)]);
        let yes = || true;
        assert!(matches!(nbest(&mut t, &index(), b" wor", 6, Some(&yes)), Err(Error::Cancelled)));
        let n = RefCell::new(0);
        let later = || {
            *n.borrow_mut() += 1;
            *n.borrow() > 1
        };
        assert!(matches!(nbest(&mut t, &index(), b" wor", 6, Some(&later)), Err(Error::Cancelled)));
        let no = || false;
        assert_eq!(nbest(&mut t, &index(), b" wor", 6, Some(&no)).unwrap().len(), 1);
    }

    #[test]
    fn nothing_likely_gives_nothing() {
        assert!(best(&mut Table::default(), b" wor").is_empty());
        assert!(best(&mut Table::default(), b" qqq").is_empty());
        // what does not begin with the typed bytes is not a word for it
        assert!(best(&mut Table::default().at(&[], &[(" the", 0.9)]), b" wor").is_empty());
    }

    #[test]
    fn words_too_unlikely_are_dropped() {
        let mut t =
            Table::default().at(&[], &[(" world", 0.9), (" work", 0.0005)]).at(&[" world"], &[(" ", 0.9)]).at(&[" work"], &[(" ", 0.9)]);
        assert_eq!(texts(&best(&mut t, b" wor")), [b" world".as_slice()]);
    }

    #[test]
    fn a_lone_space_is_not_the_first_token_of_a_word() {
        let mut t = Table::default().at(&[], &[(" ", 0.9), (" world", 0.1)]).at(&[" "], &[("x", 0.9)]).at(&[" world"], &[(" ", 0.9)]);
        assert_eq!(texts(&best(&mut t, b" wor")), [b" world".as_slice()]);
    }

    #[test]
    fn the_word_still_to_be_begun() {
        let mut t = Table::default().at(&[], &[(" the", 0.5), (" a", 0.3)]).at(&[" the"], &[(" ", 0.9)]).at(&[" a"], &[(" ", 0.9)]);
        assert_eq!(texts(&best(&mut t, b" "))[..2], [b" the".as_slice(), b" a"]);
    }

    #[test]
    fn the_largest_few_in_order() {
        let row = [0.1f32, 0.5, 0.5, 0.2, 0.9, 0.0];
        let ids: Vec<u32> = (0..6).collect();
        assert_eq!(largest(&row, &ids, 3), [(0.9, 4), (0.5, 1), (0.5, 2)]);
        assert_eq!(largest(&row, &ids, 8).len(), 6);
        assert_eq!(largest(&row, &[5, 3], 1), [(0.2, 1)]);
    }

    fn word(text: &str, chance: f64, path: &[u32]) -> Word {
        Word { text: text.as_bytes().to_vec(), chance, path: path.to_vec(), top: chance }
    }

    /// The text after the caret starts with "ing" (or "x"); the word [2] fits it, [1] hardly.
    fn follow() -> (impl FnMut(&[u32]) -> Result<Row>, [u32; 2]) {
        let (ing, x) = (id("ing"), id("x"));
        let row = move |path: &[u32]| {
            let mut r = vec![0.0f32; NAMES.len()];
            r[ing as usize] = match path {
                [1] => 0.001,
                [2] => 0.9,
                _ => 0.0,
            };
            r[x as usize] = if path == [1] { 0.9 } else { 0.0 }; // the second token of the text after: never read
            Ok(Row::from(r))
        };
        (row, [ing, x])
    }

    #[test]
    fn the_word_the_text_follows_better_goes_first() {
        let (mut row, after) = follow();
        let words = || vec![word(" wor", 0.5, &[1]), word(" world", 0.3, &[2])];
        let out = fitting(words(), &mut row, &after, DIRECTLY).unwrap();
        assert_eq!(out.iter().map(|(w, _)| w.text.as_slice()).collect::<Vec<_>>(), [b" world".as_slice(), b" wor"]);
        assert!(out[0].1 > out[1].1);
        let plain = fitting(words(), &mut row, &[], DIRECTLY).unwrap(); // without the text after, as it was
        assert_eq!(plain.iter().map(|(w, _)| w.text.as_slice()).collect::<Vec<_>>(), [b" wor".as_slice(), b" world"]);
        assert_eq!(plain.iter().map(|e| e.1).collect::<Vec<_>>(), [0.5, 0.3]);
    }

    #[test]
    fn the_chances_still_sum_to_the_same_and_directly_says_how_much() {
        let (mut row, after) = follow();
        let words = || vec![word(" wor", 0.5, &[1]), word(" world", 0.3, &[2])];
        for d in [0.0, 0.2, DIRECTLY, 0.8, 1.0] {
            let out = fitting(words(), &mut row, &after, d).unwrap();
            near(out.iter().map(|e| e.1).sum::<f64>(), 0.8);
        }
        let mut by = |d: f64| {
            let out = fitting(words(), &mut row, &after, d).unwrap();
            let get = |t: &[u8]| out.iter().find(|(w, _)| w.text == t).unwrap().1;
            (get(b" wor"), get(b" world"))
        };
        assert_eq!(by(0.0), (0.5, 0.3));
        assert!(by(0.2).1 > 0.3 && by(0.9).1 > by(0.2).1 && by(0.9).0 < by(0.2).0);
        let full = by(1.0); // all of it for what follows: the chances are split in proportion to chance x how well the text follows
        assert!((full.0 / full.1 - (0.5 * 0.001) / (0.3 * 0.9)).abs() < 1e-3);
    }

    #[test]
    fn only_the_first_token_counts_and_a_word_the_text_cannot_follow_is_not_dropped() {
        let (mut row, after) = follow();
        let words = || vec![word(" wor", 0.5, &[1]), word(" world", 0.3, &[2])];
        assert_eq!(fitting(words(), &mut row, &after[..1], DIRECTLY).unwrap(), fitting(words(), &mut row, &after, DIRECTLY).unwrap());
        assert!(fitting(vec![], &mut row, &after, DIRECTLY).unwrap().is_empty());
        let mut never = |_: &[u32]| Ok(Row::from(vec![0.0f32; NAMES.len()]));
        let out = fitting(words(), &mut never, &after, DIRECTLY).unwrap();
        assert_eq!(out.len(), 2);
        assert!(out.iter().all(|e| e.1.is_finite() && e.1 > 0.0));
        near(out.iter().map(|e| e.1).sum::<f64>(), 0.8);
    }
}
