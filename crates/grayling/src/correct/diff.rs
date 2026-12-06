//! Two small ports from Python, kept exact because the gate was fitted on what they give: `difflib.SequenceMatcher` (no junk, no
//! autojunk) over lists of words, and `rapidfuzz`'s Levenshtein distance over characters.

use std::collections::HashMap;

/// What a pair of word lists differ in: `(i1, i2, j1, j2)`, the words `a[i1..i2]` become `b[j1..j2]` (one of the two may be empty).
pub fn opcodes(a: &[&str], b: &[&str]) -> Vec<(usize, usize, usize, usize)> {
    let blocks = matching_blocks(a, b);
    let (mut i, mut j) = (0usize, 0usize);
    let mut out = Vec::new();
    for (ai, bj, size) in blocks {
        if i < ai || j < bj {
            out.push((i, ai, j, bj));
        }
        i = ai + size;
        j = bj + size;
    }
    out
}

fn longest_match(a: &[&str], b2j: &HashMap<&str, Vec<usize>>, alo: usize, ahi: usize, blo: usize, bhi: usize) -> (usize, usize, usize) {
    let (mut besti, mut bestj, mut bestsize) = (alo, blo, 0usize);
    let mut j2len: HashMap<usize, usize> = HashMap::new();
    for (i, word) in a.iter().enumerate().take(ahi).skip(alo) {
        let mut newj2len: HashMap<usize, usize> = HashMap::new();
        if let Some(js) = b2j.get(word) {
            for &j in js {
                if j < blo {
                    continue;
                }
                if j >= bhi {
                    break;
                }
                let k = if j > 0 { j2len.get(&(j - 1)).copied().unwrap_or(0) } else { 0 } + 1;
                newj2len.insert(j, k);
                if k > bestsize {
                    besti = i + 1 - k;
                    bestj = j + 1 - k;
                    bestsize = k;
                }
            }
        }
        j2len = newj2len;
    }
    (besti, bestj, bestsize)
}

/// `get_matching_blocks()`, with the closing `(len a, len b, 0)`.
fn matching_blocks(a: &[&str], b: &[&str]) -> Vec<(usize, usize, usize)> {
    let mut b2j: HashMap<&str, Vec<usize>> = HashMap::new();
    for (j, w) in b.iter().enumerate() {
        b2j.entry(w).or_default().push(j);
    }
    let mut queue = vec![(0usize, a.len(), 0usize, b.len())];
    let mut blocks: Vec<(usize, usize, usize)> = Vec::new();
    while let Some((alo, ahi, blo, bhi)) = queue.pop() {
        let (i, j, k) = longest_match(a, &b2j, alo, ahi, blo, bhi);
        if k > 0 {
            blocks.push((i, j, k));
            if alo < i && blo < j {
                queue.push((alo, i, blo, j));
            }
            if i + k < ahi && j + k < bhi {
                queue.push((i + k, ahi, j + k, bhi));
            }
        }
    }
    blocks.sort_unstable();
    let (mut i1, mut j1, mut k1) = (0usize, 0usize, 0usize);
    let mut out = Vec::new();
    for (i2, j2, k2) in blocks {
        if i1 + k1 == i2 && j1 + k1 == j2 {
            k1 += k2;
        } else {
            if k1 > 0 {
                out.push((i1, j1, k1));
            }
            (i1, j1, k1) = (i2, j2, k2);
        }
    }
    if k1 > 0 {
        out.push((i1, j1, k1));
    }
    out.push((a.len(), b.len(), 0));
    out
}

/// The Levenshtein distance of two strings, in characters (code points).
pub fn levenshtein(a: &[char], b: &[char]) -> usize {
    if a.is_empty() {
        return b.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(ca != cb);
            cur[j + 1] = sub.min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ops(a: &str, b: &str) -> Vec<(usize, usize, usize, usize)> {
        let (a, b): (Vec<&str>, Vec<&str>) = (a.split(' ').collect(), b.split(' ').collect());
        opcodes(&a, &b)
    }

    #[test]
    fn what_difflib_gives_for_small_cases() {
        // (checked against Python's SequenceMatcher(None, a, b, autojunk=False).get_opcodes() without the equal ones)
        assert_eq!(ops("a b c", "a b c"), []);
        assert_eq!(ops("i went to teh store", "I went to the store"), [(0, 1, 0, 1), (3, 4, 3, 4)]);
        assert_eq!(ops("a b c d", "a c d"), [(1, 2, 1, 1)]);
        assert_eq!(ops("a c d", "a b c d"), [(1, 1, 1, 2)]);
        assert_eq!(ops("a b", "x y z"), [(0, 2, 0, 3)]);
        // the earliest of equal longest blocks wins
        assert_eq!(ops("a b a b", "a b"), [(2, 4, 2, 2)]);
    }

    #[test]
    fn levenshtein_counts_characters() {
        let d = |a: &str, b: &str| levenshtein(&a.chars().collect::<Vec<_>>(), &b.chars().collect::<Vec<_>>());
        assert_eq!((d("", "abc"), d("abc", ""), d("kitten", "sitting"), d("same", "same")), (3, 3, 3, 0));
        assert_eq!(d("καλημέρα", "καλημερα"), 1);
    }
}
