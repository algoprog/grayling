//! The words the gate knows: a word of the typed sentence that is not among them is "a slip that left a non-word", and its fix gets a
//! threshold of its own. The list is the research's (every word that occurs at least twice in the real sentences the adapter was made
//! from, 981,033 of them in 15 languages), kept as sorted 40-bit hashes of the lower-cased words (5 bytes each: about 4.9 MB; a word that
//! is not in the list is taken for one with a chance of about one in a million).
//!
//! File: `GLVOC1\0\0`, the number of words as a little-endian u64, then that many 5-byte little-endian hashes in increasing order.
//! Hash: FNV-1a (64 bit) of the UTF-8 bytes of the word, shifted right by 24 bits.

use crate::{Error, Result};

const MAGIC: &[u8; 8] = b"GLVOC1\0\0";

pub fn hash(word: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in word.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h >> 24
}

/// The set of known words.
pub struct Words {
    data: Vec<u8>,
    n: usize,
}

impl Words {
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Words> {
        if bytes.len() < 16 || &bytes[..8] != MAGIC {
            return Err(Error::Model("the sentence-correction word list is not one".into()));
        }
        let n = u64::from_le_bytes(bytes[8..16].try_into().expect("8 bytes")) as usize;
        if bytes.len() != 16 + 5 * n {
            return Err(Error::Model("the sentence-correction word list has the wrong size".into()));
        }
        Ok(Words { data: bytes, n })
    }

    pub fn from_words<'a>(words: impl IntoIterator<Item = &'a str>) -> Words {
        let mut hs: Vec<u64> = words.into_iter().map(hash).collect();
        hs.sort_unstable();
        hs.dedup();
        let mut data = Vec::with_capacity(16 + 5 * hs.len());
        data.extend_from_slice(MAGIC);
        data.extend_from_slice(&(hs.len() as u64).to_le_bytes());
        for h in &hs {
            data.extend_from_slice(&h.to_le_bytes()[..5]);
        }
        Words { n: hs.len(), data }
    }

    pub fn len(&self) -> usize {
        self.n
    }

    pub fn is_empty(&self) -> bool {
        self.n == 0
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.data
    }

    fn at(&self, i: usize) -> u64 {
        let o = 16 + 5 * i;
        let mut b = [0u8; 8];
        b[..5].copy_from_slice(&self.data[o..o + 5]);
        u64::from_le_bytes(b)
    }

    /// Whether the (lower-cased) word is known.
    pub fn contains(&self, lower: &str) -> bool {
        let h = hash(lower);
        let (mut lo, mut hi) = (0usize, self.n);
        while lo < hi {
            let mid = (lo + hi) / 2;
            match self.at(mid).cmp(&h) {
                std::cmp::Ordering::Equal => return true,
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_list_is_found_again_and_checked() {
        let w = Words::from_words(["hello", "καλημέρα", "world", "hello"]);
        assert_eq!(w.len(), 3);
        assert!(w.contains("hello") && w.contains("καλημέρα") && w.contains("world"));
        assert!(!w.contains("helo") && !w.contains(""));
        let again = Words::from_bytes(w.as_bytes().to_vec()).unwrap();
        assert!(again.contains("world") && !again.contains("word"));
        assert!(Words::from_bytes(vec![0; 20]).is_err());
        let mut short = w.as_bytes().to_vec();
        short.pop();
        assert!(Words::from_bytes(short).is_err());
        // The hash is fixed: files made by tools/correct/make_vocab.py depend on it.
        assert_eq!(hash("hello"), 0xa430_d846_80aa_bd0b >> 24);
    }
}
